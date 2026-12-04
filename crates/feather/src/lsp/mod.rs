//! Language servers: autocompletion, errors, hover and go to definition
//! through the Language Server Protocol.
//!
//! One server per language and project, started with the first file of
//! its language. Each open file is a document of its server: opened, sent
//! again 150 ms after the last keystroke (the whole text: simple, and the
//! servers Feather uses take it fast), closed with its tab. gpui-kit's
//! editor draws the rest (completion menu, hover, underlined errors); this
//! module answers its questions by asking the server.

pub mod install;
pub mod rpc;
pub mod servers;

use crate::i18n::{t, tf};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    rc::Rc,
    str::FromStr as _,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow};
use futures::StreamExt as _;
use gpui_kit::{
    component::input::{
        CompletionProvider, DefinitionProvider, EditorState, HoverProvider, InputEditsEvent, Rope, RopeExt as _,
        ShowDocumentHandler,
    },
    *,
};
use lsp_types::{
    ClientCapabilities, CompletionContext, CompletionResponse, GotoDefinitionResponse, Hover, InitializeParams,
    LocationLink, Position, PositionEncodingKind, ServerCapabilities, TextDocumentIdentifier,
    TextDocumentPositionParams, Uri, notification, request,
};
use serde_json::json;

use self::{
    rpc::{Incoming, Rpc},
    servers::ServerSpec,
};
use crate::config::{AutoInstall, Settings};

/// The running servers, by server name and project folder.
#[derive(Default)]
struct Servers {
    running: HashMap<(&'static str, PathBuf), Entity<Server>>,
    /// Servers already reported missing, to say it once.
    reported: HashSet<&'static str>,
    /// Editors waiting for their server to be installed.
    waiting: HashMap<&'static str, Vec<Waiting>>,
    /// Installs under way or just finished.
    installs: HashMap<&'static str, InstallState>,
}

impl Global for Servers {}

struct Waiting {
    state: WeakEntity<EditorState>,
    path: PathBuf,
    language: &'static str,
    root: PathBuf,
    show_document: ShowDocumentHandler,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InstallState {
    Running,
    Done { version: String, at: Instant },
    Failed { error: String, at: Instant },
}

/// Where to look for server programs instead of Feather's servers folder
/// and the PATH (the tests' fake servers).
pub struct ServersDir(pub PathBuf);

impl Global for ServersDir {}

/// Problems that extensions report (norminette...), by file and by source.
#[derive(Default)]
struct ExtraDiagnostics(HashMap<PathBuf, std::collections::BTreeMap<String, Vec<lsp_types::Diagnostic>>>);

impl Global for ExtraDiagnostics {}

/// An extension's problems for a file (they replace its earlier ones from
/// the same source); shown with the language server's.
pub fn set_extra_diagnostics(
    state: &Entity<EditorState>,
    path: &Path,
    source: &str,
    diagnostics: Vec<lsp_types::Diagnostic>,
    cx: &mut App,
) {
    cx.default_global::<ExtraDiagnostics>().0.entry(path.to_path_buf()).or_default().insert(source.to_string(), diagnostics);
    // The language server's latest, for this file.
    let key = path_to_uri(path).map(|u| u.as_str().to_string());
    let from_server: Vec<lsp_types::Diagnostic> = cx
        .try_global::<Servers>()
        .map(|servers| {
            servers
                .running
                .values()
                .filter_map(|server| key.as_ref().and_then(|k| server.read(cx).documents.get(k)).map(|d| d.diagnostics.clone()))
                .flatten()
                .collect()
        })
        .unwrap_or_default();
    show_diagnostics(state, Some(path), &from_server, cx);
}

/// Shows a file's problems: the language server's and the extensions'.
fn show_diagnostics(state: &Entity<EditorState>, path: Option<&Path>, from_server: &[lsp_types::Diagnostic], cx: &mut App) {
    let extra: Vec<lsp_types::Diagnostic> = path
        .and_then(|p| cx.try_global::<ExtraDiagnostics>().and_then(|e| e.0.get(p)))
        .map(|by_source| by_source.values().flatten().cloned().collect())
        .unwrap_or_default();
    state.update(cx, |state, cx| {
        let text = state.text().clone();
        let all: Vec<gpui_kit::component::highlighter::Diagnostic> =
            from_server.iter().chain(extra.iter()).cloned().map(Into::into).collect();
        if let Some(set) = state.diagnostics_mut() {
            set.reset(&text);
            set.extend(all);
        }
        cx.notify();
    });
}

/// What [`attach`] did.
#[derive(Debug, PartialEq)]
pub enum Attached {
    /// The file has a server (starting or running).
    Yes,
    /// Its server is being installed; the file gets it when done.
    Installing(&'static str),
    /// Its server is not installed; said once per server.
    Missing(&'static str),
    /// No server for this file (a language without one, an untitled file),
    /// or a missing server already reported.
    No,
}

/// Gives an editor its language server: the document is opened in it, and
/// the editor's completion, hover and definition ask it. `show_document`
/// opens another file (go to definition into a header). A missing server
/// is installed first, as `[lsp] auto_install` says.
pub fn attach(
    state: &Entity<EditorState>,
    path: Option<&Path>,
    language: &str,
    root: &Path,
    show_document: ShowDocumentHandler,
    cx: &mut App,
) -> Attached {
    let (Some(spec), Some(path)) = (servers::spec_for(language), path) else { return Attached::No };
    let Some(language) = spec.languages.iter().copied().find(|l| *l == language) else { return Attached::No };
    let Some(uri) = path_to_uri(path) else { return Attached::No };
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let Some(server) = server_for(spec, &root, cx) else {
        let waiting = Waiting { state: state.downgrade(), path: path.to_path_buf(), language, root, show_document };
        let servers = cx.default_global::<Servers>();
        servers.waiting.entry(spec.name).or_default().push(waiting);
        let state = servers.installs.get(spec.name).cloned();
        // Tests install nothing: their servers are fakes, or none.
        let auto = !cfg!(test) && cx.global::<Settings>().lsp.auto_install == AutoInstall::Always;
        return match state {
            Some(InstallState::Running) => Attached::Installing(spec.name),
            Some(InstallState::Failed { .. }) => report_missing(spec, cx),
            _ if auto => {
                start_install(spec, cx);
                Attached::Installing(spec.name)
            }
            _ => report_missing(spec, cx),
        };
    };
    let key = uri.as_str().to_string();
    server.update(cx, |server, cx| server.register(key.clone(), uri, state, servers::language_id(language), cx));
    let provider = Rc::new(Provider { server: server.downgrade(), uri: key, triggers: spec.triggers });
    state.update(cx, |state, _| {
        let lsp = state.lsp_mut();
        // The snippets stay in the menu, beside the server's proposals.
        lsp.completion_provider =
            Some(Rc::new(crate::snippets::SnippetProvider { inner: Some(provider.clone()), language: language.to_string() }));
        lsp.hover_provider = Some(provider.clone());
        lsp.definition_provider = Some(provider);
        lsp.show_document = Some(show_document);
    });
    Attached::Yes
}

fn report_missing(spec: &'static ServerSpec, cx: &mut App) -> Attached {
    if cx.default_global::<Servers>().reported.insert(spec.name) { Attached::Missing(spec.name) } else { Attached::No }
}

/// The servers folder in use: none in tests unless they set one.
fn servers_folder(cx: &App) -> Option<PathBuf> {
    match cx.try_global::<ServersDir>() {
        Some(dir) => Some(dir.0.clone()),
        None if cfg!(test) => None,
        None => servers::servers_dir(),
    }
}

/// The project's server for `spec`, started if needed; `None` when its
/// program is not installed.
fn server_for(spec: &'static ServerSpec, root: &Path, cx: &mut App) -> Option<Entity<Server>> {
    let key = (spec.name, root.to_path_buf());
    if let Some(server) = cx.default_global::<Servers>().running.get(&key).cloned() {
        if !matches!(server.read(cx).status, Status::Stopped) {
            return Some(server);
        }
    }
    let folder = servers_folder(cx);
    // Tests look at their own folder only, never at the PATH.
    if cfg!(test) && folder.is_none() {
        return None;
    }
    let command = servers::find_command_in(folder.as_deref(), spec)?;
    let server = cx.new(|cx| Server::start(spec, &command, root, cx));
    cx.default_global::<Servers>().running.insert(key, server.clone());
    Some(server)
}

/// Installs (or updates) a server in the background; the files waiting for
/// it get it when done.
pub fn install_server(name: &str, cx: &mut App) {
    if let Some(spec) = servers::spec_by_name(name) {
        start_install(spec, cx);
    }
}

fn start_install(spec: &'static ServerSpec, cx: &mut App) {
    let Some(folder) = servers_folder(cx) else { return };
    let servers = cx.default_global::<Servers>();
    if servers.installs.get(spec.name) == Some(&InstallState::Running) {
        return;
    }
    servers.installs.insert(spec.name, InstallState::Running);
    cx.refresh_windows();
    let installing = cx.background_spawn(async move { install::install(&folder, spec) });
    cx.spawn(async move |cx| {
        let result = installing.await;
        cx.update(|cx| finish_install(spec, result, cx));
        // The status bar's word goes after a while.
        cx.background_executor().timer(Duration::from_secs(21)).await;
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

pub(crate) fn finish_install(spec: &'static ServerSpec, result: Result<install::Installed, String>, cx: &mut App) {
    let servers = cx.default_global::<Servers>();
    let state = match result {
        Ok(installed) => InstallState::Done { version: installed.version, at: Instant::now() },
        Err(error) => InstallState::Failed { error, at: Instant::now() },
    };
    let done = matches!(state, InstallState::Done { .. });
    servers.installs.insert(spec.name, state);
    // A new version: the running ones restart with it on the next file.
    servers.running.retain(|(name, _), _| *name != spec.name);
    let waiting = if done { servers.waiting.remove(spec.name).unwrap_or_default() } else { Vec::new() };
    if done {
        servers.reported.remove(spec.name);
    }
    for file in waiting {
        if let Some(state) = file.state.upgrade() {
            attach(&state, Some(&file.path), file.language, &file.root, file.show_document, cx);
        }
    }
    cx.refresh_windows();
}

/// Removes Feather's copy of a server, stopping it first.
pub fn remove_server(name: &str, cx: &mut App) -> Result<(), String> {
    let spec = servers::spec_by_name(name).ok_or(t("serveur inconnu"))?;
    let folder = servers_folder(cx).ok_or(t("pas de dossier de serveurs"))?;
    let servers = cx.default_global::<Servers>();
    servers.running.retain(|(name, _), _| *name != spec.name);
    servers.installs.remove(spec.name);
    install::remove(&folder, spec)
}

/// What the status bar says about installs: (text, is it an error).
pub fn install_status(cx: &App) -> Option<(SharedString, bool)> {
    let servers = cx.try_global::<Servers>()?;
    servers.installs.iter().find_map(|(name, state)| match state {
        InstallState::Running => {
            let size = servers::spec_by_name(name).map(|s| s.size).unwrap_or("");
            Some((tf("Installation de {} ({})…", &[&name.to_string(), &size.to_string()]).into(), false))
        }
        InstallState::Done { version, at } if at.elapsed() < Duration::from_secs(6) => {
            Some((format!("{name} {version} installé").trim().to_string().into(), false))
        }
        InstallState::Failed { error, at } if at.elapsed() < Duration::from_secs(20) => {
            Some((tf("Installation de {} impossible : {}", &[&name.to_string(), &error.to_string()]).into(), true))
        }
        _ => None,
    })
}

/// Each known server and where it stands, for the settings page.
pub fn server_rows(cx: &App) -> Vec<(&'static ServerSpec, String)> {
    let folder = servers_folder(cx);
    let installs = cx.try_global::<Servers>().map(|s| s.installs.clone()).unwrap_or_default();
    servers::SERVERS
        .iter()
        .map(|spec| {
            let status = match installs.get(spec.name) {
                Some(InstallState::Running) => t("installation…").to_string(),
                _ => match folder.as_deref().and_then(|dir| install::installed(dir, spec)) {
                    Some(installed) if installed.version.is_empty() => t("installé par Feather").to_string(),
                    Some(installed) => tf("installé par Feather ({})", &[&installed.version]),
                    None if !cfg!(test) && servers::find_command_in(None, spec).is_some() => {
                        t("trouvé sur le système").to_string()
                    }
                    None => t("pas installé").to_string(),
                },
            };
            (spec, status)
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Starting,
    Ready,
    Failed(String),
    Stopped,
}

pub struct Server {
    spec: &'static ServerSpec,
    pub status: Status,
    rpc: Option<Arc<Rpc>>,
    capabilities: Option<ServerCapabilities>,
    /// Columns counted in UTF-16 units (the protocol's default) rather than
    /// in characters, like the editor.
    utf16: bool,
    documents: HashMap<String, Document>,
    child: Option<Child>,
    _tasks: Vec<Task<()>>,
}

struct Document {
    uri: Uri,
    state: WeakEntity<EditorState>,
    language_id: &'static str,
    version: i32,
    opened: bool,
    /// Its last diagnostics (columns in characters), kept to be shown again
    /// with an extension's.
    diagnostics: Vec<lsp_types::Diagnostic>,
    /// The text the server has. Compared rather than tracked with a flag:
    /// the editor asks for completions before its change event reaches us.
    sent: Option<Rope>,
    flush: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl Server {
    fn start(spec: &'static ServerSpec, command: &Path, root: &Path, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            spec,
            status: Status::Starting,
            rpc: None,
            capabilities: None,
            utf16: true,
            documents: HashMap::new(),
            child: None,
            _tasks: Vec::new(),
        };
        let mut process = std::process::Command::new(command);
        process.args(spec.args).current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(log_file(spec));
        // A server just written (a fresh install) can be "busy" for an
        // instant, while another thread of Feather starts a program: retry.
        let mut tries = 0;
        let mut child = loop {
            match process.spawn() {
                Ok(child) => break child,
                Err(e) if e.raw_os_error() == Some(26) && tries < 40 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(e) => {
                    this.status = Status::Failed(format!("{} : {e}", spec.name));
                    return this;
                }
            }
        };
        let (Some(stdout), Some(stdin)) = (child.stdout.take(), child.stdin.take()) else {
            this.status = Status::Failed(tf("{} : pas d'entrée/sortie", &[spec.name]));
            return this;
        };
        let settings = serde_json::from_str(spec.settings).unwrap_or(serde_json::Value::Null);
        let (rpc, mut incoming) = Rpc::start(stdout, stdin, settings.clone());
        this.child = Some(child);
        this.rpc = Some(rpc.clone());
        let initializing = initialize(rpc, spec, root.to_path_buf());
        this._tasks.push(cx.spawn(async move |this, cx| {
            let result = initializing.await;
            this.update(cx, |this, cx| match result {
                Ok((capabilities, utf16)) => this.ready(capabilities, utf16, cx),
                Err(e) => this.status = Status::Failed(format!("{} : {e}", this.spec.name)),
            })
            .ok();
        }));
        this._tasks.push(cx.spawn(async move |this, cx| {
            while let Some(message) = incoming.next().await {
                if this.update(cx, |this, cx| this.on_incoming(message, cx)).is_err() {
                    break;
                }
            }
        }));
        this
    }

    fn ready(&mut self, capabilities: ServerCapabilities, utf16: bool, cx: &mut Context<Self>) {
        self.capabilities = Some(capabilities);
        self.utf16 = utf16;
        self.status = Status::Ready;
        let keys: Vec<String> = self.documents.keys().cloned().collect();
        for key in keys {
            self.open(&key, cx);
        }
    }

    fn register(
        &mut self,
        key: String,
        uri: Uri,
        state: &Entity<EditorState>,
        language_id: &'static str,
        cx: &mut Context<Self>,
    ) {
        let changed_key = key.clone();
        let closed_key = key.clone();
        let changes = cx.subscribe(state, move |this, _, _: &InputEditsEvent, cx| this.changed(&changed_key, cx));
        let release = cx.observe_release(state, move |this, _, cx| this.close(&closed_key, cx));
        self.documents.insert(key.clone(), Document {
            uri,
            state: state.downgrade(),
            language_id,
            version: 0,
            opened: false,
            sent: None,
            diagnostics: Vec::new(),
            flush: None,
            _subscriptions: [changes, release],
        });
        if self.status == Status::Ready {
            self.open(&key, cx);
        }
    }

    fn open(&mut self, key: &str, cx: &mut Context<Self>) {
        let (Some(rpc), Some(doc)) = (self.rpc.clone(), self.documents.get_mut(key)) else { return };
        let Some(state) = doc.state.upgrade() else { return };
        let rope = state.read(cx).text().clone();
        let text = rope.to_string();
        doc.version = 1;
        doc.opened = true;
        doc.sent = Some(rope);
        let _ = rpc.notify::<notification::DidOpenTextDocument>(lsp_types::DidOpenTextDocumentParams {
            text_document: lsp_types::TextDocumentItem {
                uri: doc.uri.clone(),
                language_id: doc.language_id.to_string(),
                version: doc.version,
                text,
            },
        });
    }

    fn changed(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(doc) = self.documents.get_mut(key) else { return };
        let key = key.to_string();
        doc.flush = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            this.update(cx, |this, cx| {
                let text = this.documents.get(&key).and_then(|d| d.state.upgrade()).map(|s| s.read(cx).text().clone());
                if let Some(text) = text {
                    this.flush(&key, &text);
                }
            })
            .ok();
        }));
    }

    /// Sends the text if it is not the one the server has. The text comes
    /// from the caller: while the editor asks for completions, its state is
    /// busy and cannot be read.
    fn flush(&mut self, key: &str, text: &Rope) {
        let (Some(rpc), Some(doc)) = (self.rpc.clone(), self.documents.get_mut(key)) else { return };
        if !doc.opened || doc.sent.as_ref() == Some(text) {
            return;
        }
        doc.sent = Some(text.clone());
        doc.flush = None;
        doc.version += 1;
        let _ = rpc.notify::<notification::DidChangeTextDocument>(lsp_types::DidChangeTextDocumentParams {
            text_document: lsp_types::VersionedTextDocumentIdentifier { uri: doc.uri.clone(), version: doc.version },
            content_changes: vec![lsp_types::TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: text.to_string(),
            }],
        });
    }

    fn close(&mut self, key: &str, _: &mut Context<Self>) {
        let Some(doc) = self.documents.remove(key) else { return };
        if let (Some(rpc), true) = (&self.rpc, doc.opened) {
            let _ = rpc.notify::<notification::DidCloseTextDocument>(lsp_types::DidCloseTextDocumentParams {
                text_document: TextDocumentIdentifier { uri: doc.uri },
            });
        }
    }

    fn on_incoming(&mut self, message: Incoming, cx: &mut Context<Self>) {
        match message {
            Incoming::Closed => {
                self.status = Status::Stopped;
                self.rpc = None;
            }
            Incoming::Notification { method, params } if method == "textDocument/publishDiagnostics" => {
                let Ok(params) = serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(params) else { return };
                let Some(state) = self.documents.get(params.uri.as_str()).and_then(|d| d.state.upgrade()) else {
                    return;
                };
                let utf16 = self.utf16;
                let text = state.read(cx).text().clone();
                let diagnostics: Vec<lsp_types::Diagnostic> = params
                    .diagnostics
                    .into_iter()
                    .map(|mut d| {
                        if utf16 {
                            d.range.start = from_utf16(&text, d.range.start);
                            d.range.end = from_utf16(&text, d.range.end);
                        }
                        d
                    })
                    .collect();
                if let Some(doc) = self.documents.get_mut(params.uri.as_str()) {
                    doc.diagnostics = diagnostics.clone();
                }
                let path = uri_to_path(&params.uri);
                show_diagnostics(&state, path.as_deref(), &diagnostics, cx);
            }
            Incoming::Notification { .. } => {}
        }
    }

    /// The protocol's position of a byte offset.
    fn position(&self, text: &Rope, offset: usize) -> Position {
        let position = text.offset_to_position(offset);
        if self.utf16 { to_utf16(text, position) } else { position }
    }

    fn document_position(&self, key: &str, text: &Rope, offset: usize) -> Option<TextDocumentPositionParams> {
        let doc = self.documents.get(key)?;
        Some(TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri: doc.uri.clone() },
            position: self.position(text, offset),
        })
    }
}

impl Drop for Server {
    /// The server process goes with Feather (or with a restart).
    fn drop(&mut self) {
        if let Some(rpc) = &self.rpc {
            let _ = rpc.notify::<notification::Exit>(());
        }
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The server's error output, kept in the state folder for when it fails.
fn log_file(spec: &ServerSpec) -> Stdio {
    let file = crate::session::state_dir().and_then(|dir| {
        let dir = dir.join("logs");
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::File::create(dir.join(format!("{}.log", spec.name))).ok()
    });
    file.map(Stdio::from).unwrap_or_else(Stdio::null)
}

/// The handshake: what Feather can do, what the server can.
async fn initialize(rpc: Arc<Rpc>, spec: &'static ServerSpec, root: PathBuf) -> Result<(ServerCapabilities, bool)> {
    let root_uri = path_to_uri(&root).ok_or_else(|| anyhow!("dossier illisible"))?;
    let capabilities: ClientCapabilities = serde_json::from_value(json!({
        // Columns in characters, as the editor counts them; UTF-16 otherwise.
        "general": { "positionEncodings": ["utf-32", "utf-16"] },
        "textDocument": {
            "synchronization": { "dynamicRegistration": false, "didSave": false },
            "completion": {
                "contextSupport": true,
                "completionItem": {
                    "snippetSupport": false,
                    "labelDetailsSupport": true,
                    "documentationFormat": ["markdown", "plaintext"],
                },
            },
            "hover": { "contentFormat": ["markdown", "plaintext"] },
            "definition": { "linkSupport": true },
            "publishDiagnostics": { "versionSupport": true },
        },
    }))?;
    let options = (spec.name == "clangd").then(|| json!({ "fallbackFlags": servers::clangd_fallback_flags(&root) }));
    #[allow(deprecated)]
    let params = InitializeParams {
        process_id: Some(std::process::id()),
        root_uri: Some(root_uri.clone()),
        workspace_folders: Some(vec![lsp_types::WorkspaceFolder {
            uri: root_uri,
            name: root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        }]),
        capabilities,
        initialization_options: options,
        client_info: Some(lsp_types::ClientInfo {
            name: "feather".into(),
            version: Some(env!("CARGO_PKG_VERSION").into()),
        }),
        ..Default::default()
    };
    let result = rpc.request::<request::Initialize>(params).await?;
    rpc.notify::<notification::Initialized>(lsp_types::InitializedParams {})?;
    // Also pushed, for servers that do not ask.
    let settings: serde_json::Value = serde_json::from_str(spec.settings).unwrap_or_default();
    rpc.notify::<notification::DidChangeConfiguration>(lsp_types::DidChangeConfigurationParams { settings })?;
    let utf16 = result.capabilities.position_encoding.as_ref() != Some(&PositionEncodingKind::UTF32);
    Ok((result.capabilities, utf16))
}

/// What the editor asks, passed on to the server.
struct Provider {
    server: WeakEntity<Server>,
    uri: String,
    triggers: &'static [char],
}

impl Provider {
    /// Runs `ask` with the server (text sent first if it changed), or gives
    /// `empty` when the server is not ready.
    fn ask<T: 'static>(
        &self,
        text: &Rope,
        offset: usize,
        empty: T,
        cx: &mut App,
        ask: impl FnOnce(&Arc<Rpc>, TextDocumentPositionParams) -> std::pin::Pin<Box<dyn Future<Output = Result<T>>>>,
    ) -> Task<Result<T>> {
        let Some(server) = self.server.upgrade() else { return Task::ready(Ok(empty)) };
        let request = server.update(cx, |server, _| {
            if server.status != Status::Ready {
                return None;
            }
            server.flush(&self.uri, text);
            let rpc = server.rpc.clone()?;
            let position = server.document_position(&self.uri, text, offset)?;
            Some(ask(&rpc, position))
        });
        match request {
            Some(request) => cx.spawn(async move |_| request.await),
            None => Task::ready(Ok(empty)),
        }
    }
}

impl CompletionProvider for Provider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        // While typing a name, the editor sends the word as "trigger
        // character"; servers only take their own trigger characters there
        // (clangd answers nothing), so a name is an ordinary request.
        let trigger = match &trigger.trigger_character {
            Some(c) if trigger.trigger_kind == lsp_types::CompletionTriggerKind::TRIGGER_CHARACTER
                && !(c.chars().count() == 1 && c.chars().all(|c| self.triggers.contains(&c))) =>
            {
                CompletionContext { trigger_kind: lsp_types::CompletionTriggerKind::INVOKED, trigger_character: None }
            }
            _ => trigger,
        };
        let word = name_before(text, offset);
        self.ask(text, offset, CompletionResponse::Array(Vec::new()), cx, |rpc, position| {
            let request = rpc.request::<request::Completion>(lsp_types::CompletionParams {
                text_document_position: position,
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
                context: Some(trigger),
            });
            Box::pin(async move {
                let response = request.await?.unwrap_or(CompletionResponse::Array(Vec::new()));
                Ok(replacing_the_name(response, word))
            })
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        new_text.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_' || self.triggers.contains(&c))
    }
}

impl HoverProvider for Provider {
    fn hover(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<Result<Option<Hover>>> {
        self.ask(text, offset, None, cx, |rpc, position| {
            let request = rpc.request::<request::HoverRequest>(lsp_types::HoverParams {
                text_document_position_params: position,
                work_done_progress_params: Default::default(),
            });
            Box::pin(request)
        })
    }
}

impl DefinitionProvider for Provider {
    fn definitions(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<Result<Vec<LocationLink>>> {
        self.ask(text, offset, Vec::new(), cx, |rpc, position| {
            let request = rpc.request::<request::GotoDefinition>(lsp_types::GotoDefinitionParams {
                text_document_position_params: position,
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            });
            Box::pin(async move { Ok(request.await?.map(location_links).unwrap_or_default()) })
        })
    }
}

/// The name being typed before the cursor (letters, digits, `_`), as a
/// range in characters: `t` in `self.t`, not `self.t`.
pub(crate) fn name_before(text: &Rope, offset: usize) -> lsp_types::Range {
    let end = text.offset_to_position(offset);
    let line: Vec<char> = text.slice_line(end.line as usize).to_string().chars().collect();
    let mut start = (end.character as usize).min(line.len());
    while start > 0 && (line[start - 1].is_alphanumeric() || line[start - 1] == '_') {
        start -= 1;
    }
    lsp_types::Range::new(Position::new(end.line, start as u32), end)
}

/// Proposals that do not say what they replace replace the name being
/// typed. Otherwise the editor replaces all it has followed since the
/// menu opened: `self.t` + `test` gave `test`, the `self.` gone.
fn replacing_the_name(response: CompletionResponse, word: lsp_types::Range) -> CompletionResponse {
    let fix = |mut item: lsp_types::CompletionItem| {
        if item.text_edit.is_none() {
            let new_text = item.insert_text.clone().unwrap_or_else(|| item.label.clone());
            item.text_edit = Some(lsp_types::CompletionTextEdit::Edit(lsp_types::TextEdit { range: word, new_text }));
        }
        item
    };
    match response {
        CompletionResponse::Array(items) => CompletionResponse::Array(items.into_iter().map(fix).collect()),
        CompletionResponse::List(mut list) => {
            list.items = list.items.into_iter().map(fix).collect();
            CompletionResponse::List(list)
        }
    }
}

/// A definition answer, in the one shape the editor takes.
fn location_links(response: GotoDefinitionResponse) -> Vec<LocationLink> {
    let link = |location: lsp_types::Location| LocationLink {
        origin_selection_range: None,
        target_uri: location.uri,
        target_range: location.range,
        target_selection_range: location.range,
    };
    match response {
        GotoDefinitionResponse::Scalar(location) => vec![link(location)],
        GotoDefinitionResponse::Array(locations) => locations.into_iter().map(link).collect(),
        GotoDefinitionResponse::Link(links) => links,
    }
}

/// A character column as UTF-16 units.
fn to_utf16(text: &Rope, position: Position) -> Position {
    let row = position.line as usize;
    if row >= text.lines_len() {
        return position;
    }
    let line = text.slice_line(row);
    let chars = (position.character as usize).min(line.len_chars());
    let byte = line.char_to_byte_idx(chars);
    Position::new(position.line, line.byte_to_utf16_idx(byte) as u32)
}

/// A UTF-16 column as characters.
fn from_utf16(text: &Rope, position: Position) -> Position {
    let row = position.line as usize;
    if row >= text.lines_len() {
        return position;
    }
    let line = text.slice_line(row);
    let units = (position.character as usize).min(line.byte_to_utf16_idx(line.len()));
    let byte = line.utf16_to_byte_idx(units);
    Position::new(position.line, line.byte_to_char_idx(byte) as u32)
}

/// `file:///…`, with the characters a URI cannot hold escaped.
pub fn path_to_uri(path: &Path) -> Option<Uri> {
    let path = path.to_str()?;
    let path = path.replace('\\', "/");
    let mut uri = String::from(if path.starts_with('/') { "file://" } else { "file:///" });
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => uri.push(byte as char),
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    Uri::from_str(&uri).ok()
}

/// The file of a `file://` URI.
pub fn uri_to_path(uri: &Uri) -> Option<PathBuf> {
    let rest = uri.as_str().strip_prefix("file://")?;
    let mut bytes = Vec::with_capacity(rest.len());
    let mut chars = rest.bytes();
    while let Some(byte) = chars.next() {
        if byte == b'%' {
            let hex: Vec<u8> = chars.by_ref().take(2).collect();
            let value = std::str::from_utf8(&hex).ok().and_then(|h| u8::from_str_radix(h, 16).ok())?;
            bytes.push(value);
        } else {
            bytes.push(byte);
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    // file:///C:/… on Windows.
    let path = if cfg!(windows) { path.trim_start_matches('/').to_string() } else { path };
    Some(PathBuf::from(path))
}


/// Text edits of files, as a server sent them (columns in UTF-16 units
/// when `utf16`): see [`byte_edits`].
pub struct Edits {
    pub utf16: bool,
    pub files: Vec<(PathBuf, Vec<lsp_types::TextEdit>)>,
}

/// What asking the server of a file gave.
pub enum Asked {
    /// No server has this file (none for its language, or not installed).
    NoServer,
    /// Still starting.
    NotReady,
    /// Its server cannot do that (its name).
    Unsupported(&'static str),
    Sent(Task<Result<Edits>>),
}

/// The running server that has `path` open, and the file's key there.
fn server_of(path: &Path, cx: &App) -> Option<(Entity<Server>, String)> {
    let key = path_to_uri(path)?.as_str().to_string();
    let servers = cx.try_global::<Servers>()?;
    servers.running.values().find(|s| s.read(cx).documents.contains_key(&key)).map(|s| (s.clone(), key))
}

/// Asks `path`'s server: `supported` reads its capabilities, `send` makes
/// the request (the text sent first if it changed).
fn ask_server(
    path: &Path,
    text: &Rope,
    cx: &mut App,
    supported: impl FnOnce(&ServerCapabilities) -> bool,
    send: impl FnOnce(&Arc<Rpc>, &Server, &str) -> Option<std::pin::Pin<Box<dyn Future<Output = Result<Vec<(PathBuf, Vec<lsp_types::TextEdit>)>>>>>>,
) -> Asked {
    let Some((server, key)) = server_of(path, cx) else { return Asked::NoServer };
    server.update(cx, |server, cx| {
        if server.status != Status::Ready {
            return Asked::NotReady;
        }
        if !server.capabilities.as_ref().is_some_and(supported) {
            return Asked::Unsupported(server.spec.name);
        }
        server.flush(&key, text);
        let Some(rpc) = server.rpc.clone() else { return Asked::NotReady };
        let Some(request) = send(&rpc, server, &key) else { return Asked::NotReady };
        let utf16 = server.utf16;
        Asked::Sent(cx.spawn(async move |_, _| Ok(Edits { utf16, files: request.await? })))
    })
}

fn yes<T>(capability: &Option<lsp_types::OneOf<bool, T>>) -> bool {
    matches!(capability, Some(lsp_types::OneOf::Left(true)) | Some(lsp_types::OneOf::Right(_)))
}

/// F2: renames the symbol at `offset` everywhere the server knows of.
pub fn rename(path: &Path, text: &Rope, offset: usize, new_name: String, cx: &mut App) -> Asked {
    ask_server(path, text, cx, |c| yes(&c.rename_provider), |rpc, server, key| {
        let position = server.document_position(key, text, offset)?;
        let request = rpc.request::<request::Rename>(lsp_types::RenameParams {
            text_document_position: position,
            new_name,
            work_done_progress_params: Default::default(),
        });
        Some(Box::pin(async move { Ok(request.await?.map(workspace_edit_files).unwrap_or_default()) }))
    })
}

/// Whether `path`'s server is ready and formats files.
pub fn can_format(path: &Path, cx: &App) -> bool {
    server_of(path, cx).is_some_and(|(server, _)| {
        let server = server.read(cx);
        server.status == Status::Ready && server.capabilities.as_ref().is_some_and(|c| yes(&c.document_formatting_provider))
    })
}

/// shift-alt-f: the server's formatting of the whole file.
pub fn format(path: &Path, text: &Rope, tab_size: u32, insert_spaces: bool, cx: &mut App) -> Asked {
    let path_buf = path.to_path_buf();
    ask_server(path, text, cx, |c| yes(&c.document_formatting_provider), move |rpc, server, key| {
        let uri = server.documents.get(key)?.uri.clone();
        let request = rpc.request::<request::Formatting>(lsp_types::DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri },
            options: lsp_types::FormattingOptions { tab_size, insert_spaces, ..Default::default() },
            work_done_progress_params: Default::default(),
        });
        Some(Box::pin(async move { Ok(vec![(path_buf, request.await?.unwrap_or_default())]) }))
    })
}

/// A rename's answer, file by file (either of the protocol's two forms).
fn workspace_edit_files(edit: lsp_types::WorkspaceEdit) -> Vec<(PathBuf, Vec<lsp_types::TextEdit>)> {
    use lsp_types::{DocumentChangeOperation, DocumentChanges, OneOf};
    let mut files: Vec<(PathBuf, Vec<lsp_types::TextEdit>)> = Vec::new();
    let mut add = |uri: &Uri, edits: Vec<lsp_types::TextEdit>| {
        if let Some(path) = uri_to_path(uri) {
            match files.iter_mut().find(|(p, _)| *p == path) {
                Some((_, all)) => all.extend(edits),
                None => files.push((path, edits)),
            }
        }
    };
    let document_edit = |edit: lsp_types::TextDocumentEdit| {
        let edits = edit
            .edits
            .into_iter()
            .map(|e| match e {
                OneOf::Left(e) => e,
                OneOf::Right(annotated) => annotated.text_edit,
            })
            .collect::<Vec<_>>();
        (edit.text_document.uri, edits)
    };
    match edit.document_changes {
        Some(DocumentChanges::Edits(edits)) => {
            for e in edits {
                let (uri, edits) = document_edit(e);
                add(&uri, edits);
            }
        }
        Some(DocumentChanges::Operations(operations)) => {
            for operation in operations {
                if let DocumentChangeOperation::Edit(e) = operation {
                    let (uri, edits) = document_edit(e);
                    add(&uri, edits);
                }
            }
        }
        None => {
            for (uri, edits) in edit.changes.unwrap_or_default() {
                add(&uri, edits);
            }
        }
    }
    files
}

/// `edits` as byte ranges of `text` (the file as the server saw it), the
/// last first: applied in this order, each leaves the next ones' place.
pub fn byte_edits(text: &Rope, edits: &[lsp_types::TextEdit], utf16: bool) -> Vec<(std::ops::Range<usize>, String)> {
    let at = |p: Position| text.position_to_offset(&if utf16 { from_utf16(text, p) } else { p });
    let mut out: Vec<_> = edits.iter().map(|e| (at(e.range.start)..at(e.range.end), e.new_text.clone())).collect();
    out.sort_by(|a, b| b.0.start.cmp(&a.0.start));
    out
}

#[cfg(test)]
mod tests {
    // No glob import: with test-support, gpui's `test` macro would shadow
    // Rust's own #[test].
    use std::{path::Path, str::FromStr as _};

    use gpui_kit::component::input::Rope;
    use lsp_types::{GotoDefinitionResponse, Position, Uri};

    use super::{from_utf16, location_links, name_before, path_to_uri, replacing_the_name, to_utf16, uri_to_path};

    #[test]
    fn paths_and_uris_go_both_ways() {
        let path = Path::new("/home/me/my libft/ft_é.c");
        let uri = path_to_uri(path).unwrap();
        assert_eq!(uri.as_str(), "file:///home/me/my%20libft/ft_%C3%A9.c");
        assert_eq!(uri_to_path(&uri).unwrap(), path);
    }

    #[test]
    fn columns_convert_between_characters_and_utf16() {
        // An emoji is one character but two UTF-16 units.
        let text = Rope::from("a😀b\nx");
        assert_eq!(to_utf16(&text, Position::new(0, 2)), Position::new(0, 3));
        assert_eq!(from_utf16(&text, Position::new(0, 3)), Position::new(0, 2));
        assert_eq!(to_utf16(&text, Position::new(1, 1)), Position::new(1, 1));
        assert_eq!(from_utf16(&text, Position::new(5, 0)), Position::new(5, 0), "past the end: unchanged");
    }

    #[test]
    fn a_proposal_replaces_only_the_name_being_typed() {
        let text = Rope::from("    self.t\n");
        let word = name_before(&text, 10);
        assert_eq!((word.start, word.end), (Position::new(0, 9), Position::new(0, 10)), "t, not self.t");
        let item = lsp_types::CompletionItem { label: "test".into(), ..Default::default() };
        let lsp_types::CompletionResponse::Array(items) = replacing_the_name(lsp_types::CompletionResponse::Array(vec![item]), word) else {
            panic!()
        };
        let Some(lsp_types::CompletionTextEdit::Edit(edit)) = &items[0].text_edit else { panic!() };
        assert_eq!((edit.range, edit.new_text.as_str()), (word, "test"));
    }

    #[test]
    fn definitions_come_back_as_links() {
        let uri = Uri::from_str("file:///a.c").unwrap();
        let range = lsp_types::Range::new(Position::new(1, 0), Position::new(1, 4));
        let links = location_links(GotoDefinitionResponse::Scalar(lsp_types::Location::new(uri.clone(), range)));
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target_uri, uri);
        assert_eq!(links[0].target_selection_range, range);
    }
}
