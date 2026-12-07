//! The main window: a dock with the file list, the editor and the terminal.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    base::{
        Placement,
        actions::{SelectDown, SelectUp},
    },
    component::{
        ActiveTheme as _, Icon, TitleBar,
        input::ShowDocumentHandler,
        dock::{
            BasePanel, DockArea, DockLayout, DockPlacement, DockSkin, InsertTarget, NodeId, PaneNode, PaneRef,
            Panel, PanelId, PanelStyle, panel_handle,
        },
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::i18n::{t, tf};
use crate::{
    config,
    editor_panel::{self, EditorPanel},
    explorer::{self, ExplorerEvent, ExplorerPanel, ICON_FONT, file_icon},
    palette::{Palette, PaletteCommand, PaletteEvent},
    lsp, perf, session,
    settings_page::SettingsPanel,
    skin::FeatherSkin,
    terminal::TerminalPanel,
};

/// Runs an extension's command (the palette, or the key it chose).
#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(namespace = feather, no_json)]
pub struct RunExtensionCommand {
    pub id: String,
}

actions!(
    feather,
    [
        ToggleTerminal,
        ToggleExplorer,
        FocusEditor,
        FocusExplorer,
        CloseTab,
        TerminalToFileFolder,
        OpenFileFinder,
        OpenCommands,
        GoToLine,
        OpenSettings,
        OpenSettingsFile,
        OpenKeymap,
        ZoomIn,
        ZoomOut,
        ResetZoom,
        NextTab,
        PreviousTab,
        Quit,
        MovePanelLeft,
        MovePanelRight,
        MovePanelDown,
        MovePanelCenter,
        OpenBeside,
        OpenBelow,
        FocusGroup1,
        FocusGroup2,
        FocusGroup3,
        FocusGroup4,
        CreatePreset,
        OpenPreset,
        InstallLanguageServer,
        ToggleErrorArrows,
        OpenExtensions,
        SearchProject,
        ToggleZen,
        SyncConfig,
        InsertSnippet,
        CreateSnippet,
        OpenThemeCreator,
        /// ctrl-shift-g: the Git tab, beside the file list.
        ShowGit,
        /// F2: renames the symbol under the cursor, everywhere.
        RenameSymbol,
        /// A file or folder added with --add, out of the list.
        RemoveFromWorkspace,
        /// shift-alt-f: formats the file.
        FormatFile,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        /// ctrl-shift-v in a Markdown file: its preview beside it.
        MarkdownPreview,
    ]
);

/// Where a new editor goes: into a code area, or into a new one beside it.
#[derive(Clone, Copy)]
enum Place {
    Group(NodeId),
    Beside(NodeId, Placement),
}

/// The file to open (if the path is one) and the project folder: the path
/// itself, a file's folder, or the current folder.
/// Recent projects for the welcome screen, without this one.
fn recent_projects(this_one: &Path) -> Vec<PathBuf> {
    match crate::session::state_dir() {
        Some(dir) => crate::welcome::recent_projects(&dir.join("sessions"), this_one, 6),
        None => Vec::new(),
    }
}

pub fn project_of(path: Option<PathBuf>) -> (Option<PathBuf>, PathBuf) {
    let cwd = std::env::current_dir().unwrap_or_default();
    match path {
        Some(p) if p.is_dir() => (None, p),
        Some(p) => {
            let dir = p.parent().filter(|d| !d.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or(cwd);
            (Some(p), dir)
        }
        None => (None, cwd),
    }
}

/// An extension's problem as the protocol's diagnostic (columns from 0, in
/// characters; to the end of the line when it gives no end).
fn extension_diagnostic(text: &gpui_kit::component::input::Rope, problem: crate::extensions::Problem, source: &str) -> lsp_types::Diagnostic {
    use gpui_kit::component::input::RopeExt as _;
    let line = problem.line - 1;
    let line_chars = if line < text.lines_len() { text.slice_line(line).len_chars() } else { 0 };
    let start = (problem.column - 1).min(line_chars);
    let end = problem.end_column.map_or(line_chars, |c| (c - 1).min(line_chars)).max(start + 1);
    let severity = match problem.severity.as_str() {
        "error" => lsp_types::DiagnosticSeverity::ERROR,
        "info" => lsp_types::DiagnosticSeverity::INFORMATION,
        "hint" => lsp_types::DiagnosticSeverity::HINT,
        _ => lsp_types::DiagnosticSeverity::WARNING,
    };
    lsp_types::Diagnostic {
        range: lsp_types::Range::new(
            lsp_types::Position::new(line as u32, start as u32),
            lsp_types::Position::new(line as u32, end as u32),
        ),
        severity: Some(severity),
        source: Some(source.to_string()),
        message: problem.message,
        ..Default::default()
    }
}

fn window_state(window: &Window) -> session::WindowState {
    let (bounds, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
    };
    // On Linux, the bounds include the shadow Feather draws around its
    // window; saved with it, the window would grow by it at each launch.
    let inset = window.client_inset().map(f32::from).unwrap_or(0.);
    session::WindowState {
        x: f32::from(bounds.origin.x) + inset,
        y: f32::from(bounds.origin.y) + inset,
        width: f32::from(bounds.size.width) - 2. * inset,
        height: f32::from(bounds.size.height) - 2. * inset,
        maximized,
    }
}

/// What the palette can ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Question {
    NewPreset,
    OpenPreset,
    InstallServer,
    /// A path to open, when the system has no file chooser.
    OpenPath,
    /// A snippet of the current file's language, at the cursor.
    Snippet,
    /// The prefix of a new snippet (the selection is its body).
    NewSnippet,
    /// The new name of the symbol under the cursor (F2).
    Rename,
    /// A file or folder added to the list, to take out of it.
    RemoveRoot,
}

/// Opens a folder in its window (main's open_request): the welcome
/// screen's folders. Absent in tests.
pub struct ProjectOpener(pub Rc<dyn Fn(PathBuf, &mut App)>);

impl Global for ProjectOpener {}

pub fn init(cx: &mut App) {
    explorer::init(cx);
    editor_panel::init(cx);
    crate::pdf_view::init(cx);

    cx.bind_keys([
        KeyBinding::new("ctrl-`", ToggleTerminal, None),
        // alt-t, one hand: alt-` is GNOME's (switch between an app's
        // windows) and ctrl-alt-` needs both hands.
        KeyBinding::new("alt-t", TerminalToFileFolder, None),
        KeyBinding::new("ctrl-p", OpenFileFinder, None),
        KeyBinding::new("ctrl-o", crate::welcome::OpenFileDialog, None),
        KeyBinding::new("ctrl-k ctrl-o", crate::welcome::OpenFolderDialog, None),
        KeyBinding::new("ctrl-n", crate::welcome::NewFile, None),
        // Only in the editor: in the terminal, ctrl-shift-v pastes.
        KeyBinding::new("ctrl-shift-v", MarkdownPreview, Some("EditorPanel")),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("ctrl-shift-x", OpenExtensions, None),
        KeyBinding::new("ctrl-shift-f", SearchProject, None),
        // Zen: the code alone. Both forms, for who keeps ctrl down.
        KeyBinding::new("ctrl-k z", ToggleZen, None),
        KeyBinding::new("ctrl-k ctrl-z", ToggleZen, None),
        // Zoom every text, like VSCode; ctrl-+ is ctrl-shift-= on most layouts.
        KeyBinding::new("ctrl-=", ZoomIn, None),
        KeyBinding::new("ctrl-+", ZoomIn, None),
        KeyBinding::new("ctrl-shift-=", ZoomIn, None),
        KeyBinding::new("ctrl--", ZoomOut, None),
        KeyBinding::new("ctrl-0", ResetZoom, None),
        // Next or previous open file, in every tab mode.
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("ctrl-pagedown", NextTab, None),
        KeyBinding::new("ctrl-pageup", PreviousTab, None),
        KeyBinding::new("ctrl-shift-p", OpenCommands, None),
        // Only in the editor: in the terminal, ctrl-g cancels the shell line.
        KeyBinding::new("ctrl-g", GoToLine, Some("EditorPanel")),
        KeyBinding::new("ctrl-b", ToggleExplorer, None),
        // Like VSCode: ctrl-1 to ctrl-4 go to the code areas, left to right
        // then top to bottom (ctrl-1 with a single one: back to the code).
        KeyBinding::new("ctrl-1", FocusGroup1, None),
        KeyBinding::new("ctrl-2", FocusGroup2, None),
        KeyBinding::new("ctrl-3", FocusGroup3, None),
        KeyBinding::new("ctrl-4", FocusGroup4, None),
        // Split: pick a file, it opens in a new area beside or below.
        KeyBinding::new("ctrl-\\", OpenBeside, None),
        KeyBinding::new("ctrl-shift-\\", OpenBelow, None),
        KeyBinding::new("ctrl-|", OpenBelow, None),
        KeyBinding::new("ctrl-shift-e", FocusExplorer, None),
        KeyBinding::new("ctrl-shift-g", ShowGit, None),
        KeyBinding::new("f2", RenameSymbol, Some("EditorPanel")),
        KeyBinding::new("shift-alt-f", FormatFile, Some("EditorPanel")),
        // ctrl-k + an arrow: the panel next to this one (like Vim's ctrl-w).
        KeyBinding::new("ctrl-k left", FocusLeft, None),
        KeyBinding::new("ctrl-k right", FocusRight, None),
        KeyBinding::new("ctrl-k up", FocusUp, None),
        KeyBinding::new("ctrl-k down", FocusDown, None),
        KeyBinding::new("ctrl-k ctrl-left", FocusLeft, None),
        KeyBinding::new("ctrl-k ctrl-right", FocusRight, None),
        KeyBinding::new("ctrl-k ctrl-up", FocusUp, None),
        KeyBinding::new("ctrl-k ctrl-down", FocusDown, None),
        KeyBinding::new("ctrl-q", Quit, None),
        // Only in the editor: in the terminal, ctrl-w deletes the last word.
        KeyBinding::new("ctrl-w", CloseTab, Some("EditorPanel")),
    ]);
    // Send the focused panel to an edge with ctrl-shift-arrow. Scoped to the
    // movable panels, so the editor keeps ctrl-shift-arrow for selecting
    // words. Not ctrl-alt-arrows: GNOME uses them to switch workspaces.
    for context in ["Terminal", "Explorer"] {
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-left", MovePanelLeft, Some(context)),
            KeyBinding::new("ctrl-shift-right", MovePanelRight, Some(context)),
            KeyBinding::new("ctrl-shift-down", MovePanelDown, Some(context)),
            KeyBinding::new("ctrl-shift-up", MovePanelCenter, Some(context)),
        ]);
    }
    cx.bind_keys([
        // gpui-kit sends Tab to the next focusable element everywhere; in the
        // terminal it belongs to the shell (completion).
        KeyBinding::new("tab", NoAction, Some("Terminal")),
        KeyBinding::new("shift-tab", NoAction, Some("Terminal")),
        // In the palette (ctrl-p, ctrl-shift-p), Tab walks the results.
        KeyBinding::new("tab", SelectDown, Some("Command")),
        KeyBinding::new("shift-tab", SelectUp, Some("Command")),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());

    // Every binding so far is the base that keymap.toml adds to.
    config::BaseKeymap::capture(cx);
    config::load(cx);
    config::apply_theme(None, cx);
}

/// The scripted benchmark, one step per frame (see `--bench`).
#[derive(Clone, Copy)]
enum Bench {
    Off,
    Warmup(u32),
    Scroll(u32),
    Type(u32),
    Done,
}

const SCROLL_FRAMES: u32 = 300;
const SCROLL_STEP: f32 = 24.;
const TYPED_KEYS: u32 = 60;

pub struct Workspace {
    dock: Entity<DockArea>,
    /// Every editor opened so far (some may have been closed in the dock).
    editors: Vec<Entity<EditorPanel>>,
    /// The editor that last had focus: where ctrl-1 goes back to.
    active_editor: Option<Entity<EditorPanel>>,
    terminal: Entity<TerminalPanel>,
    explorer: Entity<ExplorerPanel>,
    git_panel: Entity<crate::git_panel::GitPanel>,
    /// The explorer's git marks are being read.
    reading_git: bool,
    /// Where the movable panels currently live.
    terminal_at: DockPlacement,
    explorer_at: DockPlacement,
    project_dir: PathBuf,
    /// No project: started in the home folder (the app menu).
    homeless: bool,
    /// The canonical project folder whose session this window saves.
    session_key: Option<PathBuf>,
    /// When this window was last in front.
    pub last_active: Instant,
    /// The window's place, kept for saving when there is no window at hand
    /// (on quit).
    window_state: Option<session::WindowState>,
    /// The session text last written, to write only changes.
    last_session: String,
    project_name: SharedString,
    git_branch: Option<SharedString>,
    /// The open palette, and where the focus goes back when it closes.
    palette: Option<(Entity<Palette>, Option<FocusHandle>, Subscription)>,
    /// Opened with ctrl-\ or ctrl-shift-\: the chosen file goes into a new
    /// area on that side of the current one.
    palette_split: Option<Placement>,
    /// What the palette is asking, when it asks something.
    palette_question: Option<Question>,
    /// F2's symbol: its editor, its name and where it starts.
    rename_target: Option<(Entity<EditorPanel>, String, usize)>,
    /// The settings page, once opened (it may have been closed since).
    settings_page: Option<Entity<SettingsPanel>>,
    /// The Extensions tab, likewise.
    extensions_page: Option<Entity<crate::extensions_page::ExtensionsPanel>>,
    theme_creator: Option<Entity<crate::theme_creator::ThemeCreator>>,
    pdf_views: Vec<Entity<crate::pdf_view::PdfView>>,
    previews: Vec<Entity<crate::markdown_view::MarkdownView>>,
    /// The project search tab, likewise.
    search_page: Option<Entity<crate::search_panel::SearchPanel>>,
    /// Zen mode: the regions that were open before it, to open them again.
    zen: Option<Vec<DockPlacement>>,
    /// The tab mode, shared with the skin (which hides the code's tab bars in
    /// collapsed mode and draws its own in compact mode).
    tab_mode: Rc<Cell<config::TabMode>>,
    /// The collapsed mode's side strip: open while hovered, or for a moment
    /// after switching files from the keyboard.
    strip_hovered: bool,
    strip_flash_until: Option<Instant>,
    /// A short message in the status bar, until the given instant.
    notice: Option<(SharedString, Instant)>,
    bench: Bench,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(path: Option<PathBuf>, bench: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (file, dir) = project_of(path);
        // Canonical from the start: `feather python-module-09` typed in the
        // parent folder must not list "python-module-09" and the full path as
        // two folders (the session compares full paths).
        let dir = dir.canonicalize().unwrap_or(dir);
        let file = file.map(|f| f.canonicalize().unwrap_or(f));
        // A folder's session is saved (and restored by main); a single file
        // opened alone has none, so it never overwrites its folder's.
        // Started from the app menu (or with no path in the home folder):
        // no project, the welcome screen to pick one; listing the whole home
        // would be slow and useless.
        let homeless = file.is_none() && (dirs::home_dir().is_some_and(|h| h == dir) || dir.parent().is_none());
        let session_key =
            (file.is_none() && !homeless && !bench && !cfg!(test)).then(|| dir.canonicalize().ok()).flatten();

        let project_name: SharedString = if homeless {
            "Feather".into()
        } else {
            dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default().into()
        };
        // `feather sujet.pdf`: the viewer, not the PDF's bytes as text.
        let is_pdf = |f: &PathBuf| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        let pdf = file.clone().filter(is_pdf);
        // The file opened alone, PDF or not: the file list shows just it.
        let alone = file.clone();
        let file = file.filter(|f| !is_pdf(f));
        let editor = EditorPanel::new(file.clone(), window, cx);
        let terminal = TerminalPanel::new(dir.clone(), window, cx);
        let explorer = ExplorerPanel::new(dir.clone(), cx);
        let git_panel = crate::git_panel::GitPanel::new(dir.clone(), window, cx);

        let mut skin = None;
        let tab_mode = Rc::new(Cell::new(config::TabMode::default()));
        let dock = cx.new(|cx| {
            let s = DockSkin::new(cx);
            skin = Some(s.clone());
            DockArea::new("feather", Some(1), window, cx).with_renderer(FeatherSkin::new(s, tab_mode.clone()))
        });
        // Only once the dock exists: these settings notify it.
        if let Some(skin) = skin {
            // A close (x) button on every closable tab, like VSCode.
            skin.set_close_button_visible(true, cx);
            // No show/hide buttons before the first tab: their border stood
            // a few pixels from the panel's edge, two lines side by side.
            // ctrl-`, ctrl-shift-e and ctrl-k z do it.
            skin.set_toggle_button_visible(false, cx);
            // Thin tabs everywhere, even for a panel alone in its region,
            // instead of the large single-panel header.
            skin.set_panel_style(PanelStyle::TabBar, cx);
            // No leftover strip when the terminal is hidden: ctrl-` brings it back.
            skin.set_collapsed_tab_bar_visible(false, cx);
        }
        dock.update(cx, |area, cx| {
            // panel_handle carries each panel's title and close button to the
            // tab bar; a bare entity would show its internal name instead.
            let center = DockLayout::tabs().panel_view(panel_handle(editor.clone()), cx);
            // The Git tab beside the file list, which shows first.
            let left = DockLayout::tabs()
                .panel_view(panel_handle(explorer.clone()), cx)
                .panel_view(panel_handle(git_panel.clone()), cx)
                .active_index(0);
            let bottom = DockLayout::tabs().panel_view(panel_handle(terminal.clone()), cx);
            area.set_center(center, window, cx);
            area.set_dock(DockPlacement::Left, left, window, cx);
            area.set_dock(DockPlacement::Bottom, bottom, window, cx);
            area.set_dock_size(DockPlacement::Left, px(220.), window, cx);
            area.set_dock_size(DockPlacement::Bottom, px(240.), window, cx);
            if homeless {
                area.toggle_dock(DockPlacement::Left, window, cx);
            }
        });
        if file.is_none() {
            let recent = recent_projects(&dir);
            editor.update(cx, |e, cx| e.set_welcome(!homeless, recent, cx));
        }

        let open_files = cx.subscribe_in(&explorer, window, |this, _, event: &ExplorerEvent, window, cx| {
            match event {
                ExplorerEvent::OpenFile { path, preview } => this.open_file_as(path.clone(), *preview, window, cx),
                ExplorerEvent::RootsChanged => {
                    this.refresh_explorer_git(cx);
                    cx.notify();
                }
            }
        });

        let git_events = cx.subscribe_in(&git_panel, window, |this, _, event: &crate::git_panel::GitEvent, window, cx| {
            match event {
                crate::git_panel::GitEvent::Open(path) => this.open_file(path.clone(), window, cx),
                crate::git_panel::GitEvent::Notice(text) if !text.is_empty() => this.show_notice(text.clone(), cx),
                crate::git_panel::GitEvent::Notice(_) => {}
            }
        });

        let mut this = Self {
            dock,
            editors: Vec::new(),
            active_editor: None,
            terminal,
            explorer,
            git_panel,
            reading_git: false,
            terminal_at: DockPlacement::Bottom,
            explorer_at: DockPlacement::Left,
            git_branch: git_branch(&dir),
            palette: None,
            palette_split: None,
            palette_question: None,
            rename_target: None,
            settings_page: None,
            extensions_page: None,
            theme_creator: None,
            pdf_views: Vec::new(),
            previews: Vec::new(),
            search_page: None,
            zen: None,
            tab_mode,
            strip_hovered: false,
            strip_flash_until: None,
            notice: None,
            project_dir: dir,
            homeless,
            project_name,
            session_key,
            last_active: Instant::now(),
            window_state: None,
            last_session: String::new(),
            bench: if bench { Bench::Warmup(30) } else { Bench::Off },
            _subscriptions: vec![open_files, git_events],
        };
        this.track_editor(editor.clone(), window, cx);
        editor.focus_handle(cx).focus(window, cx);
        this.watch_git_branch(cx);
        this.refresh_explorer_git(cx);
        this.watch_config(window, cx);
        // Whatever changes the settings (the file, the zoom, the settings
        // page), it is applied here.
        let apply = cx.observe_global_in::<config::Settings>(window, |this, window, cx| {
            this.apply_settings(window, cx)
        });
        this._subscriptions.push(apply);
        // Everything that depends on the settings, now that there is a window
        // ("system" theme, tab mode...): later changes come through the observer.
        this.apply_settings(window, cx);
        this.keep_session(window, cx);
        // A file opened alone: the file list shows it, not its whole folder.
        if let Some(file) = &alone {
            let file = file.canonicalize().unwrap_or_else(|_| file.clone());
            this.explorer.update(cx, |x, cx| x.show_only(file, cx));
        }
        // When this window was last in front: feather --add goes there.
        let active = cx.observe_window_activation(window, |this, window, _| {
            if window.is_window_active() {
                this.last_active = Instant::now();
            }
        });
        this._subscriptions.push(active);
        // The last file closed: the welcome screen comes back.
        let layout = cx.subscribe_in(&this.dock.clone(), window, |_, _, event: &gpui_kit::component::dock::DockEvent, window, cx| {
            if matches!(event, gpui_kit::component::dock::DockEvent::LayoutChanged) {
                cx.defer_in(window, |this, window, cx| this.welcome_if_empty(window, cx));
            }
        });
        this._subscriptions.push(layout);
        if let Some(pdf) = pdf {
            this.open_pdf(pdf, window, cx);
        }
        this
    }

    /// No file left in the code areas: an untitled editor with the welcome
    /// screen, focused when nothing else is.
    fn welcome_if_empty(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Anything in the center (a file, a PDF, a preview) is not empty.
        if self.center_groups(cx).iter().any(|(_, panels)| !panels.is_empty()) {
            return;
        }
        let editor = EditorPanel::new(None, window, cx);
        let recent = recent_projects(&self.project_root());
        let project = !self.homeless;
        editor.update(cx, |e, cx| e.set_welcome(project, recent, cx));
        self.add_editor(&editor, None, window, cx);
        if window.focused(cx).is_none() {
            editor.focus_handle(cx).focus(window, cx);
        }
    }

    /// ctrl-o / ctrl-k ctrl-o: the system's file chooser (the palette asks
    /// for a path where there is none, as on a desktop without portal).
    fn open_dialog(&mut self, folders: bool, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: !folders,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = chosen.await;
            this.update_in(cx, |this: &mut Self, window, cx| match result {
                Ok(Ok(Some(paths))) => {
                    for path in paths {
                        this.open_path(path, window, cx);
                    }
                }
                Ok(Ok(None)) => {}
                _ => this.ask(Question::OpenPath, window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// A file opens here; a folder in its own window (this one closes if
    /// it had no project and no file).
    fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = match path.strip_prefix("~") {
            Ok(rest) => dirs::home_dir().map(|h| h.join(rest)).unwrap_or_else(|| path.clone()),
            Err(_) => path,
        };
        let path = path.canonicalize().unwrap_or(path);
        if path.is_file() {
            self.open_file(path, window, cx);
        } else if path.is_dir() {
            let Some(opener) = cx.try_global::<ProjectOpener>().map(|o| o.0.clone()) else { return };
            let lonely = self.homeless && self.editors.iter().all(|e| !self.is_in_dock(e, cx) || e.read(cx).is_blank(cx));
            opener(path, cx);
            if lonely {
                window.remove_window();
            }
        } else {
            let text = tf("Introuvable : {}", &[&path.display().to_string()]);
            self.show_notice(text, cx);
        }
    }

    /// ctrl-n: a new untitled file in the current area.
    fn new_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = EditorPanel::new(None, window, cx);
        let place = self.current_group(window, cx).map(Place::Group);
        self.add_editor(&editor, place, window, cx);
        self.reveal(editor, DockPlacement::Center, window, cx);
    }

    /// feather --add: one more folder in the file list (and ctrl-p).
    pub fn add_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let path = path.canonicalize().unwrap_or(path);
        if path == self.project_root() {
            return;
        }
        self.explorer.update(cx, |x, cx| x.add_root(path, cx));
        cx.notify();
    }

    /// A saved extra folder or file, back in the file list (not opened).
    fn add_path_quietly(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let path = path.canonicalize().unwrap_or(path);
        if path == self.project_root() {
            return;
        }
        self.explorer.update(cx, |x, cx| x.add_root(path, cx));
        cx.notify();
    }

    /// feather --add PATH: a folder joins the file list; a file is opened,
    /// and listed too when it is outside every folder of the list.
    pub fn add_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = path.canonicalize().unwrap_or(path);
        if path.is_dir() {
            self.add_folder(path, cx);
            return;
        }
        let listed = self.explorer.read(cx).roots().iter().any(|root| path.starts_with(root));
        if !listed {
            self.explorer.update(cx, |x, cx| x.add_root(path.clone(), cx));
        }
        self.open_file(path, window, cx);
    }

    /// This window saves no session (a second window on a folder).
    pub fn forget_session(&mut self) {
        self.session_key = None;
    }

    /// The project folder, canonical.
    pub fn project_root(&self) -> PathBuf {
        self.project_dir.canonicalize().unwrap_or_else(|_| self.project_dir.clone())
    }

    /// Saves the session every 2 seconds when it changed, when the window
    /// closes and when Feather quits.
    fn keep_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session_key.is_none() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let alive = this.update_in(cx, |this: &mut Self, window, cx| {
                    this.window_state = Some(window_state(window));
                    this.save_session(cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| {
                this.window_state = Some(window_state(window));
                this.save_session(cx);
            })
            .ok();
            true
        });
        let quit = cx.on_app_quit(|this, cx| {
            this.save_session(cx);
            async {}
        });
        self._subscriptions.push(quit);
    }

    fn save_session(&mut self, cx: &App) {
        let Some(session) = self.session(cx) else { return };
        if let Err(e) = session::save(&session, &mut self.last_session) {
            eprintln!("feather: could not save the session: {e}");
        }
    }

    /// What is open and where, for this window's folder.
    pub fn session(&self, cx: &App) -> Option<session::Session> {
        let project = self.session_key.clone()?;
        let mut folders: Vec<PathBuf> = Vec::new();
        for root in self.explorer.read(cx).roots() {
            let root = root.canonicalize().unwrap_or_else(|_| root.clone());
            if root != project && !folders.contains(&root) {
                folders.push(root);
            }
        }
        let dock = self.dock.read(cx);
        let file_of = |id: &PanelId| {
            let editor = self.editors.iter().find(|e| PanelId::from(e.entity_id()) == *id)?;
            let e = editor.read(cx);
            Some(session::OpenFile { path: e.path()?.to_path_buf(), line: e.cursor(cx).0 })
        };
        fn area(node: &PaneNode, file_of: &dyn Fn(&PanelId) -> Option<session::OpenFile>) -> Option<session::Area> {
            match node.kind() {
                PaneRef::Tabs { panels, active_ix } => {
                    let files: Vec<session::OpenFile> = panels.iter().filter_map(file_of).collect();
                    let shown = panels.get(active_ix).and_then(file_of).map(|f| f.path);
                    let active = shown.and_then(|s| files.iter().position(|f| f.path == s)).unwrap_or(0);
                    (!files.is_empty()).then_some(session::Area::Tabs { files, active })
                }
                PaneRef::Split { axis, children, sizes } => {
                    let kept: Vec<session::Area> = children.iter().filter_map(|c| area(c, file_of)).collect();
                    // Sizes only when they all line up with what is kept.
                    let sizes: Vec<f32> = if kept.len() == children.len() && sizes.iter().all(Option::is_some) {
                        sizes.iter().flatten().map(|s| f32::from(*s)).collect()
                    } else {
                        Vec::new()
                    };
                    let mut kept = kept;
                    match kept.len() {
                        0 => None,
                        1 => kept.pop(),
                        _ => Some(session::Area::Split { vertical: axis == Axis::Vertical, children: kept, sizes }),
                    }
                }
            }
        }
        let code = dock.layout(DockPlacement::Center).and_then(|tree| area(tree.root(), &file_of));
        let place = |at: DockPlacement| session::PanelPlace {
            at,
            open: at == DockPlacement::Center || dock.is_dock_open(at),
            size: (at != DockPlacement::Center).then(|| dock.dock_size(at).map(f32::from)).flatten(),
        };
        let active = self
            .active_editor
            .as_ref()
            .filter(|e| self.is_in_dock(e, cx))
            .and_then(|e| e.read(cx).path().map(Path::to_path_buf));
        Some(session::Session {
            project,
            window: self.window_state,
            code,
            active,
            terminal: Some(place(self.terminal_at)),
            explorer: Some(place(self.explorer_at)),
            folders,
        })
    }

    /// Puts back a saved session: the panels where they were, the code
    /// areas and their files (those still there), cursors, the focused file.
    pub fn restore(&mut self, saved: session::Session, window: &mut Window, cx: &mut Context<Self>) {
        // Full paths only: older sessions saved the folder as typed
        // ("python-module-09"), which then came back as a second copy.
        for folder in saved.folders.iter().filter(|f| f.is_absolute() && f.exists()) {
            self.add_path_quietly(folder.clone(), cx);
        }
        // The terminal and the file list, in their regions (not the center:
        // they go back to their default region from there).
        let mut open = Vec::new();
        for (is_terminal, place) in [(true, &saved.terminal), (false, &saved.explorer)] {
            let Some(place) = place else { continue };
            if place.at == DockPlacement::Center {
                continue;
            }
            let current = if is_terminal { self.terminal_at } else { self.explorer_at };
            let size = place.size.map(px);
            if place.at != current {
                self.dock.update(cx, |d, cx| {
                    if is_terminal {
                        rehome(d, self.terminal.clone(), place.at, size, window, cx)
                    } else {
                        rehome(d, self.explorer.clone(), place.at, size, window, cx)
                    }
                });
                if is_terminal {
                    self.terminal_at = place.at;
                } else {
                    self.explorer_at = place.at;
                }
            }
            if let Some(size) = size {
                self.dock.update(cx, |d, cx| d.set_dock_size(place.at, size, window, cx));
            }
            open.push((place.at, place.open));
        }
        for (at, wanted) in open {
            // Two panels in one region: open if either was.
            let wanted = wanted
                || [&saved.terminal, &saved.explorer].iter().any(|p| p.as_ref().is_some_and(|p| p.at == at && p.open));
            self.dock.update(cx, |d, cx| {
                if d.has_dock(at) && d.is_dock_open(at) != wanted {
                    d.toggle_dock(at, window, cx);
                }
            });
        }

        let Some(area) = saved.code.and_then(|a| a.prune(&|p: &Path| p.is_file())) else { return };
        let Some(first) = area.first_file().cloned() else { return };
        self.open_file(first.path.clone(), window, cx);
        let Some(seed) = self.editor_of_path(&first.path, cx).and_then(|e| self.group_of(&e, cx)) else { return };
        self.place_area(&area, seed, window, cx);

        // The split sizes, matched split by split in walking order.
        let mut splits = Vec::new();
        if let Some(tree) = self.dock.read(cx).layout(DockPlacement::Center) {
            tree.root().walk(&mut |node| {
                if let PaneRef::Split { children, .. } = node.kind() {
                    if children.len() >= 2 {
                        splits.push((node.id(), children.len()));
                    }
                }
            });
        }
        for ((node, count), sizes) in splits.into_iter().zip(area.split_sizes()) {
            if sizes.len() == count {
                self.dock.update(cx, |d, cx| d.set_split_sizes(node, sizes.into_iter().map(px).collect(), window, cx));
            }
        }

        for file in area.files() {
            if file.line > 1 {
                if let Some(editor) = self.editor_of_path(&file.path, cx) {
                    editor.update(cx, |e, cx| e.go_to_line(file.line, window, cx));
                }
            }
        }
        let focus = saved.active.and_then(|p| self.editor_of_path(&p, cx)).or_else(|| self.editor_of_path(&first.path, cx));
        if let Some(editor) = focus {
            self.reveal(editor, DockPlacement::Center, window, cx);
        }
    }

    /// Opens an area's files around its first one, already open in `seed`.
    fn place_area(&mut self, area: &session::Area, seed: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        match area {
            session::Area::Tabs { files, active } => {
                for file in files.iter().skip(1) {
                    let editor = EditorPanel::new(Some(file.path.clone()), window, cx);
                    self.add_editor(&editor, Some(Place::Group(seed)), window, cx);
                }
                if let Some(editor) = files.get(*active).and_then(|f| self.editor_of_path(&f.path, cx)) {
                    let id = PanelId::from(editor.entity_id());
                    self.dock.update(cx, |d, cx| d.select_panel(id, window, cx));
                }
            }
            session::Area::Split { vertical, children, .. } => {
                let side = if *vertical { Placement::Bottom } else { Placement::Right };
                // Each area's first file first, side by side, so that the
                // areas nest the way they did; then the rest of each.
                let mut seeds = vec![seed];
                for child in children.iter().skip(1) {
                    let (Some(first), Some(&previous)) = (child.first_file(), seeds.last()) else { return };
                    let editor = EditorPanel::new(Some(first.path.clone()), window, cx);
                    self.add_editor(&editor, Some(Place::Beside(previous, side)), window, cx);
                    let Some(node) = self.group_of(&editor, cx) else { return };
                    seeds.push(node);
                }
                for (child, seed) in children.iter().zip(seeds) {
                    self.place_area(child, seed, window, cx);
                }
            }
        }
    }

    fn editor_of_path(&self, path: &Path, cx: &App) -> Option<Entity<EditorPanel>> {
        let path = path.canonicalize().unwrap_or(path.to_path_buf());
        self.editors.iter().find(|e| e.read(cx).path() == Some(path.as_path()) && self.is_in_dock(e, cx)).cloned()
    }

    fn group_of(&self, editor: &Entity<EditorPanel>, cx: &App) -> Option<NodeId> {
        self.dock.read(cx).layout(DockPlacement::Center)?.find_panel_node(PanelId::from(editor.entity_id()))
    }

    /// Re-reads the git branch every few seconds (a checkout in the terminal
    /// changes it). Reading .git/HEAD is a tiny file read.
    fn watch_git_branch(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut index_seen = None;
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
                let alive = this.update(cx, |this: &mut Self, cx| {
                    // A commit, a push, a new file from the terminal: the
                    // explorer's marks.
                    this.refresh_explorer_git(cx);
                    let branch = git_branch(&this.project_dir);
                    if branch != this.git_branch {
                        this.git_branch = branch;
                        cx.notify();
                    }
                    // A commit, an add, a checkout: the gutter's marks again.
                    let index = git_index_time(&this.project_dir);
                    if index != index_seen {
                        if index_seen.is_some() {
                            for editor in this.editors.clone() {
                                this.refresh_git_marks(&editor, cx);
                            }
                        }
                        index_seen = index;
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Rereads settings.toml and keymap.toml when they change (checked twice
    /// a second), and applies them.
    fn watch_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let dir = config::config_dir();
        let (settings_path, keymap_path, themes_dir) =
            (dir.join("settings.toml"), dir.join("keymap.toml"), dir.join("themes"));
        let preset_path = config::active_preset(cx).map(|name| config::preset_path(&dir, name));
        cx.spawn_in(window, async move |this, cx| {
            let mut settings_watch = config::FileWatch::default();
            let mut preset_watch = config::FileWatch::default();
            if let Some(path) = &preset_path {
                preset_watch.changed(path);
            }
            let mut keymap_watch = config::FileWatch::default();
            let mut themes_watch = config::FolderWatch::default();
            let mut extensions_watch = config::TreeWatch::default();
            let extensions_dir = dir.join("extensions");
            extensions_watch.changed(&extensions_dir);
            // Already loaded at startup.
            settings_watch.changed(&settings_path);
            keymap_watch.changed(&keymap_path);
            themes_watch.changed(&themes_dir);
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                let preset_changed = preset_path.as_ref().is_some_and(|p| preset_watch.changed(p));
                let settings_changed = settings_watch.changed(&settings_path) | preset_changed;
                let keymap_changed = keymap_watch.changed(&keymap_path);
                let themes_changed = themes_watch.changed(&themes_dir);
                let extensions_changed = extensions_watch.changed(&extensions_dir);
                if !settings_changed && !keymap_changed && !themes_changed && !extensions_changed {
                    continue;
                }
                let alive = this.update_in(cx, |this: &mut Self, window, cx| {
                    if extensions_changed {
                        config::reload_extensions(cx);
                        this.apply_settings(window, cx);
                    }
                    if themes_changed {
                        config::reload_themes(cx);
                        this.apply_settings(window, cx);
                    }
                    if settings_changed {
                        // Applied through the observer when they changed.
                        config::reload_settings(&dir, cx);
                    }
                    if keymap_changed {
                        config::reload_keymap(&dir, cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Applies new settings everywhere: theme and fonts, the terminal's font,
    /// the indentation of the open files.
    fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Extensions turned on or off, or their options changed: loaded
        // again (themes included).
        let wanted = &cx.global::<config::Settings>().extensions;
        if cx.try_global::<crate::extensions::Extensions>().is_some_and(|e| e.settings() != wanted) {
            config::reload_extensions(cx);
        }
        config::apply_theme(Some(window), cx);
        let mode = cx.global::<config::Settings>().tabs.mode;
        self.tab_mode.set(mode);
        if mode != config::TabMode::Preview {
            // Leaving preview mode: every preview tab stays, for good.
            for editor in &self.editors {
                editor.update(cx, |e, cx| e.set_preview(false, cx));
            }
        }
        self.terminal.update(cx, |t, cx| t.apply_settings(window, cx));
        for editor in &self.editors {
            editor.update(cx, |e, cx| e.apply_settings(cx));
        }
        window.refresh();
    }

    /// ctrl-,: the settings page, in a tab of the center.
    fn open_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_bubbles(cx);
        let open = self
            .settings_page
            .clone()
            .filter(|p| self.dock.read(cx).panel(PanelId::from(p.entity_id())).is_some());
        let page = match open {
            Some(page) => page,
            None => {
                let page = SettingsPanel::new(cx);
                self.dock.update(cx, |d, cx| {
                    d.add_panel_view(panel_handle(page.clone()), DockPlacement::Center, None, window, cx)
                });
                self.settings_page = Some(page.clone());
                page
            }
        };
        self.reveal(page, DockPlacement::Center, window, cx);
    }

    /// ctrl-k z: the code alone (no file list, terminal nor status bar), or
    /// everything back as it was.
    fn toggle_zen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sides = [DockPlacement::Left, DockPlacement::Right, DockPlacement::Bottom];
        match self.zen.take() {
            Some(open) => {
                self.dock.update(cx, |d, cx| {
                    for side in open {
                        if d.has_dock(side) && !d.is_dock_open(side) {
                            d.toggle_dock(side, window, cx);
                        }
                    }
                });
            }
            None => {
                let open: Vec<DockPlacement> = {
                    let d = self.dock.read(cx);
                    sides.into_iter().filter(|s| d.has_dock(*s) && d.is_dock_open(*s)).collect()
                };
                self.dock.update(cx, |d, cx| {
                    for side in &open {
                        d.toggle_dock(*side, window, cx);
                    }
                });
                self.zen = Some(open);
            }
        }
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// ctrl-shift-f: the project search, opened or shown, the field focused
    /// (with the selected word in it, if any).
    fn open_search_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_bubbles(cx);
        let word = self.current_editor(window, cx).and_then(|e| e.read(cx).selected_word(cx));
        let roots = self.explorer.read(cx).roots().to_vec();
        let open = self.search_page.clone().filter(|p| self.dock.read(cx).panel(PanelId::from(p.entity_id())).is_some());
        let page = match open {
            Some(page) => page,
            None => {
                let page = crate::search_panel::SearchPanel::new(roots.clone(), window, cx);
                let events = cx.subscribe_in(&page, window, |this, _, event: &crate::search_panel::SearchEvent, window, cx| {
                    let crate::search_panel::SearchEvent::Open { path, line, columns } = event;
                    this.open_file(path.clone(), window, cx);
                    if let Some(editor) = this.editor_of_path(path, cx) {
                        editor.update(cx, |e, cx| e.select_at(*line, columns.clone(), window, cx));
                    }
                });
                self._subscriptions.push(events);
                self.dock.update(cx, |d, cx| {
                    d.add_panel_view(panel_handle(page.clone()), DockPlacement::Center, None, window, cx)
                });
                self.search_page = Some(page.clone());
                page
            }
        };
        self.reveal(page.clone(), DockPlacement::Center, window, cx);
        page.update(cx, |p, cx| {
            p.set_roots(roots);
            if let Some(word) = word {
                p.set_query(&word, window, cx);
            }
            p.focus_field(window, cx);
        });
    }

    /// ctrl-shift-x: the Extensions tab, opened or shown.
    fn open_extensions_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_bubbles(cx);
        let open = self
            .extensions_page
            .clone()
            .filter(|p| self.dock.read(cx).panel(PanelId::from(p.entity_id())).is_some());
        let page = match open {
            Some(page) => page,
            None => {
                let page = crate::extensions_page::ExtensionsPanel::new(cx);
                self.dock.update(cx, |d, cx| {
                    d.add_panel_view(panel_handle(page.clone()), DockPlacement::Center, None, window, cx)
                });
                self.extensions_page = Some(page.clone());
                page
            }
        };
        self.reveal(page, DockPlacement::Center, window, cx);
    }

    /// A PDF in the viewer, in the current code area (shown if already open).
    fn open_pdf(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.pdf_views.retain(|v| self.dock.read(cx).panel(PanelId::from(v.entity_id())).is_some());
        if let Some(view) = self.pdf_views.iter().find(|v| v.read(cx).path() == path).cloned() {
            self.reveal(view, DockPlacement::Center, window, cx);
            return;
        }
        let view = crate::pdf_view::PdfView::new(path, cx);
        let target = self.current_group(window, cx);
        let id = PanelId::from(view.entity_id());
        self.dock.update(cx, |d, cx| {
            d.add_panel_view(panel_handle(view.clone()), DockPlacement::Center, None, window, cx);
            if let Some(node) = target {
                d.move_panel(id, InsertTarget::Tabs { node, ix: None, activate: true }, window, cx);
            }
        });
        self.pdf_views.push(view.clone());
        // Like a file: it takes the untitled tab's place.
        let blank: Vec<_> = self.editors.iter().filter(|e| e.read(cx).is_blank(cx) && self.is_in_dock(e, cx)).cloned().collect();
        self.dock.update(cx, |d, cx| {
            for old in blank {
                d.remove_panel(old, window, cx);
            }
        });
        self.reveal(view, DockPlacement::Center, window, cx);
    }

    /// ctrl-shift-v: the focused Markdown file's preview, beside it.
    fn markdown_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.current_editor(window, cx) else { return };
        if editor.read(cx).language() != "markdown" {
            self.show_notice(t("L'aperçu est pour les fichiers Markdown (.md)"), cx);
            return;
        }
        self.previews.retain(|v| self.dock.read(cx).panel(PanelId::from(v.entity_id())).is_some());
        if let Some(view) = self.previews.iter().find(|v| *v.read(cx).editor() == editor).cloned() {
            self.reveal(view, DockPlacement::Center, window, cx);
            return;
        }
        let view = crate::markdown_view::MarkdownView::new(editor.clone(), cx);
        let id = PanelId::from(view.entity_id());
        let node = self.group_of(&editor, cx);
        self.dock.update(cx, |d, cx| {
            d.add_panel_view(panel_handle(view.clone()), DockPlacement::Center, None, window, cx);
            if let Some(node) = node {
                d.move_panel(id, InsertTarget::Split { node, placement: Placement::Right, size: None }, window, cx);
            }
        });
        self.previews.push(view);
        // The focus stays in the editor: the preview follows the typing.
        editor.focus_handle(cx).focus(window, cx);
    }

    /// The theme creator, in a tab (one at a time).
    fn open_theme_creator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_bubbles(cx);
        let open = self
            .theme_creator
            .clone()
            .filter(|p| self.dock.read(cx).panel(PanelId::from(p.entity_id())).is_some());
        let page = match open {
            Some(page) => page,
            None => {
                let page = crate::theme_creator::ThemeCreator::new(window, cx);
                self.dock.update(cx, |d, cx| {
                    d.add_panel_view(panel_handle(page.clone()), DockPlacement::Center, None, window, cx)
                });
                self.theme_creator = Some(page.clone());
                page
            }
        };
        self.reveal(page, DockPlacement::Center, window, cx);
    }

    /// ctrl-= / ctrl-- / ctrl-0: one zoom step more, less, or none.
    fn zoom(&mut self, step: Option<i32>, cx: &mut Context<Self>) {
        let current = cx.global::<config::Settings>().ui.zoom;
        let zoom = step.map_or(0, |s| (current + s).clamp(-6, 20));
        if let Err(e) = config::set_setting(&["ui", "zoom"], toml_edit::value(zoom as i64), cx) {
            cx.global_mut::<config::ConfigErrors>().settings = Some(format!("settings.toml : {e}"));
        }
        cx.notify();
    }

    fn render_status_bar(&self, cx: &App) -> Div {
        let theme = cx.theme();
        let (muted, border, danger) = (theme.muted_foreground, theme.border, theme.danger);
        let config_error: Option<SharedString> =
            cx.try_global::<config::ConfigErrors>().and_then(|e| e.first()).map(|e| e.to_string().into());
        let notice = self.notice.as_ref().filter(|(_, until)| Instant::now() < *until).map(|(text, _)| text.clone());
        let preset: Option<SharedString> = config::active_preset(cx).map(|name| format!("preset {name}").into());
        let install = lsp::install_status(cx);
        let primary = theme.primary;
        // The welcome page is not a file: nothing about it in the bar.
        let editor = self.active_editor.as_ref().filter(|e| self.is_in_dock(e, cx) && !e.read(cx).is_welcome(cx));
        let (indent, language, position) = match editor {
            Some(e) => {
                let e = e.read(cx);
                let (line, col) = e.cursor(cx);
                (Some(e.indent_label(cx)), Some(e.language_label()), Some(format!("Ln {line}, Col {col}")))
            }
            None => (None, None, None),
        };
        div()
            .h(px(22.))
            .px_3()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .text_xs()
            .text_color(muted)
            .border_t_1()
            .border_color(border)
            .child(div().flex().items_center().gap_1().children(preset.map(|p| {
                // The preset Feather runs with: settings changed now go into it.
                div().mr_2().text_color(primary).child(p)
            })).children(self.git_branch.clone().map(|b| {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(Icon::empty().path("icons/git-branch.svg").size(px(12.)).text_color(muted))
                    .child(b)
            })).children(config_error.map(|e| {
                // A mistake in settings.toml or keymap.toml, until it is fixed.
                div().ml_3().text_color(danger).overflow_hidden().whitespace_nowrap().child(e)
            })).children(notice.map(|n| div().ml_3().overflow_hidden().whitespace_nowrap().child(n)))
            .children(install.map(|(text, error)| {
                // A language server being installed, or how it went.
                div().ml_3().overflow_hidden().whitespace_nowrap().when(error, |d| d.text_color(danger)).child(text)
            })))
            .child(div().flex().items_center().gap_4().children(indent).children(language).children(position))
    }

    /// Remembers an editor, and which one had focus last.
    fn track_editor(&mut self, editor: Entity<EditorPanel>, window: &mut Window, cx: &mut Context<Self>) {
        let handle = editor.focus_handle(cx);
        let tracked = editor.clone();
        // The status bar follows the cursor of the active editor.
        let state = editor.read(cx).state.clone();
        self._subscriptions.push(cx.observe(&state, |_, _, cx| cx.notify()));
        let focus = cx.on_focus_in(&handle, window, move |this: &mut Self, _, cx| {
            this.active_editor = Some(tracked.clone());
            let path = tracked.read(cx).path().map(Path::to_path_buf);
            if path.is_some() {
                this.explorer.update(cx, |x, cx| x.set_active_file(path, cx));
            }
        });
        self._subscriptions.push(focus);
        // The focus leaves the editor (the palette opens, ctrl-` ...): its
        // hover, error and completion bubbles go with it, rather than stay
        // drawn over whatever comes.
        let bubbles = editor.read(cx).state.clone();
        let blur = cx.on_focus_out(&handle, window, move |_: &mut Self, _, _, cx| {
            bubbles.update(cx, |s, cx| {
                s.dismiss_lsp_overlays(cx);
                s.clear_diagnostic_popover(cx);
            });
        });
        self._subscriptions.push(blur);
        self.attach_language_server(&editor, cx);
        // Extensions: "save" after each write, "type" on each key typed,
        // "open" now.
        let saved = cx.subscribe_in(&editor, window, |this, editor, event: &editor_panel::EditorEvent, window, cx| {
            match event {
                editor_panel::EditorEvent::Saved => {
                    this.fire_extension_event("save", editor.clone(), window, cx);
                    this.refresh_git_marks(editor, cx);
                    this.refresh_explorer_git(cx);
                }
                editor_panel::EditorEvent::Typed(typed) => this.fire_typing(typed.clone(), editor.clone(), window, cx),
            }
        });
        self._subscriptions.push(saved);
        if editor.read(cx).path().is_some() {
            self.fire_extension_event("open", editor.clone(), window, cx);
            self.refresh_git_marks(&editor, cx);
        }
        self.active_editor = Some(editor.clone());
        let path = editor.read(cx).path().map(Path::to_path_buf);
        if path.is_some() {
            self.explorer.update(cx, |x, cx| x.set_active_file(path, cx));
        }
        self.editors.push(editor);
    }

    /// The file's language server: completion, errors, hover, definition.
    fn attach_language_server(&mut self, editor: &Entity<EditorPanel>, cx: &mut Context<Self>) {
        let e = editor.read(cx);
        let (state, path, language) = (e.state.clone(), e.path().map(Path::to_path_buf), e.language());
        let workspace = cx.entity().downgrade();
        let from = path.clone();
        // Go to definition in another file: opened here, at the line. In the
        // same file, the editor jumps by itself.
        let show_document: ShowDocumentHandler = Rc::new(move |params, window, cx| {
            let Some(target) = lsp::uri_to_path(&params.uri) else { return false };
            if from.as_deref() == Some(target.as_path()) {
                return false;
            }
            let line = params.selection.map(|range| range.start.line as usize + 1);
            let workspace = workspace.clone();
            window.defer(cx, move |window, cx| {
                workspace
                    .update(cx, |w, cx| {
                        w.open_file(target.clone(), window, cx);
                        if let (Some(line), Some(editor)) = (line, w.editor_of_path(&target, cx)) {
                            editor.update(cx, |e, cx| e.go_to_line(line, window, cx));
                        }
                    })
                    .ok();
            });
            true
        });
        let attached = lsp::attach(&state, path.as_deref(), language, &self.project_dir, show_document, cx);
        if let lsp::Attached::Missing(server) = attached {
            let how = match cx.global::<config::Settings>().lsp.auto_install {
                config::AutoInstall::Never => "",
                _ => t(" (palette : « Installer un serveur de langage »)"),
            };
            self.show_notice(tf("{} n'est pas installé : pas d'autocomplétion ni d'erreurs{}", &[&server.to_string(), how]), cx);
        }
    }

    fn is_in_dock(&self, editor: &Entity<EditorPanel>, cx: &App) -> bool {
        self.dock.read(cx).panel(PanelId::from(editor.entity_id())).is_some()
    }

    /// The code areas (the center's tab groups) in layout order: left to
    /// right, top to bottom. Each with its panels, in tab order.
    fn center_groups(&self, cx: &App) -> Vec<(NodeId, Vec<PanelId>)> {
        let mut groups = Vec::new();
        if let Some(tree) = self.dock.read(cx).layout(DockPlacement::Center) {
            tree.root().walk(&mut |node| {
                if let PaneRef::Tabs { panels, .. } = node.kind() {
                    groups.push((node.id(), panels.to_vec()));
                }
            });
        }
        groups
    }

    /// The code area being worked in: the focused editor's, else the last
    /// active editor's.
    fn current_group(&self, window: &Window, cx: &App) -> Option<NodeId> {
        let editor = self
            .editors
            .iter()
            .find(|e| e.focus_handle(cx).contains_focused(window, cx) && self.is_in_dock(e, cx))
            .or(self.active_editor.as_ref().filter(|e| self.is_in_dock(e, cx)))?;
        let id = PanelId::from(editor.entity_id());
        self.dock.read(cx).layout(DockPlacement::Center)?.find_panel_node(id)
    }

    /// ctrl-1 to ctrl-4: the focus goes to the shown file of area `n` (from
    /// 0). The area just after the last one does not exist yet: the file
    /// finder opens, and the chosen file makes it.
    fn focus_group(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let groups = self.center_groups(cx);
        if n == groups.len() && n > 0 {
            self.open_split_palette(Placement::Right, window, cx);
            return;
        }
        let Some((node, panels)) = groups.get(n) else {
            if n == 0 {
                self.focus_editor(window, cx);
            }
            return;
        };
        let shown = self
            .dock
            .read(cx)
            .layout(DockPlacement::Center)
            .and_then(|t| t.find_node(*node))
            .and_then(|node| match node.kind() {
                PaneRef::Tabs { panels, active_ix } => panels.get(active_ix).copied(),
                PaneRef::Split { .. } => None,
            })
            .or(panels.first().copied());
        // Back to the code: the area's shown file, or when another tab is
        // shown there (the settings, a terminal), the area's last file used.
        let editor_of = |id: PanelId| self.editors.iter().find(|e| PanelId::from(e.entity_id()) == id).cloned();
        let editor = shown.and_then(editor_of).or_else(|| {
            self.active_editor
                .clone()
                .filter(|e| panels.contains(&PanelId::from(e.entity_id())))
                .or_else(|| panels.iter().find_map(|id| editor_of(*id)))
        });
        match editor {
            Some(editor) => self.reveal(editor, DockPlacement::Center, window, cx),
            None => {
                if let Some(view) = shown.and_then(|id| self.dock.read(cx).panel(id).cloned()) {
                    view.focus_handle(cx).focus(window, cx);
                }
            }
        }
    }

    /// Asks something in the palette; the answer comes back as
    /// [`PaletteEvent::Answer`].
    fn ask(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_bubbles(cx);
        let presets = config::loaded_dir(cx).map(|dir| config::list_presets(&dir)).unwrap_or_default();
        let (prompt, options, free) = match question {
            Question::NewPreset => (
                t("Nom du nouveau preset (il deviendra l'option --nom)"),
                presets,
                Some(t("Créer le preset « {} »")),
            ),
            Question::OpenPreset => (t("Ouvrir un preset"), presets, None),
            Question::RemoveRoot => (
                t("Retirer de la liste des fichiers (rien n'est supprimé du disque)"),
                self.explorer.read(cx).removable_roots().iter().map(|p| p.display().to_string()).collect(),
                None,
            ),
            Question::Rename => (
                t("Nouveau nom"),
                Vec::new(),
                Some(t("Renommer en « {} »")),
            ),
            Question::NewSnippet => (
                t("Préfixe du nouveau snippet (la sélection devient son contenu)"),
                Vec::new(),
                Some(t("Créer le snippet « {} »")),
            ),
            Question::InstallServer => (
                t("Installer (ou mettre à jour) un serveur de langage"),
                lsp::servers::SERVERS.iter().map(|s| s.name.to_string()).collect(),
                None,
            ),
            Question::Snippet => (
                t("Insérer un snippet (ou tape son préfixe puis Tab)"),
                self.current_editor(window, cx)
                    .map(|e| {
                        let language = e.read(cx).language();
                        crate::snippets::for_language(config::loaded_dir(cx).as_deref(), language)
                            .0
                            .into_iter()
                            .map(|s| format!("{} — {}", s.prefix, s.description))
                            .collect()
                    })
                    .unwrap_or_default(),
                None,
            ),
            Question::OpenPath => (
                t("Chemin d'un fichier ou d'un dossier (pas de sélecteur de fichiers du système ici)"),
                recent_projects(&self.project_root()).iter().map(|p| p.display().to_string()).collect(),
                Some(t("Ouvrir « {} »")),
            ),
        };
        let return_focus = window.focused(cx);
        let palette = Palette::ask(prompt, options, free, window, cx);
        let events = cx.subscribe_in(&palette, window, |this, _, event: &PaletteEvent, window, cx| {
            this.on_palette_event(event, window, cx)
        });
        palette.update(cx, |p, cx| p.focus(window, cx));
        self.palette = Some((palette, return_focus, events));
        self.palette_split = None;
        self.palette_question = Some(question);
        cx.notify();
    }

    /// ctrl-\ / ctrl-shift-\: the file finder, for a new area beside or
    /// below the current one.
    fn open_split_palette(&mut self, side: Placement, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette("", window, cx);
        self.palette_split = Some(side);
        if let Some((palette, _, _)) = &self.palette {
            let prompt = match side {
                Placement::Bottom => t("Ouvrir en dessous : chercher un fichier"),
                _ => t("Ouvrir à côté : chercher un fichier"),
            };
            palette.update(cx, |p, cx| p.set_prompt(prompt, cx));
        }
    }

    /// Opens a file in a tab of the center for good, or shows it.
    pub fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file_as(path, false, window, cx)
    }

    /// Opens a file, or shows it if it is already open. A blank untitled
    /// editor is replaced rather than kept beside it. In preview mode, a
    /// `preview` open replaces the previous preview tab; opening a previewed
    /// file for good pins it.
    pub fn open_file_as(&mut self, path: PathBuf, preview: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file_in(path, preview, None, window, cx)
    }

    /// Opens a file in the current code area, or with `split`, in a new area
    /// on that side of it. A file already open is shown where it is, or
    /// moved into the new area.
    fn open_file_in(
        &mut self,
        path: PathBuf,
        preview: bool,
        split: Option<Placement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = path.canonicalize().unwrap_or(path);
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
            self.open_pdf(path, window, cx);
            return;
        }
        // A file opened into a new area is opened for good.
        let preview =
            preview && split.is_none() && cx.global::<config::Settings>().tabs.mode == config::TabMode::Preview;
        let target = self.current_group(window, cx);
        let existing = self.editors.iter().find(|e| {
            e.read(cx).path() == Some(path.as_path()) && self.is_in_dock(e, cx)
        });
        if let Some(editor) = existing.cloned() {
            if !preview {
                editor.update(cx, |e, cx| e.set_preview(false, cx));
            }
            let id = PanelId::from(editor.entity_id());
            if let (Some(placement), Some(node)) = (split, target) {
                // Not beside itself: a file alone in its area stays there.
                let alone = self.center_groups(cx).iter().any(|(n, panels)| *n == node && panels == &[id]);
                if !alone {
                    self.dock.update(cx, |d, cx| {
                        d.move_panel(id, InsertTarget::Split { node, placement, size: None }, window, cx)
                    });
                }
            }
            self.reveal(editor, DockPlacement::Center, window, cx);
            return;
        }

        let mut replaced: Vec<_> = self
            .editors
            .iter()
            .filter(|e| e.read(cx).is_blank(cx) && self.is_in_dock(e, cx))
            .cloned()
            .collect();
        if preview {
            // Only one preview tab: the new one takes the old one's place.
            replaced.extend(
                self.editors.iter().filter(|e| e.read(cx).is_preview() && self.is_in_dock(e, cx)).cloned(),
            );
        }
        let blank = replaced;
        let editor = EditorPanel::new(Some(path), window, cx);
        editor.update(cx, |e, cx| e.set_preview(preview, cx));
        let place = target.map(|node| match split {
            Some(side) => Place::Beside(node, side),
            None => Place::Group(node),
        });
        self.add_editor(&editor, place, window, cx);
        self.dock.update(cx, |d, cx| {
            for old in blank {
                d.remove_panel(old, window, cx);
            }
        });
        self.reveal(editor, DockPlacement::Center, window, cx);
    }

    /// Adds a new editor to the center: into an area, beside one, or (with
    /// no place) into the first area.
    fn add_editor(
        &mut self,
        editor: &Entity<EditorPanel>,
        place: Option<Place>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(editor.entity_id());
        self.dock.update(cx, |d, cx| {
            // Added to the first area, then moved where it belongs.
            d.add_panel_view(panel_handle(editor.clone()), DockPlacement::Center, None, window, cx);
            let landed = d.layout(DockPlacement::Center).and_then(|t| t.find_panel_node(id));
            match place {
                Some(Place::Beside(node, placement)) => {
                    d.move_panel(id, InsertTarget::Split { node, placement, size: None }, window, cx)
                }
                Some(Place::Group(node)) if landed != Some(node) => {
                    d.move_panel(id, InsertTarget::Tabs { node, ix: None, activate: true }, window, cx)
                }
                _ => {}
            }
        });
        self.track_editor(editor.clone(), window, cx);
    }

    /// Moves the focused panel (terminal or file list) to another region.
    /// The editor stays in the center.
    fn move_focused_panel(&mut self, to: DockPlacement, window: &mut Window, cx: &mut Context<Self>) {
        let size = match to {
            DockPlacement::Center => None,
            DockPlacement::Bottom => Some(px(240.)),
            _ => Some(px(320.)),
        };
        if self.terminal.focus_handle(cx).contains_focused(window, cx) {
            let panel = self.terminal.clone();
            self.dock.update(cx, |d, cx| rehome(d, panel, to, size, window, cx));
            self.terminal_at = to;
            self.terminal.focus_handle(cx).focus(window, cx);
        } else if self.explorer.focus_handle(cx).contains_focused(window, cx) {
            let panel = self.explorer.clone();
            self.dock.update(cx, |d, cx| rehome(d, panel, to, size, window, cx));
            self.explorer_at = to;
            self.explorer.focus_handle(cx).focus(window, cx);
        }
    }

    /// Shows a panel (opening its region, selecting its tab) and focuses it.
    fn reveal<P: BasePanel>(&mut self, panel: Entity<P>, at: DockPlacement, window: &mut Window, cx: &mut Context<Self>) {
        self.dock.update(cx, |d, cx| {
            if at != DockPlacement::Center && !d.is_dock_open(at) {
                d.toggle_dock(at, window, cx);
            }
            d.select_panel(PanelId::from(panel.entity_id()), window, cx);
        });
        panel.focus_handle(cx).focus(window, cx);
    }

    /// The open files, in the order they were opened.
    fn open_editors(&self, cx: &App) -> Vec<Entity<EditorPanel>> {
        self.editors.iter().filter(|e| self.is_in_dock(e, cx)).cloned().collect()
    }

    /// ctrl-tab / ctrl-shift-tab: the next or previous open file. In
    /// collapsed mode the side strip shows for a moment.
    fn cycle_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        // Within the current code area, like VSCode.
        let mut editors = self.open_editors(cx);
        if let Some(node) = self.current_group(window, cx) {
            if let Some((_, panels)) = self.center_groups(cx).into_iter().find(|(n, _)| *n == node) {
                editors.retain(|e| panels.contains(&PanelId::from(e.entity_id())));
                editors.sort_by_key(|e| panels.iter().position(|p| *p == PanelId::from(e.entity_id())));
            }
        }
        if editors.is_empty() {
            return;
        }
        let current = editors
            .iter()
            .position(|e| e.focus_handle(cx).contains_focused(window, cx))
            .or_else(|| self.active_editor.as_ref().and_then(|a| editors.iter().position(|e| e == a)))
            .unwrap_or(0);
        let next = (current as isize + step).rem_euclid(editors.len() as isize) as usize;
        self.reveal(editors[next].clone(), DockPlacement::Center, window, cx);
        if self.tab_mode.get() == config::TabMode::Collapsed {
            self.flash_strip(cx);
        }
    }

    fn flash_strip(&mut self, cx: &mut Context<Self>) {
        let delay = Duration::from_millis(1200);
        self.strip_flash_until = Some(Instant::now() + delay);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay + Duration::from_millis(50)).await;
            this.update(cx, |_: &mut Self, cx| cx.notify()).ok();
        })
        .detach();
    }

    /// Collapsed tab mode: a thin strip on the right of the code, opened on
    /// hover, listing the open files.
    fn render_tab_strip(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if self.tab_mode.get() != config::TabMode::Collapsed {
            return None;
        }
        let editors = self.open_editors(cx);
        if editors.is_empty() {
            return None;
        }
        let open = self.strip_hovered || self.strip_flash_until.is_some_and(|t| Instant::now() < t);
        let theme = cx.theme();
        let (muted, border, primary, hover, active_bg, popover) =
            (theme.muted_foreground, theme.border, theme.primary, theme.list_hover, theme.list_active, theme.popover);
        let dock = self.dock.read(cx);
        let open_size = |placement| {
            if dock.has_dock(placement) && dock.is_dock_open(placement) {
                dock.dock_size(placement).unwrap_or(px(0.))
            } else {
                px(0.)
            }
        };
        let (right, bottom) = (open_size(DockPlacement::Right), open_size(DockPlacement::Bottom));
        let strip = div()
            .id("tab-strip")
            .absolute()
            .top_0()
            .right(right)
            .bottom(bottom)
            .flex()
            .flex_col()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.strip_hovered = *hovered;
                cx.notify();
            }));
        if !open {
            // Closed: a mark per open file, the active one highlighted.
            return Some(strip.w(px(6.)).pt_2().gap_1().items_center().children(editors.iter().map(|e| {
                let active = self.active_editor.as_ref() == Some(e);
                div().w(px(3.)).h(px(14.)).rounded_sm().bg(if active { primary } else { border })
            })));
        }
        Some(strip.w(px(240.)).py_1().bg(popover).border_l_1().border_color(border).children(
            editors.into_iter().enumerate().map(|(ix, editor)| {
                let e = editor.read(cx);
                let name = e
                    .path()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| t("sans titre").into());
                let (glyph, color) = file_icon(&name, false, false);
                let color = color.map(|c| Hsla::from(rgb(c))).unwrap_or(muted);
                let active = self.active_editor.as_ref() == Some(&editor);
                let dirty = e.is_dirty();
                let (show, close) = (editor.clone(), editor);
                div()
                    .id(("strip-row", ix))
                    .h(px(26.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .when(active, move |d| d.bg(active_bg))
                    .child(div().w(px(16.)).font_family(ICON_FONT).text_color(color).child(glyph.to_string()))
                    .child(div().flex_1().overflow_hidden().whitespace_nowrap().text_sm().child(name))
                    .children(dirty.then(|| div().text_color(muted).child("●")))
                    .child(
                        div()
                            .id(("strip-close", ix))
                            .px_1()
                            .text_color(muted)
                            .hover(|s| s.text_color(gpui_kit::red()))
                            .child("×")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                let panel = close.clone();
                                this.dock.update(cx, |d, cx| d.remove_panel(panel, window, cx));
                                this.focus_editor(window, cx);
                            })),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.reveal(show.clone(), DockPlacement::Center, window, cx)
                    }))
            }),
        ))
    }

    /// ctrl-w: closes the focused editor's tab (saving it first) and moves
    /// to another open file.
    fn close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self
            .editors
            .iter()
            .find(|e| e.focus_handle(cx).contains_focused(window, cx) && self.is_in_dock(e, cx))
            .cloned();
        let Some(editor) = focused else { return };
        self.dock.update(cx, |d, cx| d.remove_panel(editor, window, cx));
        // The dock gives the focus to the next file of the same area; when
        // there is none left anywhere, to the last file used.
        if !self.editors.iter().any(|e| e.focus_handle(cx).contains_focused(window, cx)) {
            self.focus_editor(window, cx);
        }
    }

    /// ctrl-1, like VSCode: back to the editor that last had focus.
    fn focus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self
            .active_editor
            .clone()
            .filter(|e| self.is_in_dock(e, cx))
            .or_else(|| self.editors.iter().rev().find(|e| self.is_in_dock(e, cx)).cloned());
        if let Some(editor) = editor {
            self.reveal(editor, DockPlacement::Center, window, cx);
        }
    }

    /// ctrl-`, like VSCode: focus the terminal (showing it if needed); when it
    /// already has focus, hide it and go back to the code.
    fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.terminal_at;
        if self.terminal.focus_handle(cx).contains_focused(window, cx) {
            if at != DockPlacement::Center {
                self.dock.update(cx, |d, cx| {
                    if d.is_dock_open(at) {
                        d.toggle_dock(at, window, cx);
                    }
                });
            }
            self.focus_editor(window, cx);
        } else {
            let terminal = self.terminal.clone();
            self.reveal(terminal, at, window, cx);
        }
    }

    /// alt-t: the terminal goes to the folder of the file being edited, and
    /// gets the focus.
    fn terminal_to_file_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self
            .active_editor
            .as_ref()
            .and_then(|e| e.read(cx).path().and_then(Path::parent).map(Path::to_path_buf));
        if let Some(folder) = folder {
            let typed = self.terminal.update(cx, |t, cx| t.cd(&folder, cx));
            if !typed {
                self.show_notice(t("Un programme tourne dans le terminal : pas de cd"), cx);
            }
        }
        let terminal = self.terminal.clone();
        self.reveal(terminal, self.terminal_at, window, cx);
    }

    /// Recomputes an editor's gutter marks (git diff, off the interface's
    /// thread).
    /// F2's answer: the language server renames `old` (at byte `at` of
    /// `editor`) to `name` in every file; open files change in place (one
    /// undo), the others on disk.
    fn rename_symbol(&mut self, editor: Entity<EditorPanel>, old: String, at: usize, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = editor.read(cx).path().map(Path::to_path_buf) else { return };
        let text = editor.read(cx).state.read(cx).text().clone();
        let asked = crate::lsp::rename(&path, &text, at, name.clone(), cx);
        let Some(task) = self.sent_or_say(asked, cx) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(edits) if edits.files.is_empty() => this.show_notice(tf("« {} » ne peut pas être renommé ici", &[&old]), cx),
                Ok(edits) => {
                    let (places, files) = this.apply_server_edits(edits, window, cx);
                    this.show_notice(tf("« {} » → « {} » : {} endroit(s), {} fichier(s)", &[&old, &name, &places.to_string(), &files.to_string()]), cx);
                }
                Err(e) => this.show_notice(tf("Renommer : {}", &[&e.to_string()]), cx),
            })
            .ok();
        })
        .detach();
    }

    /// shift-alt-f: the file formatted by its language server. A file with a
    /// 42 header goes through c_formatter_42 (the norm) or not at all:
    /// clangd's own style breaks the norm.
    fn format_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.current_editor(window, cx) else { return };
        let Some(path) = editor.read(cx).path().map(Path::to_path_buf) else { return };
        let text = editor.read(cx).state.read(cx).text().clone();
        let language = editor.read(cx).language();
        if matches!(language, "c" | "cpp") && text.to_string().contains("#+#    #+#") {
            self.format_with_norm(editor, path, text.to_string(), window, cx);
            return;
        }
        if language == "python" {
            self.format_with_tool(editor, path, text.to_string(), window, cx);
            return;
        }
        self.format_with_server(&path, window, cx);
    }

    /// Formatting asked to the file's language server.
    fn format_with_server(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editors.iter().find(|e| e.read(cx).path() == Some(path)).cloned() else { return };
        let text = editor.read(cx).state.read(cx).text().clone();
        let language = editor.read(cx).language();
        let indent = cx.global::<config::Settings>().indent(language);
        let asked = crate::lsp::format(path, &text, indent.tab_size as u32, !indent.hard_tabs, cx);
        let Some(task) = self.sent_or_say(asked, cx) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(edits) => {
                    let (places, _) = this.apply_server_edits(edits, window, cx);
                    this.show_notice(if places == 0 { t("Déjà formaté").to_string() } else { t("Fichier formaté").to_string() }, cx);
                }
                Err(e) => this.show_notice(tf("Formater : {}", &[&e.to_string()]), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Python: the chosen formatter ([editor] python_formatter; basedpyright
    /// does not format), on the text given on stdin, from the file's folder
    /// so its setup.cfg or pyproject.toml counts. None installed: the
    /// language server, if it can.
    fn format_with_tool(&mut self, editor: Entity<EditorPanel>, path: PathBuf, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let file = path.clone();
        let choice = cx.global::<config::Settings>().editor.python_formatter;
        let running = cx.background_spawn(async move { run_python_formatter(&file, &text, choice.tools()) });
        cx.spawn_in(window, async move |this, cx| {
            let result = running.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(Some((tool, formatted))) => {
                    let before = editor.read(cx).state.read(cx).value().to_string();
                    if formatted == before {
                        this.show_notice(t("Déjà formaté"), cx);
                    } else {
                        editor.update(cx, |e, cx| e.replace_all(&formatted, window, cx));
                        this.show_notice(tf("Fichier formaté ({})", &[tool]), cx);
                    }
                }
                Ok(None) if choice == config::PythonFormatter::Auto && crate::lsp::can_format(&path, cx) => this.format_with_server(&path, window, cx),
                Ok(None) => match choice.tools() {
                    [one] => this.show_notice(tf("{} n'est pas installé (pip install --user {})", &[one, one]), cx),
                    _ => this.show_notice(t("Pas de formateur Python : installe autopep8 (pip install --user autopep8), ruff ou black"), cx),
                },
                Err((tool, e)) => this.show_notice(format!("{tool} : {e}"), cx),
            })
            .ok();
        })
        .detach();
    }

    /// A 42 file: c_formatter_42 (pip install --user c-formatter-42) on a
    /// copy, its result back in the editor.
    fn format_with_norm(&mut self, editor: Entity<EditorPanel>, path: PathBuf, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file.c".into());
        let running = cx.background_spawn(async move {
            let copy = std::env::temp_dir().join(format!("feather-format-{}-{name}", std::process::id()));
            std::fs::write(&copy, &text).map_err(|e| e.to_string())?;
            let out = std::process::Command::new("c_formatter_42").arg(&copy).output();
            let formatted = std::fs::read_to_string(&copy);
            let _ = std::fs::remove_file(&copy);
            match out {
                Err(_) => Err(None),
                Ok(out) if !out.status.success() => Err(Some(String::from_utf8_lossy(&out.stderr).trim().to_string())),
                Ok(_) => formatted.map_err(|e| Some(e.to_string())),
            }
            .map_err(|e: Option<String>| e)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = running.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(formatted) => {
                    editor.update(cx, |e, cx| e.replace_all(&formatted, window, cx));
                    this.show_notice(t("Formaté selon la norme (c_formatter_42)"), cx);
                }
                Err(None) => this.show_notice(t("Fichier 42 : le formatage de clangd ne suit pas la norme. Installe c_formatter_42 (pip install --user c-formatter-42) pour formater selon la norme"), cx),
                Err(Some(e)) => this.show_notice(tf("c_formatter_42 : {}", &[&e]), cx),
            })
            .ok();
        })
        .detach();
    }

    /// The request's task, or None after saying why there is none.
    fn sent_or_say(&mut self, asked: crate::lsp::Asked, cx: &mut Context<Self>) -> Option<Task<anyhow::Result<crate::lsp::Edits>>> {
        match asked {
            crate::lsp::Asked::Sent(task) => Some(task),
            crate::lsp::Asked::NoServer => {
                self.show_notice(t("Pas de serveur de langage pour ce fichier"), cx);
                None
            }
            crate::lsp::Asked::NotReady => {
                self.show_notice(t("Le serveur de langage démarre encore : réessaie dans un instant"), cx);
                None
            }
            crate::lsp::Asked::Unsupported(server) => {
                self.show_notice(tf("{} ne sait pas faire ça", &[server]), cx);
                None
            }
        }
    }

    /// A server's edits: open files in their editor (one undo each), the
    /// others written on disk. (places changed, files changed).
    fn apply_server_edits(&mut self, edits: crate::lsp::Edits, window: &mut Window, cx: &mut Context<Self>) -> (usize, usize) {
        let (mut places, mut files) = (0, 0);
        for (path, file_edits) in edits.files {
            if file_edits.is_empty() {
                continue;
            }
            match self.editor_of_path(&path, cx) {
                Some(editor) => {
                    let text = editor.read(cx).state.read(cx).text().clone();
                    let bytes = crate::lsp::byte_edits(&text, &file_edits, edits.utf16);
                    places += bytes.len();
                    editor.update(cx, |e, cx| e.apply_edits(bytes, window, cx));
                }
                None => {
                    let Ok(content) = std::fs::read_to_string(&path) else { continue };
                    let rope = gpui_kit::component::input::Rope::from(content.as_str());
                    let bytes = crate::lsp::byte_edits(&rope, &file_edits, edits.utf16);
                    let mut changed = content;
                    for (range, new_text) in &bytes {
                        if range.end <= changed.len() && changed.is_char_boundary(range.start) && changed.is_char_boundary(range.end) {
                            changed.replace_range(range.clone(), new_text);
                        }
                    }
                    places += bytes.len();
                    if std::fs::write(&path, changed).is_err() {
                        continue;
                    }
                }
            }
            files += 1;
        }
        (places, files)
    }

    /// The explorer's git marks, for every repository it shows, read off the
    /// interface's thread (one reading at a time).
    fn refresh_explorer_git(&mut self, cx: &mut Context<Self>) {
        self.git_panel.update(cx, |g, cx| g.refresh(cx));
        if self.reading_git {
            return;
        }
        self.reading_git = true;
        let roots = self.explorer.read(cx).roots().to_vec();
        let explorer = self.explorer.downgrade();
        let reading = cx.background_spawn(async move {
            let mut states = std::collections::HashMap::new();
            let mut tops: Vec<PathBuf> = Vec::new();
            for root in roots {
                let dir = if root.is_dir() { root } else { root.parent().map(Path::to_path_buf).unwrap_or(root) };
                // Folders of one repository: read it once.
                if tops.iter().any(|t| dir.starts_with(t)) {
                    continue;
                }
                let found = crate::git_marks::repo_states(&dir);
                if let Some(top) = found.keys().filter(|p| dir.starts_with(p)).min_by_key(|p| p.as_os_str().len()) {
                    tops.push(top.clone());
                }
                states.extend(found);
            }
            states
        });
        cx.spawn(async move |this, cx| {
            let states = reading.await;
            explorer.update(cx, |x, cx| x.set_git_states(states, cx)).ok();
            this.update(cx, |this: &mut Self, _| this.reading_git = false).ok();
        })
        .detach();
    }

    fn refresh_git_marks(&mut self, editor: &Entity<EditorPanel>, cx: &mut Context<Self>) {
        let Some(path) = editor.read(cx).path().map(Path::to_path_buf) else { return };
        let editor = editor.downgrade();
        let computing = cx.background_spawn(async move { crate::git_marks::changes(&path) });
        cx.spawn(async move |_, cx| {
            let changes = computing.await.unwrap_or_default();
            editor.update(cx, |e, cx| e.set_git_changes(changes, cx)).ok();
        })
        .detach();
    }

    /// The editor with the focus, or the last one used.
    fn current_editor(&self, window: &Window, cx: &App) -> Option<Entity<EditorPanel>> {
        self.editors
            .iter()
            .find(|e| e.focus_handle(cx).contains_focused(window, cx) && self.is_in_dock(e, cx))
            .or(self.active_editor.as_ref().filter(|e| self.is_in_dock(e, cx)))
            .cloned()
    }

    fn run_extension_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.current_editor(window, cx);
        let context = editor.as_ref().map(|e| e.read(cx).context(cx)).unwrap_or_default();
        let result = cx.global_mut::<crate::extensions::Extensions>().run_command(id, &context);
        match result {
            Ok(actions) => self.apply_extension_actions(editor, actions, window, cx),
            Err(e) => self.show_notice(e, cx),
        }
    }

    /// Runs the extensions' hooks of `event` for an editor.
    fn fire_extension_event(&mut self, event: &str, editor: Entity<EditorPanel>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(extensions) = cx.try_global::<crate::extensions::Extensions>() else { return };
        if extensions.infos().all(|i| !i.enabled) {
            return;
        }
        let context = editor.read(cx).context(cx);
        let actions = cx.global_mut::<crate::extensions::Extensions>().fire(event, &context);
        cx.global_mut::<config::ConfigErrors>().extensions =
            cx.global::<crate::extensions::Extensions>().first_error();
        self.apply_extension_actions(Some(editor), actions, window, cx);
    }

    /// The "type" hooks, when an extension has one (on every keystroke:
    /// nothing is built otherwise).
    fn fire_typing(&mut self, typed: String, editor: Entity<EditorPanel>, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.try_global::<crate::extensions::Extensions>().is_some_and(|x| x.listens("type")) {
            return;
        }
        let context = editor.read(cx).typing_context(typed, cx);
        let actions = cx.global_mut::<crate::extensions::Extensions>().fire("type", &context);
        let error = cx.global::<crate::extensions::Extensions>().first_error();
        if cx.global::<config::ConfigErrors>().extensions != error {
            cx.global_mut::<config::ConfigErrors>().extensions = error;
        }
        self.apply_extension_actions(Some(editor), actions, window, cx);
    }

    /// Does what an extension asked for.
    fn apply_extension_actions(
        &mut self,
        editor: Option<Entity<EditorPanel>>,
        actions: Vec<crate::extensions::Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::extensions::Action;
        for action in actions {
            match action {
                Action::SetText(text) => {
                    if let Some(editor) = &editor {
                        editor.update(cx, |e, cx| e.replace_all(&text, window, cx));
                    }
                }
                Action::Insert(text) => {
                    if let Some(editor) = &editor {
                        editor.update(cx, |e, cx| e.insert(&text, window, cx));
                    }
                }
                Action::Notify(text) => self.show_notice(text, cx),
                Action::Float(float) => {
                    if let Some(editor) = &editor {
                        editor.update(cx, |e, cx| e.float(&float, cx));
                    }
                }
                Action::Diagnostics { source, items } => {
                    let Some(editor) = &editor else { continue };
                    let e = editor.read(cx);
                    let Some(path) = e.path().map(Path::to_path_buf) else { continue };
                    let state = e.state.clone();
                    let text = state.read(cx).text().clone();
                    let diagnostics = items.into_iter().map(|p| extension_diagnostic(&text, p, &source)).collect();
                    lsp::set_extra_diagnostics(&state, &path, &source, diagnostics, cx);
                }
                Action::Open(path, line) => {
                    self.open_file(path.clone(), window, cx);
                    if let (Some(line), Some(opened)) = (line, self.editor_of_path(&path, cx)) {
                        opened.update(cx, |e, cx| e.go_to_line(line, window, cx));
                    }
                }
                Action::Run(request) => {
                    let path = editor.as_ref().and_then(|e| e.read(cx).path().map(Path::to_path_buf));
                    let (program, args, cwd) = (request.program.clone(), request.args.clone(), request.cwd.clone());
                    let running = cx.background_spawn(async move {
                        crate::extensions::run_line(&program, &args, cwd.as_deref())
                    });
                    cx.spawn_in(window, async move |this, cx| {
                        let result = running.await;
                        this.update_in(cx, |this: &mut Self, window, cx| {
                            // The file it ran for, if still open.
                            let editor = path.as_ref().and_then(|p| this.editor_of_path(p, cx));
                            let context = editor.as_ref().map(|e| e.read(cx).context(cx)).unwrap_or_default();
                            let actions =
                                cx.global_mut::<crate::extensions::Extensions>().finish_run(&request, result, &context);
                            this.apply_extension_actions(editor, actions, window, cx);
                        })
                        .ok();
                    })
                    .detach();
                }
            }
        }
    }

    /// Shows `text` in the status bar for a few seconds.
    pub fn show_notice(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let delay = Duration::from_secs(4);
        self.notice = Some((text.into(), Instant::now() + delay));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay + Duration::from_millis(50)).await;
            this.update(cx, |_: &mut Self, cx| cx.notify()).ok();
        })
        .detach();
    }

    /// Every action whose shortcut the settings page lets you change: the
    /// palette's commands, plus moving panels.
    pub(crate) fn shortcut_commands() -> Vec<PaletteCommand> {
        let mut commands = Self::palette_commands();
        let c = |label: &'static str, action: Box<dyn Action>| PaletteCommand { label: label.into(), action };
        commands.extend([
            c(t("Envoyer le panneau à gauche"), Box::new(MovePanelLeft)),
            c(t("Envoyer le panneau à droite"), Box::new(MovePanelRight)),
            c(t("Envoyer le panneau en bas"), Box::new(MovePanelDown)),
            c(t("Envoyer le panneau au centre"), Box::new(MovePanelCenter)),
            c(t("Prendre la complétion"), Box::new(editor_panel::AcceptCompletion)),
            c(t("Aller à la zone de code 1"), Box::new(FocusGroup1)),
            c(t("Aller à la zone de code 2"), Box::new(FocusGroup2)),
            c(t("Aller à la zone de code 3"), Box::new(FocusGroup3)),
            c(t("Aller à la zone de code 4"), Box::new(FocusGroup4)),
            c(t("Aller au panneau de gauche"), Box::new(FocusLeft)),
            c(t("Aller au panneau de droite"), Box::new(FocusRight)),
            c(t("Aller au panneau du dessus"), Box::new(FocusUp)),
            c(t("Aller au panneau du dessous"), Box::new(FocusDown)),
        ]);
        commands
    }

    /// The commands listed in the palette (ctrl-shift-p), with their actions.
    fn palette_commands() -> Vec<PaletteCommand> {
        use editor_panel::{
            DeleteLine, DuplicateLine, MoveLineDown, MoveLineUp, Save, SelectLine,
            SelectNextOccurrence, ToggleComment,
        };
        let c = |label: &'static str, action: Box<dyn Action>| PaletteCommand { label: label.into(), action };
        vec![
            c(t("Chercher un fichier"), Box::new(OpenFileFinder)),
            c(t("Ouvrir un fichier à côté (split)"), Box::new(OpenBeside)),
            c(t("Ouvrir un fichier en dessous (split)"), Box::new(OpenBelow)),
            c(t("Aller à la ligne"), Box::new(GoToLine)),
            c(t("Aller à la définition"), Box::new(gpui_kit::component::input::GoToDefinition)),
            c(t("Proposer des complétions"), Box::new(gpui_kit::component::input::ShowCompletions)),
            c(t("Enregistrer"), Box::new(Save)),
            c(t("Fermer l'onglet"), Box::new(CloseTab)),
            c(t("Afficher ou masquer le terminal"), Box::new(ToggleTerminal)),
            c(t("Terminal : aller dans le dossier du fichier"), Box::new(TerminalToFileFolder)),
            c(t("Afficher ou masquer les fichiers"), Box::new(ToggleExplorer)),
            c(t("Aller aux fichiers"), Box::new(FocusExplorer)),
            c(t("Aller au code"), Box::new(FocusEditor)),
            c(t("Commenter ou décommenter"), Box::new(ToggleComment)),
            c(t("Monter la ligne"), Box::new(MoveLineUp)),
            c(t("Descendre la ligne"), Box::new(MoveLineDown)),
            c(t("Dupliquer la ligne"), Box::new(DuplicateLine)),
            c(t("Supprimer la ligne"), Box::new(DeleteLine)),
            c(t("Sélectionner la ligne"), Box::new(SelectLine)),
            c(t("Sélectionner l'occurrence suivante"), Box::new(SelectNextOccurrence)),
            c(t("Ouvrir les réglages"), Box::new(OpenSettings)),
            c(t("Extensions"), Box::new(OpenExtensions)),
            c(t("Chercher dans le projet"), Box::new(SearchProject)),
            c(t("Mode zen (le code seul)"), Box::new(ToggleZen)),
            c(t("Synchroniser la config maintenant"), Box::new(SyncConfig)),
            c(t("Insérer un snippet…"), Box::new(InsertSnippet)),
            c(t("Créer un snippet (depuis la sélection)…"), Box::new(CreateSnippet)),
            c(t("Créer un thème (créateur de thème)"), Box::new(OpenThemeCreator)),
            c(t("Aperçu Markdown"), Box::new(MarkdownPreview)),
            c(t("Git : afficher l'onglet"), Box::new(ShowGit)),
            c(t("Renommer le symbole"), Box::new(RenameSymbol)),
            c(t("Retirer du workspace…"), Box::new(RemoveFromWorkspace)),
            c(t("Formater le fichier"), Box::new(FormatFile)),
            c(t("Ouvrir un fichier…"), Box::new(crate::welcome::OpenFileDialog)),
            c(t("Ouvrir un dossier…"), Box::new(crate::welcome::OpenFolderDialog)),
            c(t("Nouveau fichier"), Box::new(crate::welcome::NewFile)),
            c(t("Ouvrir settings.toml"), Box::new(OpenSettingsFile)),
            c(t("Ouvrir les raccourcis (keymap.toml)"), Box::new(OpenKeymap)),
            c(t("Créer un preset"), Box::new(CreatePreset)),
            c(t("Installer un serveur de langage"), Box::new(InstallLanguageServer)),
            c(t("Afficher ou masquer les flèches d'erreurs"), Box::new(ToggleErrorArrows)),
            c(t("Ouvrir un preset"), Box::new(OpenPreset)),
            c(t("Fichier suivant"), Box::new(NextTab)),
            c(t("Fichier précédent"), Box::new(PreviousTab)),
            c(t("Zoomer"), Box::new(ZoomIn)),
            c(t("Dézoomer"), Box::new(ZoomOut)),
            c(t("Réinitialiser le zoom"), Box::new(ResetZoom)),
            c(t("Quitter"), Box::new(Quit)),
        ]
    }

    /// Opens the palette: "" for files, ">" for commands, ":" for a line.
    /// Closes every editor's hover, error and completion bubbles.
    fn dismiss_bubbles(&self, cx: &mut Context<Self>) {
        for editor in &self.editors {
            let state = editor.read(cx).state.clone();
            state.update(cx, |s, cx| {
                s.dismiss_lsp_overlays(cx);
                s.clear_diagnostic_popover(cx);
            });
        }
    }

    fn open_palette(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_bubbles(cx);
        let return_focus = window.focused(cx);
        let roots = self.explorer.read(cx).roots().to_vec();
        let mut commands = Self::palette_commands();
        // The extensions' commands too.
        if let Some(extensions) = cx.try_global::<crate::extensions::Extensions>() {
            commands.extend(extensions.commands().into_iter().map(|c| PaletteCommand {
                label: c.title.into(),
                action: Box::new(RunExtensionCommand { id: c.id }),
            }));
        }
        let palette = Palette::new(&roots, commands, query, window, cx);
        let events = cx.subscribe_in(&palette, window, |this, _, event: &PaletteEvent, window, cx| {
            this.on_palette_event(event, window, cx)
        });
        palette.update(cx, |p, cx| p.focus(window, cx));
        self.palette = Some((palette, return_focus, events));
        self.palette_split = None;
        self.palette_question = None;
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, Some(focus), _)) = self.palette.take() {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    fn on_palette_event(&mut self, event: &PaletteEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.close_palette(window, cx);
        let split = self.palette_split.take();
        let question = self.palette_question.take();
        match event {
            PaletteEvent::Answer(answer) => match question {
                Some(Question::NewPreset) => match config::create_preset(answer.trim(), cx) {
                    Ok(path) => self.open_file(path, window, cx),
                    Err(e) => self.show_notice(e, cx),
                },
                Some(Question::InstallServer) => lsp::install_server(answer, cx),
                Some(Question::OpenPath) => self.open_path(PathBuf::from(answer.trim()), window, cx),
                Some(Question::Snippet) => {
                    let prefix = answer.split(" — ").next().unwrap_or(answer).trim().to_string();
                    if let Some(editor) = self.active_editor.clone().filter(|e| self.is_in_dock(e, cx)) {
                        let language = editor.read(cx).language();
                        let (snippets, _) = crate::snippets::for_language(config::loaded_dir(cx).as_deref(), language);
                        if let Some(snippet) = snippets.into_iter().find(|s| s.prefix == prefix) {
                            let at = editor.read(cx).cursor_offset(cx);
                            editor.update(cx, |e, cx| e.insert_snippet(at, &snippet.body, window, cx));
                            editor.focus_handle(cx).focus(window, cx);
                        }
                    }
                }
                Some(Question::RemoveRoot) => {
                    let path = PathBuf::from(answer.trim());
                    self.explorer.update(cx, |x, cx| x.remove_root(&path, cx));
                }
                Some(Question::Rename) => {
                    let name = answer.trim().to_string();
                    if let Some((editor, old, at)) = self.rename_target.take().filter(|_| !name.is_empty()) {
                        self.rename_symbol(editor, old, at, name, window, cx);
                    }
                }
                Some(Question::NewSnippet) => {
                    let prefix = answer.trim();
                    let editor = self.active_editor.clone().filter(|e| self.is_in_dock(e, cx));
                    if let (Some(dir), Some(editor), false) = (config::loaded_dir(cx), editor, prefix.is_empty()) {
                        let (language, selected) = (editor.read(cx).language(), editor.read(cx).selected_text(cx));
                        let body = if selected.is_empty() { "$0".to_string() } else { selected.replace('$', "\\$") + "$0" };
                        match crate::snippets::create(&dir, language, prefix, &body) {
                            Ok(path) => {
                                self.show_notice(tf("Snippet « {} » créé : tape-le puis Tab, ou prends-le dans l'autocomplétion", &[prefix]), cx);
                                self.open_file(path, window, cx);
                            }
                            Err(e) => self.show_notice(e, cx),
                        }
                    }
                }
                Some(Question::OpenPreset) => {
                    if let Some(dir) = config::loaded_dir(cx) {
                        self.open_file(config::preset_path(&dir, answer), window, cx)
                    }
                }
                None => {}
            },
            PaletteEvent::OpenFile(path) => self.open_file_in(path.clone(), false, split, window, cx),
            PaletteEvent::GoToLine(line) => {
                if let Some(editor) = self.active_editor.clone().filter(|e| self.is_in_dock(e, cx)) {
                    editor.update(cx, |e, cx| e.go_to_line(*line, window, cx));
                    self.reveal(editor, DockPlacement::Center, window, cx);
                }
            }
            // With the focus back where it was, editor commands reach the editor.
            PaletteEvent::Run(action) => window.dispatch_action(action.boxed_clone(), cx),
            PaletteEvent::Dismissed => {}
        }
    }

    /// ctrl-shift-e: focus the file list, or go back to the code.
    fn focus_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.explorer.focus_handle(cx).contains_focused(window, cx) {
            self.focus_editor(window, cx);
        } else {
            let explorer = self.explorer.clone();
            self.reveal(explorer, self.explorer_at, window, cx);
        }
    }

    /// ctrl-b: show or hide the file list wherever it lives.
    fn toggle_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.explorer_at;
        if at == DockPlacement::Center {
            return self.focus_explorer(window, cx);
        }
        let had_focus = self.explorer.focus_handle(cx).contains_focused(window, cx);
        self.dock.update(cx, |d, cx| d.toggle_dock(at, window, cx));
        if had_focus {
            self.focus_editor(window, cx);
        }
    }

    /// Advances the benchmark by one frame: warm up, scroll the editor one
    /// step per frame, then type a key every other frame, then report.
    fn bench_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editors.first() else { return };
        let state = editor.read(cx).state.clone();
        self.bench = match self.bench {
            Bench::Off | Bench::Done => return,
            Bench::Warmup(0) => {
                perf::record_frames(true);
                Bench::Scroll(0)
            }
            Bench::Warmup(n) => Bench::Warmup(n - 1),
            Bench::Scroll(n) if n < SCROLL_FRAMES => {
                let y = px(-(n as f32) * SCROLL_STEP);
                state.update(cx, |s, cx| s.set_scroll_offset(point(px(0.), y), cx));
                Bench::Scroll(n + 1)
            }
            Bench::Scroll(_) => {
                perf::record_frames(false);
                state.update(cx, |s, cx| s.set_scroll_offset(point(px(0.), px(0.)), cx));
                Bench::Type(0)
            }
            Bench::Type(n) if n < TYPED_KEYS * 2 => {
                if n % 2 == 0 {
                    perf::edit_started();
                    state.update(cx, |s, cx| s.insert("x", window, cx));
                }
                Bench::Type(n + 1)
            }
            Bench::Type(_) => {
                println!("{}", perf::report(perf::resident_memory_mb()));
                cx.quit();
                Bench::Done
            }
        };
        window.request_animation_frame();
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::geometry::new_frame(cx);
        if perf::first_paint_done() {
            self.bench_step(window, cx);
        } else if !matches!(self.bench, Bench::Off) {
            window.request_animation_frame();
        }

        let muted = cx.theme().muted_foreground;
        let title = TitleBar::new().child(div().text_xs().text_color(muted).child(self.project_name.clone()));
        let status_bar = self.render_status_bar(cx);
        let tab_strip = self.render_tab_strip(cx);
        // [ui] opacity: the window's one background, under everything.
        let tint = cx.try_global::<config::WindowTint>().and_then(|t| t.0);

        div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(tint, |d, tint| d.bg(tint))
            .on_action(cx.listener(|this, _: &ToggleTerminal, window, cx| {
                this.toggle_terminal(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleExplorer, window, cx| {
                this.toggle_explorer(window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusEditor, window, cx| this.focus_editor(window, cx)))
            .on_action(cx.listener(|this, _: &FocusGroup1, window, cx| this.focus_group(0, window, cx)))
            .on_action(cx.listener(|this, _: &FocusGroup2, window, cx| this.focus_group(1, window, cx)))
            .on_action(cx.listener(|this, _: &FocusGroup3, window, cx| this.focus_group(2, window, cx)))
            .on_action(cx.listener(|this, _: &FocusGroup4, window, cx| this.focus_group(3, window, cx)))
            .on_action(cx.listener(|this, _: &CreatePreset, window, cx| {
                this.ask(Question::NewPreset, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenPreset, window, cx| this.ask(Question::OpenPreset, window, cx)))
            .on_action(cx.listener(|this, action: &RunExtensionCommand, window, cx| {
                this.run_extension_command(&action.id, window, cx)
            }))
            .on_action(cx.listener(|_, _: &ToggleErrorArrows, _, cx| {
                let on = cx.global::<config::Settings>().editor.error_arrows;
                if let Err(e) = config::set_setting(&["editor", "error_arrows"], toml_edit::value(!on), cx) {
                    cx.global_mut::<config::ConfigErrors>().settings = Some(e);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::welcome::OpenFileDialog, window, cx| {
                this.open_dialog(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::welcome::OpenFolderDialog, window, cx| {
                this.open_dialog(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::welcome::NewFile, window, cx| this.new_file(window, cx)))
            .on_action(cx.listener(|this, action: &crate::welcome::OpenRecent, window, cx| {
                this.open_path(action.path.clone(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &InsertSnippet, window, cx| this.ask(Question::Snippet, window, cx)))
            .on_action(cx.listener(|this, _: &CreateSnippet, window, cx| this.ask(Question::NewSnippet, window, cx)))
            .on_action(cx.listener(|_, _: &SyncConfig, _, cx| {
                cx.default_global::<crate::sync::Requested>().0 = true;
            }))
            .on_action(cx.listener(|this, _: &InstallLanguageServer, window, cx| {
                this.ask(Question::InstallServer, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenBeside, window, cx| {
                this.open_split_palette(Placement::Right, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenBelow, window, cx| {
                this.open_split_palette(Placement::Bottom, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close_tab(window, cx)))
            .on_action(cx.listener(|this, _: &TerminalToFileFolder, window, cx| {
                this.terminal_to_file_folder(window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenFileFinder, window, cx| this.open_palette("", window, cx)))
            .on_action(cx.listener(|this, _: &OpenCommands, window, cx| this.open_palette(">", window, cx)))
            .on_action(cx.listener(|this, _: &GoToLine, window, cx| this.open_palette(":", window, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle_tab(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.cycle_tab(-1, window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(Some(1), cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(Some(-1), cx)))
            .on_action(cx.listener(|this, _: &ResetZoom, _, cx| this.zoom(None, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings_page(window, cx)))
            .on_action(cx.listener(|this, _: &OpenExtensions, window, cx| this.open_extensions_page(window, cx)))
            .on_action(cx.listener(|this, _: &OpenThemeCreator, window, cx| this.open_theme_creator(window, cx)))
            .on_action(cx.listener(|_, _: &FocusLeft, window, cx| focus_toward(crate::geometry::Direction::Left, window, cx)))
            .on_action(cx.listener(|_, _: &FocusRight, window, cx| focus_toward(crate::geometry::Direction::Right, window, cx)))
            .on_action(cx.listener(|_, _: &FocusUp, window, cx| focus_toward(crate::geometry::Direction::Up, window, cx)))
            .on_action(cx.listener(|_, _: &FocusDown, window, cx| focus_toward(crate::geometry::Direction::Down, window, cx)))
            .on_action(cx.listener(|this, _: &RenameSymbol, window, cx| {
                let Some(editor) = this.current_editor(window, cx) else { return };
                let (name, at) = editor.read(cx).name_at_cursor(cx);
                if name.is_empty() {
                    this.show_notice(t("Mets le curseur sur un nom pour le renommer"), cx);
                    return;
                }
                this.rename_target = Some((editor, name, at));
                this.ask(Question::Rename, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FormatFile, window, cx| this.format_file(window, cx)))
            .on_action(cx.listener(|this, _: &RemoveFromWorkspace, window, cx| {
                if this.explorer.read(cx).removable_roots().is_empty() {
                    this.show_notice(t("Rien d'ajouté à retirer : seul le projet est dans la liste"), cx);
                } else {
                    this.ask(Question::RemoveRoot, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowGit, window, cx| {
                let panel = this.git_panel.clone();
                this.reveal(panel, DockPlacement::Left, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MarkdownPreview, window, cx| this.markdown_preview(window, cx)))
            .on_action(cx.listener(|this, _: &SearchProject, window, cx| this.open_search_page(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleZen, window, cx| this.toggle_zen(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettingsFile, window, cx| {
                this.open_file(config::config_dir().join("settings.toml"), window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenKeymap, window, cx| {
                this.open_file(config::config_dir().join("keymap.toml"), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusExplorer, window, cx| {
                this.focus_explorer(window, cx)
            }))
            .on_action(cx.listener(|this, _: &MovePanelLeft, window, cx| {
                this.move_focused_panel(DockPlacement::Left, window, cx)
            }))
            .on_action(cx.listener(|this, _: &MovePanelRight, window, cx| {
                this.move_focused_panel(DockPlacement::Right, window, cx)
            }))
            .on_action(cx.listener(|this, _: &MovePanelDown, window, cx| {
                this.move_focused_panel(DockPlacement::Bottom, window, cx)
            }))
            .on_action(cx.listener(|this, _: &MovePanelCenter, window, cx| {
                this.move_focused_panel(DockPlacement::Center, window, cx)
            }))
            .child(title)
            .child(div().relative().flex_1().min_h_0().child(self.dock.clone()).children(tab_strip))
            // Zen mode: no status bar either.
            .when(self.zen.is_none(), |d| d.child(status_bar))
            .children(self.palette.as_ref().map(|(palette, _, _)| {
                // A click outside closes it; the palette sits near the top.
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .justify_center()
                    .pt(px(56.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.close_palette(window, cx)),
                    )
                    .child(
                        div()
                            .w(px(620.))
                            .h_auto()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(palette.clone()),
                    )
            }))
            // Painted last: marks the end of each frame for the measurements.
            .child(canvas(|_, _, _| {}, |_, _, _, _| perf::frame_painted()).absolute().size_0())
    }
}

/// The current git branch of the project (or the short commit when
/// detached), found by walking up to the .git folder.
/// When the repository's index last changed (commits, adds, checkouts).
/// ctrl-k + an arrow: the focus to the panel on that side.
fn focus_toward(direction: crate::geometry::Direction, window: &mut Window, cx: &mut App) {
    if let Some(focus) = crate::geometry::neighbor(direction, window, cx) {
        focus.focus(window, cx);
    }
}

fn git_index_time(dir: &Path) -> Option<std::time::SystemTime> {
    let mut current = Some(dir);
    while let Some(d) = current {
        if let Ok(meta) = std::fs::metadata(d.join(".git").join("index")) {
            return meta.modified().ok();
        }
        current = d.parent();
    }
    None
}

fn git_branch(dir: &Path) -> Option<SharedString> {
    let dir = dir.canonicalize().ok()?;
    let git = dir.ancestors().map(|d| d.join(".git")).find(|g| g.exists())?;
    // In a worktree or submodule, .git is a file pointing to the real folder.
    let git = if git.is_file() {
        let pointer = std::fs::read_to_string(&git).ok()?;
        let target = pointer.strip_prefix("gitdir:")?.trim();
        git.parent()?.join(target)
    } else {
        git
    };
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let head = head.trim();
    let name = match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => branch.to_string(),
        None => head.chars().take(7).collect(),
    };
    Some(name.into())
}

/// Takes a panel out of its region and adds it to another one, opening that
/// region if it was collapsed.
fn rehome<P: Panel>(
    dock: &mut DockArea,
    panel: Entity<P>,
    to: DockPlacement,
    size: Option<Pixels>,
    window: &mut Window,
    cx: &mut Context<DockArea>,
) {
    dock.remove_panel(panel.clone(), window, cx);
    dock.add_panel_view(panel_handle(panel), to, size, window, cx);
    if to != DockPlacement::Center && !dock.is_dock_open(to) {
        dock.toggle_dock(to, window, cx);
    }
    // A region left empty by the move would keep its space: close it.
    for side in [DockPlacement::Left, DockPlacement::Right, DockPlacement::Bottom] {
        if dock.has_dock(side) && dock.is_dock_open(side) && dock.is_empty(side, cx) {
            dock.toggle_dock(side, window, cx);
        }
    }
}

/// The first of `tools` installed, on `text`: (its name, the result);
/// None when none is installed, Err with its message when it refuses.
fn run_python_formatter(file: &Path, text: &str, tools: &[&'static str]) -> Result<Option<(&'static str, String)>, (&'static str, String)> {
    use std::io::Write as _;
    let name = file.to_string_lossy().into_owned();
    for &tool in tools {
        let args: Vec<&str> = match tool {
            "ruff" => vec!["format", "--quiet", "--stdin-filename", &name, "-"],
            "black" => vec!["-q", "--stdin-filename", &name, "-"],
            // autopep8 reads stdin with "-"; its config is found from the
            // current folder (setup.cfg, tox.ini, .pep8, pyproject.toml).
            _ => vec!["-"],
        };
        let mut command = std::process::Command::new(tool);
        use std::process::Stdio;
        command.args(&args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(dir) = file.parent().filter(|d| d.is_dir()) {
            command.current_dir(dir);
        }
        let Ok(mut child) = command.spawn() else { continue };
        let mut stdin = child.stdin.take().expect("piped");
        let input = text.to_string();
        // Written from a thread: a large file fills the pipe while the
        // formatter's output is not read yet.
        let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
        let out = child.wait_with_output().map_err(|e| (tool, e.to_string()))?;
        let _ = writer.join();
        if !out.status.success() {
            let message = String::from_utf8_lossy(&out.stderr).trim().lines().last().unwrap_or_default().to_string();
            return Err((tool, message));
        }
        return Ok(Some((tool, String::from_utf8_lossy(&out.stdout).into_owned())));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    // No glob import here: with test-support, `gpui_kit::*` also exports
    // GPUI's `test` macro, which would shadow Rust's own #[test].
    use gpui_kit::{
        Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext,
        component::dock::{DockPlacement, PaneRef, PanelId},
        px,
    };

    use super::{Workspace, init};

    fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
        });
        let (workspace, cx) =
            cx.add_window_view(|window, cx| Workspace::new(None, false, window, cx));
        cx.run_until_parked();
        (workspace, cx)
    }

    fn region_is_empty(workspace: &Entity<Workspace>, placement: DockPlacement, cx: &mut VisualTestContext) -> bool {
        cx.update(|_, cx| {
            let dock = workspace.read(cx).dock.clone();
            dock.read(cx).is_empty(placement, cx)
        })
    }


    #[test]
    fn python_is_formatted_by_ruff_or_black() {
        let file = std::env::temp_dir().join("feather-format-test.py");
        for tool in ["autopep8", "ruff", "black"] {
            match super::run_python_formatter(&file, "x=( 1,2 )\nprint( x )\n", &[tool]) {
                Ok(Some((_, formatted))) => assert_eq!(formatted, "x = (1, 2)\nprint(x)\n", "{tool}"),
                Ok(None) => eprintln!("{tool} is not installed here: nothing to check"),
                Err((tool, e)) => panic!("{tool}: {e}"),
            }
        }
        // black and ruff refuse broken code (autopep8 leaves it as it is).
        let refused = super::run_python_formatter(&file, "def (:\n", &["ruff", "black"]);
        assert!(!matches!(refused, Ok(Some(_))), "broken code is not formatted");
        assert!(matches!(super::run_python_formatter(&file, "", &["no-such-formatter"]), Ok(None)));
    }
    #[gpui_kit::test]
    fn ctrl_shift_arrow_moves_the_focused_terminal(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        assert!(!region_is_empty(&workspace, DockPlacement::Bottom, cx));
        assert!(region_is_empty(&workspace, DockPlacement::Right, cx));

        cx.update(|window, cx| {
            let terminal = workspace.read(cx).terminal.clone();
            terminal.focus_handle(cx).focus(window, cx);
        });
        cx.simulate_keystrokes("ctrl-shift-right");
        cx.run_until_parked();

        assert!(!region_is_empty(&workspace, DockPlacement::Right, cx), "the terminal should be on the right");
        assert!(region_is_empty(&workspace, DockPlacement::Bottom, cx), "the bottom region should be empty");
    }

    #[gpui_kit::test]
    fn ctrl_shift_arrow_in_the_editor_moves_nothing(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-shift-right");
        cx.run_until_parked();
        assert!(region_is_empty(&workspace, DockPlacement::Right, cx));
        assert!(!region_is_empty(&workspace, DockPlacement::Bottom, cx));
    }

    fn focused(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> &'static str {
        cx.update(|window, cx| {
            let w = workspace.read(cx);
            if w.terminal.focus_handle(cx).contains_focused(window, cx) {
                "terminal"
            } else if w.explorer.focus_handle(cx).contains_focused(window, cx) {
                "explorer"
            } else if w.editors.iter().any(|e| e.focus_handle(cx).contains_focused(window, cx)) {
                "editor"
            } else {
                "nothing"
            }
        })
    }

    fn region_is_open(workspace: &Entity<Workspace>, placement: DockPlacement, cx: &mut VisualTestContext) -> bool {
        cx.update(|_, cx| workspace.read(cx).dock.read(cx).is_dock_open(placement))
    }

    #[gpui_kit::test]
    fn backtick_focuses_the_terminal_then_hides_it(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        assert_eq!(focused(&workspace, cx), "editor");

        cx.simulate_keystrokes("ctrl-`");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "terminal");
        assert!(region_is_open(&workspace, DockPlacement::Bottom, cx));

        cx.simulate_keystrokes("ctrl-`");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "editor");
        assert!(!region_is_open(&workspace, DockPlacement::Bottom, cx));

        cx.simulate_keystrokes("ctrl-`");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "terminal", "a hidden terminal comes back focused");
        assert!(region_is_open(&workspace, DockPlacement::Bottom, cx));
    }

    #[gpui_kit::test]
    fn ctrl_1_and_ctrl_shift_e_move_the_focus(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-shift-e");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "explorer");

        cx.simulate_keystrokes("ctrl-1");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "editor");

        cx.simulate_keystrokes("ctrl-`");
        cx.simulate_keystrokes("ctrl-1");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "editor");
    }

    #[gpui_kit::test]
    fn the_terminal_shortcut_follows_a_moved_terminal(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-`");
        cx.simulate_keystrokes("ctrl-shift-right");
        cx.run_until_parked();
        assert!(region_is_open(&workspace, DockPlacement::Right, cx));

        cx.simulate_keystrokes("ctrl-`");
        cx.run_until_parked();
        assert!(!region_is_open(&workspace, DockPlacement::Right, cx), "ctrl-` hides it on the right");
        assert_eq!(focused(&workspace, cx), "editor");
    }

    /// A throwaway project: src/main.c and a Makefile, in a folder no other
    /// test uses (tests run in parallel and delete their folder at the end).
    fn project(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("feather-test-workspace-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.c"), "int main(void)\n{\n}\n").unwrap();
        std::fs::write(dir.join("Makefile"), "all:\n").unwrap();
        dir
    }

    fn open_in(dir: std::path::PathBuf, cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
        });
        let (workspace, cx) =
            cx.add_window_view(|window, cx| Workspace::new(Some(dir), false, window, cx));
        cx.run_until_parked();
        (workspace, cx)
    }

    fn open_editors(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
        cx.update(|_, cx| {
            let w = workspace.read(cx);
            w.editors
                .iter()
                .filter(|e| w.is_in_dock(e, cx))
                .map(|e| {
                    e.read(cx)
                        .path()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "untitled".into())
                })
                .collect()
        })
    }

    #[gpui_kit::test]
    fn the_explorer_opens_files_from_the_keyboard(cx: &mut TestAppContext) {
        let dir = project("explorer");
        let (workspace, cx) = open_in(dir.clone(), cx);
        assert_eq!(open_editors(&workspace, cx), ["untitled"]);

        cx.simulate_keystrokes("ctrl-shift-e");
        // Rows: src/, Makefile. Expand src/, go down to main.c, open it.
        cx.simulate_keystrokes("right down enter");
        cx.run_until_parked();

        assert_eq!(open_editors(&workspace, cx), ["main.c"], "main.c replaces the blank untitled tab");
        assert_eq!(focused(&workspace, cx), "editor");

        // Opening it again shows the same tab instead of a second one.
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx))
        });
        assert_eq!(open_editors(&workspace, cx), ["main.c"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_s_saves_and_changes_save_on_their_own(cx: &mut TestAppContext) {
        let dir = project("save");
        let file = dir.join("Makefile");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(file.clone(), window, cx)));
        let editor = cx.update(|_, cx| workspace.read(cx).active_editor.clone().unwrap());

        // ctrl-s writes the file and clears the dirty mark.
        cx.update(|window, cx| {
            let state = editor.read(cx).state.clone();
            state.update(cx, |s, cx| s.insert("# ", window, cx));
        });
        assert!(cx.update(|_, cx| editor.read(cx).is_dirty()));
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(!cx.update(|_, cx| editor.read(cx).is_dirty()));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# all:\n");

        // Without ctrl-s, the change lands on disk a second later.
        cx.update(|window, cx| {
            let state = editor.read(cx).state.clone();
            state.update(cx, |s, cx| s.insert("x", window, cx));
        });
        cx.executor().advance_clock(std::time::Duration::from_millis(1100));
        cx.run_until_parked();
        assert!(!cx.update(|_, cx| editor.read(cx).is_dirty()));
        assert!(std::fs::read_to_string(&file).unwrap().starts_with("# x"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn tab_names(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
        cx.update(|_, cx| {
            let w = workspace.read(cx);
            let dock = w.dock.read(cx);
            w.editors
                .iter()
                .filter_map(|e| dock.panel(gpui_kit::component::dock::PanelId::from(e.entity_id())))
                .map(|p| {
                    gpui_kit::component::dock::PanelHandle::of(p)
                        .and_then(|h| h.tab_name(cx))
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "<no presentation>".into())
                })
                .collect()
        })
    }

    #[gpui_kit::test]
    fn tabs_show_file_names_and_ctrl_w_closes_them(cx: &mut TestAppContext) {
        let dir = project("tabs");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| {
                w.open_file(dir.join("src/main.c"), window, cx);
                w.open_file(dir.join("Makefile"), window, cx);
            })
        });
        assert_eq!(tab_names(&workspace, cx), ["main.c", "Makefile"]);

        // ctrl-w closes the focused tab (Makefile) and focuses main.c.
        cx.simulate_keystrokes("ctrl-w");
        cx.run_until_parked();
        assert_eq!(open_editors(&workspace, cx), ["main.c"]);
        assert_eq!(focused(&workspace, cx), "editor");

        // In the terminal, ctrl-w belongs to the shell: no tab closes.
        cx.simulate_keystrokes("ctrl-` ctrl-w");
        cx.run_until_parked();
        assert_eq!(open_editors(&workspace, cx), ["main.c"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn vscode_editing_shortcuts_edit_the_file(cx: &mut TestAppContext) {
        let dir = project("editing");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx))
        });
        let editor = cx.update(|_, cx| workspace.read(cx).active_editor.clone().unwrap());
        let text = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| editor.read(cx).state.read(cx).value().to_string())
        };
        cx.update(|_, cx| {
            let state = editor.read(cx).state.clone();
            state.update(cx, |s, cx| s.set_selected_range(0..0, cx));
        });
        let original = "int main(void)\n{\n}\n";
        assert_eq!(text(cx), original);

        cx.simulate_keystrokes("ctrl-/");
        assert_eq!(text(cx), "// int main(void)\n{\n}\n");
        cx.simulate_keystrokes("ctrl-/");
        assert_eq!(text(cx), original);

        cx.simulate_keystrokes("alt-down");
        assert_eq!(text(cx), "{\nint main(void)\n}\n");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(cx), original, "one undo reverts the whole move");

        // Undo selects the restored lines: back to a plain cursor on line 1.
        cx.update(|_, cx| {
            let state = editor.read(cx).state.clone();
            state.update(cx, |s, cx| s.set_selected_range(0..0, cx));
        });
        cx.simulate_keystrokes("ctrl-shift-d");
        assert_eq!(text(cx), "int main(void)\nint main(void)\n{\n}\n");
        cx.simulate_keystrokes("ctrl-shift-k");
        assert_eq!(text(cx), original);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn palette_open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
        cx.update(|_, cx| workspace.read(cx).palette.is_some())
    }

    #[gpui_kit::test]
    fn ctrl_p_finds_and_opens_a_file(cx: &mut TestAppContext) {
        let dir = project("palette-files");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.simulate_keystrokes("ctrl-p");
        assert!(palette_open(&workspace, cx));
        cx.simulate_input("main");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(!palette_open(&workspace, cx));
        assert_eq!(open_editors(&workspace, cx), ["main.c"]);
        assert_eq!(focused(&workspace, cx), "editor");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn tab_walks_the_palette_results(cx: &mut TestAppContext) {
        let dir = project("palette-tab");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.simulate_keystrokes("ctrl-p");
        let selected = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                let w = workspace.read(cx);
                w.palette.as_ref().and_then(|(p, _, _)| p.read(cx).selected(cx))
            })
        };
        assert_eq!(selected(cx), Some(0));
        cx.simulate_keystrokes("tab");
        assert_eq!(selected(cx), Some(1), "tab goes to the next result");
        cx.simulate_keystrokes("shift-tab");
        assert_eq!(selected(cx), Some(0), "shift-tab goes back");
        assert!(palette_open(&workspace, cx), "and the palette stays open");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn tab_in_the_terminal_goes_to_the_shell(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-`");
        cx.run_until_parked();
        cx.simulate_keystrokes("tab shift-tab");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "terminal", "tab does not move the focus away");
        let written = cx.update(|_, cx| workspace.read(cx).terminal.read(cx).written.borrow().clone());
        assert_eq!(written, b"\t\x1b[Z", "for the shell's completion");
    }

    #[gpui_kit::test]
    fn alt_t_types_cd_at_the_prompt_only(cx: &mut TestAppContext) {
        let dir = project("alt-t");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        let written = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                let w = workspace.read(cx);
                let t = w.terminal.read(cx);
                let bytes = std::mem::take(&mut *t.written.borrow_mut());
                String::from_utf8(bytes).unwrap()
            })
        };
        cx.simulate_keystrokes("alt-t");
        cx.run_until_parked();
        assert_eq!(written(cx), format!("\x05\x15 cd '{}'\r", dir.join("src").display()));
        assert_eq!(focused(&workspace, cx), "terminal");

        // A full-screen program (vim, less...) has the terminal: no cd typed
        // into it, a word in the status bar instead.
        cx.update(|_, cx| workspace.read(cx).terminal.read(cx).feed(b"\x1b[?1049h"));
        cx.simulate_keystrokes("ctrl-1 alt-t");
        cx.run_until_parked();
        assert_eq!(written(cx), "");
        assert!(cx.update(|_, cx| workspace.read(cx).notice.is_some()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn palette_commands_reach_the_editor_and_ctrl_g_goes_to_a_line(cx: &mut TestAppContext) {
        let dir = project("palette-commands");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx))
        });
        let editor = cx.update(|_, cx| workspace.read(cx).active_editor.clone().unwrap());
        let text = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| editor.read(cx).state.read(cx).value().to_string())
        };

        // A command run from the palette acts on the editor that had focus.
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.simulate_input("commenter");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(text(cx), "// int main(void)\n{\n}\n");

        // ctrl-g 3: the cursor goes to line 3.
        cx.simulate_keystrokes("ctrl-g");
        cx.simulate_input("3");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| editor.read(cx).cursor(cx)), (3, 1));

        // Escape closes the palette and gives the focus back.
        cx.simulate_keystrokes("ctrl-p");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!palette_open(&workspace, cx));
        assert_eq!(focused(&workspace, cx), "editor");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_palette_shows_shortcuts_of_editor_commands_too(cx: &mut TestAppContext) {
        let (_workspace, cx) = open(cx);
        let found = |action: Box<dyn gpui_kit::Action>, cx: &mut VisualTestContext| {
            cx.update(|window, _| crate::palette::shortcut_for(action.as_ref(), window).is_some())
        };
        // Bound everywhere.
        assert!(found(Box::new(super::OpenFileFinder), cx));
        assert!(found(Box::new(super::TerminalToFileFolder), cx));
        // Bound only in the editor (the palette has the focus when it looks).
        assert!(found(Box::new(crate::editor_panel::ToggleComment), cx));
        assert!(found(Box::new(crate::editor_panel::MoveLineDown), cx));
        assert!(found(Box::new(crate::editor_panel::DuplicateLine), cx));
    }

    #[gpui_kit::test]
    fn keymap_toml_adds_and_disables_shortcuts(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        let user = crate::config::parse_keymap(
            "[global]\n\"ctrl-k ctrl-o\" = \"feather::OpenFileFinder\"\n\"ctrl-p\" = \"\"\n",
        )
        .unwrap();
        cx.update(|_, cx| crate::config::apply_keymap(&user, cx)).unwrap();

        // The default ctrl-p is disabled...
        cx.simulate_keystrokes("ctrl-p");
        assert!(!palette_open(&workspace, cx));
        // ...and the new chord opens the file finder.
        cx.simulate_keystrokes("ctrl-k ctrl-o");
        assert!(palette_open(&workspace, cx));
        cx.simulate_keystrokes("escape");

        // A reload replaces the user's bindings: ctrl-p is back.
        cx.update(|_, cx| crate::config::apply_keymap(&[], cx)).unwrap();
        cx.simulate_keystrokes("ctrl-p");
        assert!(palette_open(&workspace, cx));
        // An unknown action is reported, not applied.
        let bad = crate::config::parse_keymap("[global]\n\"ctrl-u\" = \"feather::Nope\"\n").unwrap();
        let err = cx.update(|_, cx| crate::config::apply_keymap(&bad, cx)).unwrap_err();
        assert!(err.contains("feather::Nope"), "{err}");
    }

    #[gpui_kit::test]
    fn zoom_changes_the_code_only_and_goes_back_exactly(cx: &mut TestAppContext) {
        let (_workspace, cx) = open(cx);
        // (zoom, editor size, terminal size, interface size)
        let sizes = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                let s = cx.global::<crate::config::Settings>();
                let theme = gpui_kit::component::Theme::global(cx);
                (s.ui.zoom, f32::from(theme.mono_font_size), s.terminal_font_size(), f32::from(theme.font_size))
            })
        };
        let start = sizes(cx);
        assert_eq!(start.0, 0);
        cx.simulate_keystrokes("ctrl-= ctrl-= ctrl-=");
        let zoomed = sizes(cx);
        assert_eq!((zoomed.0, zoomed.1), (3, start.1 + 3.), "the code grows");
        assert_eq!((zoomed.2, zoomed.3), (start.2, start.3), "terminal and interface do not");
        // Back down, step by step: exactly where it started, nothing drifts.
        cx.simulate_keystrokes("ctrl-- ctrl-- ctrl--");
        assert_eq!(sizes(cx), start);
        cx.simulate_keystrokes("ctrl-= ctrl-= ctrl-0");
        assert_eq!(sizes(cx), start, "ctrl-0 resets everything");
    }

    #[gpui_kit::test]
    fn ctrl_comma_opens_the_settings_page_once(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-,");
        cx.run_until_parked();
        let page = cx.update(|_, cx| workspace.read(cx).settings_page.clone()).expect("settings page");
        // Again: the same page is shown, not a second one.
        cx.simulate_keystrokes("ctrl-1 ctrl-,");
        cx.run_until_parked();
        let again = cx.update(|_, cx| workspace.read(cx).settings_page.clone()).unwrap();
        assert_eq!(page.entity_id(), again.entity_id());
        // A change from the page lands in the settings (kept in memory in tests).
        cx.update(|_, cx| crate::config::set_setting(&["editor", "font_size"], toml_edit::value(17.0), cx)).unwrap();
        assert_eq!(cx.update(|_, cx| cx.global::<crate::config::Settings>().editor.font_size), 17.);
    }

    #[gpui_kit::test]
    fn the_shortcuts_page_records_new_keys_and_resets_them(cx: &mut TestAppContext) {
        let dir = project("rebind");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx))
        });
        let editor = cx.update(|_, cx| workspace.read(cx).active_editor.clone().unwrap());
        let text = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| editor.read(cx).state.read(cx).value().to_string())
        };
        let original = "int main(void)\n{\n}\n";
        let toggle = "editor::ToggleComment";

        // "Modifier" on Commenter, then ctrl-shift-c: recorded, nothing else happens.
        cx.simulate_keystrokes("ctrl-,");
        cx.run_until_parked();
        let page = cx.update(|_, cx| workspace.read(cx).settings_page.clone()).unwrap();
        cx.update(|_, cx| page.update(cx, |p, cx| p.start_recording(toggle.into(), "editor", cx)));
        cx.simulate_keystrokes("ctrl-shift-c");
        cx.run_until_parked();
        let keys = cx.update(|_, cx| crate::config::current_keys(toggle, "editor", cx));
        assert_eq!(keys.as_deref(), Some("ctrl-shift-c"));
        assert_eq!(text(cx), original);

        // In the editor: the new keys comment, the old ctrl-/ does nothing.
        cx.simulate_keystrokes("ctrl-1");
        cx.update(|_, cx| editor.read(cx).state.clone().update(cx, |s, cx| s.set_selected_range(0..0, cx)));
        cx.simulate_keystrokes("ctrl-/");
        assert_eq!(text(cx), original, "the old shortcut is disabled");
        cx.simulate_keystrokes("ctrl-shift-c");
        assert_eq!(text(cx), "// int main(void)\n{\n}\n");

        // "Défaut": ctrl-/ again.
        cx.update(|_, cx| crate::config::reset_binding(toggle, "editor", cx)).unwrap();
        cx.simulate_keystrokes("ctrl-/");
        assert_eq!(text(cx), original);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_theme_is_picked_by_name_and_an_unknown_one_is_reported(cx: &mut TestAppContext) {
        let (_workspace, cx) = open(cx);
        let background = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| gpui_kit::component::Theme::global(cx).background)
        };
        let dark = background(cx);
        cx.update(|_, cx| crate::config::set_setting(&["theme"], toml_edit::value("Verdant"), cx)).unwrap();
        let verdant: gpui_kit::Hsla = gpui_kit::rgb(0x1b1720).into();
        assert_eq!(background(cx), verdant, "Verdant's background");
        // An unknown name: reported, and dark instead.
        cx.update(|_, cx| crate::config::set_setting(&["theme"], toml_edit::value("Nope"), cx)).unwrap();
        assert_eq!(background(cx), dark);
        let error = cx.update(|_, cx| cx.global::<crate::config::ConfigErrors>().settings.clone());
        assert!(error.unwrap_or_default().contains("Nope"));
    }

    fn previews(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, bool)> {
        cx.update(|_, cx| {
            let w = workspace.read(cx);
            w.open_editors(cx)
                .iter()
                .map(|e| {
                    let e = e.read(cx);
                    let name = e.path().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
                    (name.unwrap_or_default(), e.is_preview())
                })
                .collect()
        })
    }

    #[gpui_kit::test]
    fn preview_mode_replaces_the_preview_and_pins_on_open_or_edit(cx: &mut TestAppContext) {
        let dir = project("preview");
        std::fs::write(dir.join("src/other.c"), "int x;\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        let open_as = |file: &str, preview: bool, cx: &mut VisualTestContext| {
            let path = dir.join(file);
            cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file_as(path, preview, window, cx)));
        };

        // Normal mode: a preview request opens for good.
        open_as("Makefile", true, cx);
        assert_eq!(previews(&workspace, cx), [("Makefile".into(), false)]);

        cx.update(|_, cx| crate::config::set_setting(&["tabs", "mode"], toml_edit::value("preview"), cx)).unwrap();
        open_as("src/main.c", true, cx);
        open_as("src/other.c", true, cx);
        assert_eq!(
            previews(&workspace, cx),
            [("Makefile".into(), false), ("other.c".into(), true)],
            "the second preview replaced the first"
        );
        // Opening it for good (double click, enter) pins it.
        open_as("src/other.c", false, cx);
        assert_eq!(previews(&workspace, cx)[1], ("other.c".into(), false));
        // Editing a preview pins it too.
        open_as("src/main.c", true, cx);
        let main = cx.update(|_, cx| workspace.read(cx).active_editor.clone().unwrap());
        cx.update(|window, cx| main.read(cx).state.clone().update(cx, |s, cx| s.insert("x", window, cx)));
        cx.run_until_parked();
        assert!(!cx.update(|_, cx| main.read(cx).is_preview()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_tab_cycles_files_and_collapsed_mode_shows_the_strip(cx: &mut TestAppContext) {
        let dir = project("cycle");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| {
                w.open_file(dir.join("src/main.c"), window, cx);
                w.open_file(dir.join("Makefile"), window, cx);
            })
        });
        // The editor that has the focus.
        let active = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let w = workspace.read(cx);
                let e = w.open_editors(cx).into_iter().find(|e| e.focus_handle(cx).contains_focused(window, cx)).unwrap();
                e.read(cx).path().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap()
            })
        };
        assert_eq!(active(cx), "Makefile");
        cx.simulate_keystrokes("ctrl-tab");
        cx.run_until_parked();
        assert_eq!(active(cx), "main.c", "wraps around to the first file");
        cx.simulate_keystrokes("ctrl-shift-tab");
        cx.run_until_parked();
        assert_eq!(active(cx), "Makefile");

        cx.update(|_, cx| crate::config::set_setting(&["tabs", "mode"], toml_edit::value("collapsed"), cx)).unwrap();
        assert!(cx.update(|_, cx| workspace.read(cx).tab_mode.get() == crate::config::TabMode::Collapsed));
        cx.simulate_keystrokes("ctrl-tab");
        let flashing = cx.update(|_, cx| workspace.read(cx).strip_flash_until.is_some());
        assert!(flashing, "switching files shows the strip for a moment");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn compact_mode_names_a_sliver_on_hover_and_opens_it_on_click(cx: &mut TestAppContext) {
        let dir = project("compact");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|_, cx| crate::config::set_setting(&["tabs", "mode"], toml_edit::value("compact"), cx)).unwrap();
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| {
                w.open_file(dir.join("src/main.c"), window, cx);
                w.open_file(dir.join("Makefile"), window, cx);
            })
        });
        cx.run_until_parked();
        assert!(cx.update(|_, cx| workspace.read(cx).tab_mode.get() == crate::config::TabMode::Compact));

        // main.c is a sliver, Makefile (active) is a full tab.
        let sliver = cx.debug_bounds("compact-tab-0").expect("the inactive file is a sliver");
        assert!(sliver.size.width < px(20.), "a sliver is thin: {:?}", sliver.size);
        assert!(cx.debug_bounds("compact-tab-1").is_none(), "the active file is not a sliver");
        assert!(cx.debug_bounds("compact-label").is_none(), "no name shown before hovering");

        cx.simulate_mouse_move(sliver.center(), None, Modifiers::none());
        cx.run_until_parked();
        let label = cx.debug_bounds("compact-label").expect("hovering a sliver shows its name");
        assert_eq!(label.origin, sliver.origin, "the name starts at the sliver");
        assert!(label.size.width > sliver.size.width);

        cx.simulate_click(sliver.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("compact-tab-0").is_none(), "the clicked file is now the full tab");
        assert!(cx.debug_bounds("compact-tab-1").is_some(), "the other one became a sliver");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The file names of each code area, left to right then top to bottom.
    fn areas(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<Vec<String>> {
        cx.update(|_, cx| {
            let w = workspace.read(cx);
            w.center_groups(cx)
                .into_iter()
                .map(|(_, panels)| {
                    panels
                        .iter()
                        .filter_map(|id| w.editors.iter().find(|e| PanelId::from(e.entity_id()) == *id))
                        .map(|e| {
                            e.read(cx).path().and_then(|p| p.file_name()).map_or("<untitled>".into(), |n| n.to_string_lossy().into_owned())
                        })
                        .collect()
                })
                .collect()
        })
    }

    /// The file of the focused editor.
    fn focused_file(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
        cx.update(|window, cx| {
            let w = workspace.read(cx);
            let e = w.editors.iter().find(|e| e.focus_handle(cx).contains_focused(window, cx))?;
            e.read(cx).path().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned())
        })
    }

    #[gpui_kit::test]
    fn split_opens_a_file_beside_and_ctrl_digits_move_between_areas(cx: &mut TestAppContext) {
        let dir = project("split");
        std::fs::write(dir.join("src/util.c"), "int util;\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        cx.run_until_parked();

        // ctrl-\: pick a file, it opens in a new area on the right.
        cx.simulate_keystrokes("ctrl-\\");
        assert!(palette_open(&workspace, cx));
        cx.simulate_input("Makefile");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(areas(&workspace, cx), [vec!["main.c"], vec!["Makefile"]]);
        assert_eq!(focused_file(&workspace, cx).as_deref(), Some("Makefile"));

        cx.simulate_keystrokes("ctrl-1");
        assert_eq!(focused_file(&workspace, cx).as_deref(), Some("main.c"));
        cx.simulate_keystrokes("ctrl-2");
        assert_eq!(focused_file(&workspace, cx).as_deref(), Some("Makefile"));

        // A file opened normally goes into the current area.
        cx.simulate_keystrokes("ctrl-p");
        cx.simulate_input("util");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(areas(&workspace, cx), [vec!["main.c"], vec!["Makefile", "util.c"]]);

        // ctrl-tab stays within the area.
        cx.simulate_keystrokes("ctrl-tab");
        cx.run_until_parked();
        assert_eq!(focused_file(&workspace, cx).as_deref(), Some("Makefile"));
        cx.simulate_keystrokes("ctrl-tab");
        cx.run_until_parked();
        assert_eq!(focused_file(&workspace, cx).as_deref(), Some("util.c"));

        // ctrl-3, one past the last area: the finder, to make it.
        cx.simulate_keystrokes("ctrl-3");
        assert!(palette_open(&workspace, cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!palette_open(&workspace, cx));

        // Closing an area's last file closes the area.
        cx.simulate_keystrokes("ctrl-1 ctrl-w");
        cx.run_until_parked();
        assert_eq!(areas(&workspace, cx), [vec!["Makefile", "util.c"]]);
        assert!(focused_file(&workspace, cx).is_some(), "the focus stays in the code");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_shift_backslash_opens_below_and_an_open_file_moves_there(cx: &mut TestAppContext) {
        let dir = project("split-below");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| {
                w.open_file(dir.join("src/main.c"), window, cx);
                w.open_file(dir.join("Makefile"), window, cx);
            })
        });
        cx.run_until_parked();
        assert_eq!(areas(&workspace, cx), [vec!["main.c", "Makefile"]]);

        // main.c is already open: it moves into the new area below.
        cx.simulate_keystrokes("ctrl-shift-\\");
        cx.simulate_input("main");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(areas(&workspace, cx), [vec!["Makefile"], vec!["main.c"]]);
        let vertical = cx.update(|_, cx| {
            let dock = workspace.read(cx).dock.read(cx);
            let mut axes = Vec::new();
            dock.layout(DockPlacement::Center).unwrap().root().walk(&mut |node| {
                if let PaneRef::Split { axis, children, .. } = node.kind() {
                    axes.push((axis, children.len()));
                }
            });
            axes.iter().any(|(axis, n)| *axis == gpui_kit::Axis::Vertical && *n == 2)
        });
        assert!(vertical, "one above the other");

        // A file alone in its area is not split from itself.
        cx.simulate_keystrokes("ctrl-shift-\\");
        cx.simulate_input("main");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(areas(&workspace, cx), [vec!["Makefile"], vec!["main.c"]]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn with_a_preset_changed_settings_go_into_the_preset(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(crate::config::ActivePreset(Some("speed".into())));
            init(cx);
        });
        let (_workspace, cx) = cx.add_window_view(|window, cx| Workspace::new(None, false, window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-=");
        cx.run_until_parked();
        let (zoom, preset, base) = cx.update(|_, cx| {
            (
                cx.global::<crate::config::Settings>().ui.zoom,
                cx.try_global::<crate::config::PresetText>().map(|t| t.0.clone()),
                cx.try_global::<crate::config::SettingsText>().map(|t| t.0.clone()),
            )
        });
        assert_eq!(zoom, 1);
        assert!(preset.is_some_and(|t| t.contains("zoom = 1")), "written into the preset");
        assert!(base.is_none(), "settings.toml untouched");
    }

    #[gpui_kit::test]
    fn the_palette_creates_a_preset_and_opens_it(cx: &mut TestAppContext) {
        let dir = project("presets");
        let config_dir = dir.join("config");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|_, cx| cx.set_global(crate::config::ConfigDir(Some(config_dir.clone()))));

        // A name that cannot be an option: refused, said in the status bar.
        cx.dispatch_action(super::CreatePreset);
        assert!(palette_open(&workspace, cx));
        cx.simulate_input("Speed");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let notice = cx.update(|_, cx| workspace.read(cx).notice.as_ref().map(|(n, _)| n.to_string()));
        assert!(notice.is_some_and(|n| n.contains("minuscules")));

        cx.dispatch_action(super::CreatePreset);
        cx.simulate_input("speed");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let file = config_dir.join("presets/speed.toml");
        assert!(std::fs::read_to_string(&file).unwrap().contains("feather --speed"));
        assert_eq!(focused_file(&workspace, cx).as_deref(), Some("speed.toml"), "opened to edit");

        // "Ouvrir un preset" lists it.
        cx.dispatch_action(super::OpenPreset);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(!palette_open(&workspace, cx));
        assert_eq!(focused_file(&workspace, cx).as_deref(), Some("speed.toml"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_session_puts_back_the_areas_the_files_and_the_cursor(cx: &mut TestAppContext) {
        let dir = project("session");
        std::fs::write(dir.join("src/util.c"), "int a;\nint b;\nint c;\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| {
                w.session_key = Some(dir.canonicalize().unwrap());
                w.open_file(dir.join("src/main.c"), window, cx);
                w.open_file_in(dir.join("Makefile"), false, Some(gpui_kit::base::Placement::Right), window, cx);
                w.open_file(dir.join("src/util.c"), window, cx);
                let util = w.editor_of_path(&dir.join("src/util.c"), cx).unwrap();
                util.update(cx, |e, cx| e.go_to_line(3, window, cx));
            })
        });
        cx.run_until_parked();
        assert_eq!(areas(&workspace, cx), [vec!["main.c"], vec!["Makefile", "util.c"]]);
        let saved = cx.update(|_, cx| workspace.read(cx).session(cx)).unwrap();
        assert_eq!(saved.active, Some(dir.join("src/util.c").canonicalize().unwrap()));

        let close_all = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                workspace.update(cx, |w, cx| {
                    for editor in w.editors.clone() {
                        w.dock.update(cx, |d, cx| d.remove_panel(editor, window, cx));
                    }
                })
            });
            cx.run_until_parked();
        };
        close_all(cx);
        assert_eq!(areas(&workspace, cx), [vec!["<untitled>"]], "only the welcome screen's editor");

        cx.update(|window, cx| workspace.update(cx, |w, cx| w.restore(saved.clone(), window, cx)));
        cx.run_until_parked();
        assert_eq!(areas(&workspace, cx), [vec!["main.c"], vec!["Makefile", "util.c"]]);
        assert_eq!(focused_file(&workspace, cx).as_deref(), Some("util.c"));
        let line = cx.update(|_, cx| {
            let w = workspace.read(cx);
            w.editor_of_path(&dir.join("src/util.c"), cx).unwrap().read(cx).cursor(cx).0
        });
        assert_eq!(line, 3);
        assert_eq!(cx.update(|_, cx| workspace.read(cx).session(cx)).unwrap(), saved, "same session again");

        // A file deleted since is left out, and its area with it.
        close_all(cx);
        std::fs::remove_file(dir.join("Makefile")).unwrap();
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.restore(saved.clone(), window, cx)));
        cx.run_until_parked();
        assert_eq!(areas(&workspace, cx), [vec!["main.c"], vec!["util.c"]]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A fake clangd: underlines each line with "oops", completes with two
    /// names. Speaks the protocol on its standard input and output.
    const FAKE_SERVER: &str = r#"#!/usr/bin/env python3
import json, sys
def read():
    length = None
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        line = line.strip()
        if not line:
            break
        if line.lower().startswith(b"content-length:"):
            length = int(line.split(b":")[1])
    return json.loads(sys.stdin.buffer.read(length))
def send(message):
    body = json.dumps(message).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()
docs = {}
while True:
    m = read()
    if m is None:
        break
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {"positionEncoding": "utf-32",
            "completionProvider": {}, "hoverProvider": True, "definitionProvider": True,
            "renameProvider": True, "documentFormattingProvider": True}}})
    elif method in ("textDocument/didOpen", "textDocument/didChange"):
        params = m["params"]
        text = params["textDocument"].get("text") or params["contentChanges"][0]["text"]
        docs[params["textDocument"]["uri"]] = text
        diagnostics = [{"range": {"start": {"line": i, "character": 1}, "end": {"line": i, "character": 5}},
            "message": "oops here", "severity": 1} for i, l in enumerate(text.split("\n")) if "oops" in l]
        send({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
            "params": {"uri": params["textDocument"]["uri"], "diagnostics": diagnostics}})
    elif method == "textDocument/completion":
        # As strict as clangd: a position its copy of the text does not
        # have is an error, and a completion "triggered" by anything but
        # its trigger characters, or not after a name, gets nothing.
        params = m["params"]
        pos = params["position"]
        lines = docs.get(params["textDocument"]["uri"], "").split("\n")
        line = lines[pos["line"]] if pos["line"] < len(lines) else ""
        context = params.get("context") or {}
        if pos["character"] > len(line):
            send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32602, "message": "invalid position"}})
        elif context.get("triggerKind") == 2 and context.get("triggerCharacter") not in (".",):
            send({"jsonrpc": "2.0", "id": m["id"], "result": []})
        elif pos["character"] == 0 or not (line[pos["character"] - 1].isalnum() or line[pos["character"] - 1] == "_"):
            send({"jsonrpc": "2.0", "id": m["id"], "result": []})
        else:
            send({"jsonrpc": "2.0", "id": m["id"], "result": [{"label": "ft_strlen"}, {"label": "ft_strdup"}]})
    elif method == "textDocument/rename":
        import os, re
        params = m["params"]
        uri, pos = params["textDocument"]["uri"], params["position"]
        line = docs.get(uri, "").split("\n")[pos["line"]]
        s = e = pos["character"]
        while s > 0 and (line[s - 1].isalnum() or line[s - 1] == "_"):
            s -= 1
        while e < len(line) and (line[e].isalnum() or line[e] == "_"):
            e += 1
        word, changes = line[s:e], {}
        folder = os.path.dirname(uri[len("file://"):])
        for name in sorted(os.listdir(folder)):
            if not name.endswith(".c"):
                continue
            u = "file://" + os.path.join(folder, name)
            text = docs.get(u) or open(os.path.join(folder, name)).read()
            edits = [{"range": {"start": {"line": i, "character": w.start()}, "end": {"line": i, "character": w.end()}},
                "newText": params["newName"]} for i, l in enumerate(text.split("\n")) for w in re.finditer(r"\b%s\b" % re.escape(word), l)]
            if edits:
                changes[u] = edits
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"changes": changes}})
    elif method == "textDocument/formatting":
        lines = docs.get(m["params"]["textDocument"]["uri"], "").split("\n")
        whole = {"start": {"line": 0, "character": 0}, "end": {"line": len(lines) - 1, "character": len(lines[-1])}}
        send({"jsonrpc": "2.0", "id": m["id"], "result": [{"range": whole, "newText": "\n".join(l.rstrip() for l in lines)}]})
    elif method == "exit":
        break
    elif "id" in m:
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

    /// Runs the app until `done`, letting real threads (a server) answer.
    fn wait_until(cx: &mut VisualTestContext, done: impl FnMut(&mut VisualTestContext) -> bool) {
        wait_until_for(cx, 500, done)
    }

    /// `wait_until` with room for `tries` × 10 ms: a test that starts a
    /// program waits longer (the first run after a build starts cold).
    fn wait_until_for(cx: &mut VisualTestContext, tries: usize, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
        for _ in 0..tries {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("timed out");
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn a_language_server_underlines_errors_and_completes(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = project("lsp");
        let servers = dir.join("servers");
        std::fs::create_dir_all(servers.join("bin")).unwrap();
        let fake = servers.join("bin/clangd");
        std::fs::write(&fake, FAKE_SERVER).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("src/main.c"), "int main(void)\n{\n\toops;\n}\n").unwrap();

        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.executor().allow_parking();
        cx.update(|_, cx| cx.set_global(crate::lsp::ServersDir(servers.clone())));
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        let state = cx.update(|_, cx| {
            let w = workspace.read(cx);
            w.editor_of_path(&dir.join("src/main.c"), cx).unwrap().read(cx).state.clone()
        });
        let errors = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                use gpui_kit::component::input::RopeExt as _;
                let s = state.read(cx);
                // Entries hold byte ranges: their lines, from 0.
                s.diagnostics().map(|d| d.iter().map(|e| s.text().offset_to_position(e.range.start).line).collect::<Vec<_>>())
            })
            .unwrap_or_default()
        };
        // The server underlines line 3 (2 from 0).
        wait_until(cx, |cx| !errors(cx).is_empty());
        assert_eq!(errors(cx), [2]);

        // Fixed: once the text is sent (150 ms after typing), the error goes.
        cx.update(|window, cx| {
            state.update(cx, |s, cx| s.set_value("int main(void)\n{\n\treturn (0);\n}\n", window, cx))
        });
        wait_until(cx, |cx| {
            cx.executor().advance_clock(std::time::Duration::from_millis(200));
            errors(cx).is_empty()
        });

        // Completion while typing, the way the editor asks it: right after
        // the keystroke (before the text would be sent 150 ms later), the
        // word typed so far as "trigger character", the caret after it.
        let provider = cx.update(|_, cx| state.read(cx).lsp().completion_provider.clone()).unwrap();
        let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot = answer.clone();
        cx.update(|window, cx| {
            let typed = "int main(void)\n{\n\treturn (0);\n\tft\n}\n";
            state.update(cx, |s, cx| s.set_value(typed, window, cx));
            let text = state.read(cx).text().clone();
            let context = lsp_types::CompletionContext {
                trigger_kind: lsp_types::CompletionTriggerKind::TRIGGER_CHARACTER,
                trigger_character: Some("ft".into()),
            };
            let caret = typed.find("ft\n").unwrap() + 2;
            let task = provider.completions(&text, caret, context, window, cx);
            cx.spawn(async move |_| *slot.borrow_mut() = Some(task.await)).detach();
        });
        wait_until(cx, |_| answer.borrow().is_some());
        let labels: Vec<String> = match answer.borrow_mut().take().unwrap().unwrap() {
            lsp_types::CompletionResponse::Array(items) => items.into_iter().map(|i| i.label).collect(),
            lsp_types::CompletionResponse::List(list) => list.items.into_iter().map(|i| i.label).collect(),
        };
        assert_eq!(labels, ["ft_strlen", "ft_strdup"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn snippets_are_in_the_completion_menu_and_unfold_when_taken(cx: &mut TestAppContext) {
        let dir = project("snippet-menu");
        std::fs::write(dir.join("src/main.c"), "ma").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        let editor = cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.join("src/main.c"), cx).unwrap());
        let state = cx.update(|_, cx| editor.read(cx).state.clone());
        let provider = cx.update(|_, cx| state.read(cx).lsp().completion_provider.clone()).expect("snippets without a server");
        let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot = answer.clone();
        cx.update(|window, cx| {
            let text = state.read(cx).text().clone();
            let context = lsp_types::CompletionContext { trigger_kind: lsp_types::CompletionTriggerKind::INVOKED, trigger_character: None };
            let task = provider.completions(&text, 2, context, window, cx);
            cx.spawn(async move |_| *slot.borrow_mut() = Some(task.await)).detach();
        });
        wait_until(cx, |_| answer.borrow().is_some());
        let items = match answer.borrow_mut().take().unwrap().unwrap() {
            lsp_types::CompletionResponse::Array(items) => items,
            lsp_types::CompletionResponse::List(list) => list.items,
        };
        let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["main", "mainv"], "the C snippets starting with ma");
        // Taken from the menu: the whole function, the cursor inside.
        cx.update(|window, cx| state.update(cx, |s, cx| s.insert_completion(&items[0], 0..2, window, cx)));
        cx.run_until_parked();
        let text = cx.update(|_, cx| state.read(cx).value().to_string());
        assert!(text.starts_with("int\tmain(int argc, char **argv)\n{"), "{text:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// With the real clangd (its path in FEATHER_REAL_CLANGD), completion
    /// while typing a name: `cargo test real_clangd -- --ignored`.
    #[cfg(unix)]
    #[gpui_kit::test]
    #[ignore]
    fn real_clangd_completes_while_typing(cx: &mut TestAppContext) {
        let Some(clangd) = std::env::var_os("FEATHER_REAL_CLANGD") else { return };
        let dir = project("real-clangd");
        let servers = dir.join("servers");
        std::fs::create_dir_all(servers.join("bin")).unwrap();
        std::os::unix::fs::symlink(clangd, servers.join("bin/clangd")).unwrap();
        std::fs::create_dir_all(dir.join("includes")).unwrap();
        std::fs::write(dir.join("includes/ft.h"), "int\tft_strlen(const char *s);\n").unwrap();
        std::fs::write(dir.join("src/main.c"), "#include \"ft.h\"\n\nint\tmain(void)\n{\n\treturn (0);\n}\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.executor().allow_parking();
        cx.update(|_, cx| cx.set_global(crate::lsp::ServersDir(servers.clone())));
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        let state = cx.update(|_, cx| {
            workspace.read(cx).editor_of_path(&dir.join("src/main.c"), cx).unwrap().read(cx).state.clone()
        });
        // Started once diagnostics (none here) or a while has passed.
        for _ in 0..100 {
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot = answer.clone();
        cx.update(|window, cx| {
            let typed = "#include \"ft.h\"\n\nint\tmain(void)\n{\n\tft_str\n\treturn (0);\n}\n";
            state.update(cx, |s, cx| s.set_value(typed, window, cx));
            let provider = state.read(cx).lsp().completion_provider.clone().unwrap();
            let text = state.read(cx).text().clone();
            let context = lsp_types::CompletionContext {
                trigger_kind: lsp_types::CompletionTriggerKind::TRIGGER_CHARACTER,
                trigger_character: Some("ft_str".into()),
            };
            let caret = typed.find("ft_str\n").unwrap() + 6;
            let task = provider.completions(&text, caret, context, window, cx);
            cx.spawn(async move |_| *slot.borrow_mut() = Some(task.await)).detach();
        });
        wait_until(cx, |_| answer.borrow().is_some());
        let labels: Vec<String> = match answer.borrow_mut().take().unwrap().unwrap() {
            lsp_types::CompletionResponse::Array(items) => items.into_iter().map(|i| i.label).collect(),
            lsp_types::CompletionResponse::List(list) => list.items.into_iter().map(|i| i.label).collect(),
        };
        eprintln!("clangd proposes: {labels:?}");
        assert!(labels.iter().any(|l| l == "ft_strlen"), "the name itself, nothing in front: {labels:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// With the real basedpyright (FEATHER_REAL_BASEDPYRIGHT): only real
    /// errors, not its pickiest checks (an unused write() result):
    /// `cargo test real_basedpyright -- --ignored`.
    #[cfg(unix)]
    #[gpui_kit::test]
    #[ignore]
    fn real_basedpyright_reports_real_errors_only(cx: &mut TestAppContext) {
        let Some(server) = std::env::var_os("FEATHER_REAL_BASEDPYRIGHT") else { return };
        let dir = project("real-basedpyright");
        let servers = dir.join("servers");
        std::fs::create_dir_all(servers.join("bin")).unwrap();
        std::os::unix::fs::symlink(server, servers.join("bin/basedpyright-langserver")).unwrap();
        let code = "def save(path: str) -> None:\n    with open(path, 'w') as f:\n        f.write('maze')\n\n\ncount: int = 'three'\n";
        std::fs::write(dir.join("src/maze.py"), code).unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.executor().allow_parking();
        cx.update(|_, cx| cx.set_global(crate::lsp::ServersDir(servers.clone())));
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/maze.py"), window, cx)));
        let editor = cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.join("src/maze.py"), cx).unwrap());
        let problems = |cx: &mut VisualTestContext| cx.update(|_, cx| editor.read(cx).problems(cx));
        for _ in 0..400 {
            cx.run_until_parked();
            if !problems(cx).is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        // A little longer, in case more come.
        for _ in 0..40 {
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let lines: Vec<usize> = problems(cx).iter().map(|p| p.line).collect();
        eprintln!("basedpyright: {:?}", problems(cx));
        assert_eq!(lines, [5], "the str given to an int, nothing about write()");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    /// A project whose clangd is the fake server; `files` written in src/.
    fn with_fake_server<'a>(name: &str, files: &[(&str, &str)], cx: &'a mut TestAppContext) -> (std::path::PathBuf, Entity<Workspace>, &'a mut VisualTestContext) {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = project(name).canonicalize().unwrap();
        let servers = dir.join("servers");
        std::fs::create_dir_all(servers.join("bin")).unwrap();
        let fake = servers.join("bin/clangd");
        std::fs::write(&fake, FAKE_SERVER).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        for (file, text) in files {
            std::fs::write(dir.join("src").join(file), text).unwrap();
        }
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.executor().allow_parking();
        cx.update(|_, cx| cx.set_global(crate::lsp::ServersDir(servers.clone())));
        (dir, workspace, cx)
    }

    #[gpui_kit::test]
    fn f2_renames_in_open_and_closed_files(cx: &mut TestAppContext) {
        // "oops" makes the server answer: then it is ready.
        let (dir, workspace, cx) = with_fake_server(
            "lsp-rename",
            &[("main.c", "// oops\nint count;\nint main(void)\n{\n\treturn (count);\n}\n"), ("other.c", "extern int count;\n")],
            cx,
        );
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        let editor = cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.join("src/main.c"), cx).unwrap());
        let state = cx.update(|_, cx| editor.read(cx).state.clone());
        wait_until_for(cx, 2000, |cx| cx.update(|_, cx| state.read(cx).diagnostics().is_some_and(|d| !d.is_empty())));
        let at = "// oops\nint ".len();
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.rename_symbol(editor.clone(), "count".into(), at, "total".into(), window, cx)));
        wait_until_for(cx, 2000, |cx| cx.update(|_, cx| state.read(cx).value().matches("total").count() == 2));
        assert_eq!(std::fs::read_to_string(dir.join("src/other.c")).unwrap(), "extern int total;\n", "the closed file, on disk");
        // One undo puts the open file back.
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(cx.update(|_, cx| state.read(cx).value().matches("count").count()), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn shift_alt_f_formats_but_not_a_42_file_without_its_formatter(cx: &mut TestAppContext) {
        let (dir, workspace, cx) = with_fake_server(
            "lsp-format",
            &[("main.c", "// oops\nint a;   \nint b;\t\n"), ("ft_norm.c", "/* #+#    #+# */\nint a;   \n")],
            cx,
        );
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        let state = cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.join("src/main.c"), cx).unwrap().read(cx).state.clone());
        wait_until_for(cx, 2000, |cx| cx.update(|_, cx| state.read(cx).diagnostics().is_some_and(|d| !d.is_empty())));
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.format_file(window, cx)));
        wait_until_for(cx, 2000, |cx| cx.update(|_, cx| state.read(cx).value() == "// oops\nint a;\nint b;\n"));

        // A 42 file: not clangd's style. Without c_formatter_42, it says so.
        if std::process::Command::new("c_formatter_42").arg("--help").output().is_err() {
            cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/ft_norm.c"), window, cx)));
            cx.update(|window, cx| workspace.update(cx, |w, cx| w.format_file(window, cx)));
            let notice = |cx: &mut VisualTestContext| cx.update(|_, cx| workspace.read(cx).notice.as_ref().map(|(n, _)| n.to_string()));
            wait_until(cx, |cx| notice(cx).is_some_and(|n| n.contains("c_formatter_42")));
            let text = cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.join("src/ft_norm.c"), cx).unwrap().read(cx).state.read(cx).value().to_string());
            assert!(text.contains("int a;   "), "left as it was");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn an_added_file_or_folder_leaves_the_list_but_not_the_project(cx: &mut TestAppContext) {
        let dir = project("remove-root").canonicalize().unwrap();
        let other = project("remove-root-other").canonicalize().unwrap();
        std::fs::write(other.join("notes.txt"), "x").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| {
            w.add_folder(other.join("src"), cx);
            w.add_path(other.join("notes.txt"), window, cx);
        }));
        let roots = |cx: &mut VisualTestContext| cx.update(|_, cx| workspace.read(cx).explorer.read(cx).roots().to_vec());
        assert_eq!(roots(cx).len(), 3);
        cx.update(|_, cx| workspace.read(cx).explorer.clone().update(cx, |x, cx| {
            assert!(x.remove_root(&other.join("notes.txt"), cx));
            assert!(!x.remove_root(&dir, cx), "the project stays");
        }));
        assert_eq!(roots(cx), [dir.clone(), other.join("src")]);
        assert!(other.join("notes.txt").exists(), "nothing deleted on disk");
        assert!(cx.update(|_, cx| workspace.read(cx).session(cx)).is_none_or(|s| !s.folders.contains(&other.join("notes.txt"))));
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(other).unwrap();
    }

    #[gpui_kit::test]
    fn a_file_opened_before_its_server_is_installed_gets_it_after(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = project("lsp-install");
        let servers = dir.join("servers");
        std::fs::create_dir_all(servers.join("bin")).unwrap();
        std::fs::write(dir.join("src/main.c"), "int main(void)\n{\n\toops;\n}\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.executor().allow_parking();
        cx.update(|_, cx| cx.set_global(crate::lsp::ServersDir(servers.clone())));

        // No clangd yet: the file waits, and the status bar says so.
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        let notice = cx.update(|_, cx| workspace.read(cx).notice.as_ref().map(|(n, _)| n.to_string()));
        assert!(notice.is_some_and(|n| n.contains("clangd n'est pas installé")));

        // The install ends (here, the fake server put in place by hand).
        let fake = servers.join("bin/clangd");
        std::fs::write(&fake, FAKE_SERVER).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let spec = crate::lsp::servers::spec_for("c").unwrap();
        let installed = crate::lsp::install::Installed { command: fake, version: "test".into() };
        cx.update(|_, cx| crate::lsp::finish_install(spec, Ok(installed), cx));

        let state = cx.update(|_, cx| {
            workspace.read(cx).editor_of_path(&dir.join("src/main.c"), cx).unwrap().read(cx).state.clone()
        });
        wait_until_for(cx, 2000, |cx| cx.update(|_, cx| state.read(cx).diagnostics().is_some_and(|d| d.len() == 1)));
        let status = cx.update(|_, cx| crate::lsp::install_status(cx)).unwrap();
        assert_eq!(status, ("clangd test installé".into(), false));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_editor_bubbles_go_when_the_palette_opens(cx: &mut TestAppContext) {
        let dir = project("bubbles");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        let state = cx.update(|_, cx| {
            workspace.read(cx).editor_of_path(&dir.join("src/main.c"), cx).unwrap().read(cx).state.clone()
        });
        cx.update(|_, cx| {
            state.update(cx, |s, cx| {
                s.present_diagnostic(Default::default(), cx);
                let hover = lsp_types::Hover { contents: lsp_types::HoverContents::Array(Vec::new()), range: None };
                s.present_hover(0..3, hover, cx);
            })
        });
        let shown = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| (state.read(cx).diagnostic_popover().is_some(), state.read(cx).hover_popover().is_some()))
        };
        assert_eq!(shown(cx), (true, true));
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "editor");
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.run_until_parked();
        assert!(palette_open(&workspace, cx));
        assert_eq!(shown(cx), (false, false), "not left over the palette");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn tab_takes_the_completion_and_enter_goes_to_the_next_line(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = project("lsp-tab");
        let servers = dir.join("servers");
        std::fs::create_dir_all(servers.join("bin")).unwrap();
        let fake = servers.join("bin/clangd");
        std::fs::write(&fake, FAKE_SERVER).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("src/main.c"), "int main(void)\n{\n\tft\n}\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.executor().allow_parking();
        cx.update(|_, cx| cx.set_global(crate::lsp::ServersDir(servers.clone())));
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        let state = cx.update(|_, cx| {
            workspace.read(cx).editor_of_path(&dir.join("src/main.c"), cx).unwrap().read(cx).state.clone()
        });
        let text = |cx: &mut VisualTestContext| cx.update(|_, cx| state.read(cx).text().to_string());
        let menu_open = |cx: &mut VisualTestContext| cx.update(|_, cx| state.read(cx).completion_menu_state().open);
        let caret_after = |cx: &mut VisualTestContext, line: u32, character: u32| {
            cx.update(|window, cx| {
                let position = gpui_kit::base::input::Position { line, character };
                state.update(cx, |s, cx| s.set_cursor_position(position, window, cx));
            });
        };
        // Wait for the server (it underlines nothing here: give it time).
        wait_until(cx, |cx| {
            cx.update(|_, cx| state.read(cx).lsp().completion_provider.is_some())
        });
        for _ in 0..30 {
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        caret_after(cx, 2, 3);
        cx.simulate_keystrokes("ctrl-space");
        wait_until(cx, |cx| menu_open(cx));
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        assert_eq!(text(cx), "int main(void)\n{\n\tft_strlen\n}\n", "tab took the proposal");

        cx.simulate_keystrokes("ctrl-space");
        wait_until(cx, |cx| menu_open(cx));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(!menu_open(cx));
        assert!(text(cx).starts_with("int main(void)\n{\n\tft_strlen\n"), "enter: a new line, no completion");
        assert_eq!(text(cx).matches("ft_strlen").count(), 1);

        // No menu: tab indents.
        caret_after(cx, 0, 0);
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        assert!(text(cx).starts_with("\tint main"), "{:?}", text(cx));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_file_alone_lists_only_itself_and_add_brings_a_folder(cx: &mut TestAppContext) {
        let dir = project("alone");
        let other = project("alone-added");
        std::fs::write(other.join("src/extra.c"), "int extra;\n").unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
        });
        let file = dir.join("src/main.c");
        let (workspace, cx) = cx.add_window_view(|window, cx| Workspace::new(Some(file.clone()), false, window, cx));
        cx.run_until_parked();
        let roots = |cx: &mut VisualTestContext| cx.update(|_, cx| workspace.read(cx).explorer.read(cx).roots().to_vec());
        assert_eq!(roots(cx), [file.canonicalize().unwrap()], "not the whole folder");

        cx.update(|_, cx| workspace.update(cx, |w, cx| w.add_folder(other.clone(), cx)));
        assert_eq!(roots(cx).len(), 2);
        // ctrl-p looks in both.
        cx.simulate_keystrokes("ctrl-p");
        cx.simulate_input("extra");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(focused_file(&workspace, cx).as_deref(), Some("extra.c"));
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(other).unwrap();
    }

    #[gpui_kit::test]
    fn the_error_arrows_turn_off_and_on(cx: &mut TestAppContext) {
        let (_workspace, cx) = open(cx);
        let on = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<crate::config::Settings>().editor.error_arrows);
        assert!(on(cx), "on by default");
        cx.dispatch_action(super::ToggleErrorArrows);
        assert!(!on(cx));
        cx.dispatch_action(super::ToggleErrorArrows);
        assert!(on(cx));
    }

    #[gpui_kit::test]
    fn an_extension_command_and_save_hook_work_in_the_editor(cx: &mut TestAppContext) {
        let dir = project("extension");
        let config = dir.join("config");
        std::fs::create_dir_all(config.join("extensions")).unwrap();
        std::fs::write(
            config.join("extensions/hello.lua"),
            r#"
            feather.command { id = "hello.stamp", title = "Tamponner", key = "ctrl-alt-j", run = function(ctx)
                ctx:insert("/* " .. ctx.language .. " */")
            end }
            feather.on("save", function(ctx) ctx:notify("enregistré : " .. ctx.path:match("[^/]+$")) end)
            "#,
        )
        .unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|_, cx| {
            cx.set_global(crate::config::ConfigDir(Some(config.clone())));
            crate::config::reload_extensions(cx);
        });
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        cx.run_until_parked();
        let editor = cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.join("src/main.c"), cx).unwrap());
        let text = |cx: &mut VisualTestContext| cx.update(|_, cx| editor.read(cx).state.read(cx).text().to_string());

        // Its key runs it; what it inserts lands at the cursor.
        cx.simulate_keystrokes("ctrl-alt-j");
        cx.run_until_parked();
        assert!(text(cx).starts_with("/* c */"), "{:?}", text(cx));

        // It is in the palette.
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.simulate_input("Tamponner");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(text(cx).starts_with("/* c *//* c */"), "{:?}", text(cx));

        // Saving runs its hook.
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        let notice = cx.update(|_, cx| workspace.read(cx).notice.as_ref().map(|(n, _)| n.to_string()));
        assert_eq!(notice.as_deref(), Some("enregistré : main.c"));

        // Turned off, it is gone.
        cx.update(|_, cx| crate::config::set_setting(&["extensions", "disabled"], toml_edit::value(toml_edit::Array::from_iter(["hello"])), cx)).unwrap();
        cx.run_until_parked();
        let theirs = cx.update(|_, cx| {
            cx.global::<crate::extensions::Extensions>().commands().iter().filter(|c| c.id.starts_with("hello.")).count()
        });
        assert_eq!(theirs, 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_shift_x_opens_the_extensions_tab(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-shift-x");
        cx.run_until_parked();
        let page = cx.update(|_, cx| workspace.read(cx).extensions_page.clone()).expect("opened");
        assert!(cx.update(|window, cx| page.focus_handle(cx).contains_focused(window, cx)), "in front, with the focus");
        // Its button turns an extension off, and back on.
        let enabled = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| cx.global::<crate::extensions::Extensions>().infos().find(|i| i.name == "lines42").unwrap().enabled)
        };
        assert!(enabled(cx));
        cx.update(|_, cx| crate::extensions_page::toggle("lines42", cx));
        cx.run_until_parked();
        assert!(!enabled(cx));
        cx.update(|_, cx| crate::extensions_page::toggle("lines42", cx));
        cx.run_until_parked();
        assert!(enabled(cx));
    }

    /// The pytypes command from the palette, with the real autotyping:
    /// `cargo test real_pytypes -- --ignored`.
    #[gpui_kit::test]
    #[ignore]
    fn real_pytypes_from_the_palette(cx: &mut TestAppContext) {
        if crate::lsp::servers::find_tool("autotyping").is_none() {
            return;
        }
        let dir = project("pytypes");
        let code = "def main():\n    coucou = \"coucou\"\n    tabbb = [1,4,2,7,5]\n\n    print(coucou)\n    print(tabbb)\n";
        std::fs::write(dir.join("src/main.py"), code).unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.executor().allow_parking();
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.py"), window, cx)));
        cx.run_until_parked();
        let editor = cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.join("src/main.py"), cx).unwrap());
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.simulate_input("typer");
        cx.simulate_keystrokes("enter");
        let text = |cx: &mut VisualTestContext| cx.update(|_, cx| editor.read(cx).state.read(cx).text().to_string());
        for _ in 0..300 {
            cx.run_until_parked();
            if text(cx).contains("-> None") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let notice = cx.update(|_, cx| workspace.read(cx).notice.as_ref().map(|(n, _)| n.to_string()));
        eprintln!("notice: {notice:?}\n{}", text(cx));
        assert!(text(cx).starts_with("def main() -> None:"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn replace_moves_on_to_the_next_match(cx: &mut TestAppContext) {
        let dir = project("replace");
        std::fs::write(dir.join("src/main.c"), "int test;\nint test2;\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        cx.run_until_parked();
        let state = cx.update(|_, cx| {
            workspace.read(cx).editor_of_path(&dir.join("src/main.c"), cx).unwrap().read(cx).state.clone()
        });
        cx.update(|window, cx| {
            state.update(cx, |s, cx| {
                s.open_search(true, cx);
                s.set_search_query("test", false, cx);
                s.replace_current_search_match("nouveau_test", window, cx);
                s.replace_current_search_match("nouveau_test", window, cx);
            })
        });
        let text = cx.update(|_, cx| state.read(cx).text().to_string());
        assert_eq!(text, "int nouveau_test;\nint nouveau_test2;\n", "each match once, not the replacement again");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_bracket_or_quote_typed_over_a_selection_wraps_it(cx: &mut TestAppContext) {
        let dir = project("surround");
        std::fs::write(dir.join("src/main.c"), "x = a + b;\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        cx.run_until_parked();
        let state = cx.update(|_, cx| {
            workspace.read(cx).editor_of_path(&dir.join("src/main.c"), cx).unwrap().read(cx).state.clone()
        });
        let text = |cx: &mut VisualTestContext| cx.update(|_, cx| state.read(cx).text().to_string());
        cx.update(|_, cx| state.update(cx, |s, cx| s.set_selected_range(4..9, cx)));
        cx.simulate_keystrokes("(");
        assert_eq!(text(cx), "x = (a + b);\n");
        let selected = cx.update(|_, cx| state.read(cx).selected_range());
        assert_eq!(selected, 5..10, "still on the text");
        cx.simulate_keystrokes("\"");
        assert_eq!(text(cx), "x = (\"a + b\");\n", "and again");
        // No selection: typed as usual.
        cx.update(|_, cx| state.update(cx, |s, cx| s.set_selected_range(0..0, cx)));
        cx.simulate_input("y");
        assert!(text(cx).starts_with("yx = "));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_shift_f_searches_the_project_and_opens_a_match(cx: &mut TestAppContext) {
        let dir = project("search");
        std::fs::write(dir.join("src/util.c"), "int\tft_util(void)\n{\n\treturn (ft_magic());\n}\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.simulate_keystrokes("ctrl-shift-f");
        cx.run_until_parked();
        let page = cx.update(|_, cx| workspace.read(cx).search_page.clone()).expect("opened");
        cx.simulate_input("ft_magic");
        cx.executor().advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        let found = cx.update(|_, cx| page.read(cx).results.clone());
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].relative.as_str(), found[0].lines[0].line), ("src/util.c", 3));
        let columns = found[0].lines[0].columns.clone();
        cx.update(|_, cx| {
            page.update(cx, |_, cx| {
                cx.emit(crate::search_panel::SearchEvent::Open { path: found[0].path.clone(), line: 3, columns })
            })
        });
        cx.run_until_parked();
        assert_eq!(focused_file(&workspace, cx).as_deref(), Some("util.c"));
        let selected = cx.update(|_, cx| {
            let e = workspace.read(cx).editor_of_path(&dir.join("src/util.c"), cx).unwrap();
            let s = e.read(cx).state.read(cx);
            s.text().slice(s.selected_range()).to_string()
        });
        assert_eq!(selected, "ft_magic", "the match is selected");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_k_z_leaves_the_code_alone_and_brings_everything_back(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        assert!(region_is_open(&workspace, DockPlacement::Left, cx) && region_is_open(&workspace, DockPlacement::Bottom, cx));
        cx.simulate_keystrokes("ctrl-k z");
        cx.run_until_parked();
        assert!(!region_is_open(&workspace, DockPlacement::Left, cx) && !region_is_open(&workspace, DockPlacement::Bottom, cx));
        assert_eq!(focused(&workspace, cx), "editor");
        cx.simulate_keystrokes("ctrl-k ctrl-z");
        cx.run_until_parked();
        assert!(region_is_open(&workspace, DockPlacement::Left, cx) && region_is_open(&workspace, DockPlacement::Bottom, cx));
    }

    #[gpui_kit::test]
    fn opacity_makes_the_surfaces_see_through(cx: &mut TestAppContext) {
        use gpui_kit::component::ActiveTheme as _;
        let (_workspace, cx) = open(cx);
        let alpha = |cx: &mut VisualTestContext| cx.update(|_, cx| (cx.theme().background.a, cx.theme().popover.a));
        assert_eq!(alpha(cx), (1., 1.));
        cx.update(|_, cx| crate::config::set_setting(&["ui", "opacity"], toml_edit::value(0.6), cx)).unwrap();
        cx.run_until_parked();
        let (background, popover) = alpha(cx);
        assert_eq!(background, 0., "the theme's background is clear: several layers paint it");
        assert_eq!(popover, 1., "menus stay opaque");
        let tint = cx.update(|_, cx| cx.global::<crate::config::WindowTint>().0).expect("one tint");
        assert!((tint.a - 0.6).abs() < 0.01, "the workspace paints it once: {}", tint.a);
        cx.update(|_, cx| crate::config::set_setting(&["ui", "opacity"], toml_edit::value(1.0), cx)).unwrap();
        cx.run_until_parked();
        assert_eq!(alpha(cx), (1., 1.), "opaque again");
    }

    #[gpui_kit::test]
    fn animations_off_asks_for_reduced_motion(cx: &mut TestAppContext) {
        let (_workspace, cx) = open(cx);
        assert!(!cx.update(|_, cx| cx.reduce_motion()), "on by default");
        cx.update(|_, cx| crate::config::set_setting(&["ui", "animations"], toml_edit::value(false), cx)).unwrap();
        cx.run_until_parked();
        assert!(cx.update(|_, cx| cx.reduce_motion()), "smooth scrolling and transitions off");
        cx.update(|_, cx| crate::config::set_setting(&["ui", "animations"], toml_edit::value(true), cx)).unwrap();
        cx.run_until_parked();
        assert!(!cx.update(|_, cx| cx.reduce_motion()));
    }

    #[gpui_kit::test]
    fn a_wheel_step_glides_instead_of_jumping(cx: &mut TestAppContext) {
        let dir = project("glide");
        let long: String = (0..400).map(|i| format!("int line_{i};\n")).collect();
        std::fs::write(dir.join("long.c"), long).unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("long.c"), window, cx)));
        cx.run_until_parked();
        let state = cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.join("long.c"), cx).unwrap().read(cx).state.clone());
        let y = |cx: &mut VisualTestContext| cx.update(|_, cx| state.read(cx).scroll_y_f64());
        let size = cx.update(|window, _| window.viewport_size());
        let wheel = |cx: &mut VisualTestContext| {
            cx.simulate_event(gpui_kit::ScrollEvent {
                position: gpui_kit::point(size.width * 0.6, size.height * 0.3),
                delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0., -3.)),
                ..Default::default()
            })
        };
        assert_eq!(y(cx), 0.);
        wheel(cx);
        cx.executor().advance_clock(std::time::Duration::from_millis(17));
        cx.run_until_parked();
        let midway = y(cx);
        cx.executor().advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        let end = y(cx);
        assert!(end.abs() > 0., "it scrolled");
        assert!(midway.abs() > 0. && midway.abs() < end.abs(), "on its way first: {midway} then {end}");
        // A second step while gliding adds up: twice as far.
        wheel(cx);
        cx.executor().advance_clock(std::time::Duration::from_millis(17));
        wheel(cx);
        cx.executor().advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        assert!((y(cx) - 3. * end).abs() < 1., "{} after three steps of {end}", y(cx));
        // Animations off: straight there.
        cx.update(|_, cx| cx.set_reduce_motion(true));
        wheel(cx);
        cx.run_until_parked();
        assert!((y(cx) - 4. * end).abs() < 1.);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_caret_glides_and_follows_the_text_when_scrolling(cx: &mut TestAppContext) {
        let dir = project("caret");
        let long: String = (0..400).map(|i| format!("int line_{i};\n")).collect();
        std::fs::write(dir.join("long.c"), long).unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("long.c"), window, cx)));
        cx.run_until_parked();
        let state = cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.join("long.c"), cx).unwrap().read(cx).state.clone());
        let caret = |cx: &mut VisualTestContext| cx.update(|_, cx| state.read(cx).painted_caret()).expect("a caret");
        // A test window draws only when asked: one frame after the clock moves.
        let at = |ms: u64, cx: &mut VisualTestContext| {
            cx.executor().advance_clock(std::time::Duration::from_millis(ms));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        };
        let settle = |cx: &mut VisualTestContext| at(300, cx);
        settle(cx);
        let start = caret(cx);
        cx.simulate_keystrokes("down down down");
        at(30, cx);
        let midway = caret(cx);
        settle(cx);
        let end = caret(cx);
        let cursor = cx.update(|_, cx| state.read(cx).cursor_position());
        assert!(end.origin.y > start.origin.y, "it went down: {start:?} {end:?} {cursor:?} focus {}", focused(&workspace, cx));
        assert!(midway.origin.y > start.origin.y && midway.origin.y < end.origin.y, "on its way: {midway:?}");
        // Scrolling moves it with its line at once (animations off for the
        // scroll itself, so that only the caret could lag).
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let size = cx.update(|window, _| window.viewport_size());
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: gpui_kit::point(size.width * 0.6, size.height * 0.3),
            delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0., -1.)),
            ..Default::default()
        });
        cx.run_until_parked();
        cx.update(|_, cx| cx.set_reduce_motion(false));
        let scrolled = cx.update(|_, cx| state.read(cx).scroll_y_f64()) as f32;
        assert!(scrolled != 0.);
        assert!((f32::from(caret(cx).origin.y) - (f32::from(end.origin.y) + scrolled)).abs() < 1., "moved with the text");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_moved_terminal_slides_into_its_new_side(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        let at = |ms: u64, cx: &mut VisualTestContext| {
            cx.executor().advance_clock(std::time::Duration::from_millis(ms));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        };
        let shown = |side, cx: &mut VisualTestContext| {
            cx.update(|_, cx| workspace.read(cx).dock.read(cx).shown_extent(side)).unwrap_or(px(0.))
        };
        at(300, cx);
        let bottom = shown(DockPlacement::Bottom, cx);
        assert!(bottom > px(100.), "the terminal's region: {bottom:?}");
        cx.update(|window, cx| workspace.read(cx).terminal.focus_handle(cx).focus(window, cx));
        cx.simulate_keystrokes("ctrl-shift-right");
        at(40, cx);
        let (right, left_behind) = (shown(DockPlacement::Right, cx), shown(DockPlacement::Bottom, cx));
        assert!(right > px(0.) && right < px(320.), "on its way in: {right:?}");
        assert!(left_behind < bottom, "the old region closes: {left_behind:?}");
        at(300, cx);
        assert_eq!(shown(DockPlacement::Right, cx), px(320.));
        assert!(shown(DockPlacement::Bottom, cx) < px(40.), "closed (a strip at most)");
        // Animations off: at once.
        cx.update(|_, cx| cx.set_reduce_motion(true));
        cx.simulate_keystrokes("ctrl-shift-down");
        at(0, cx);
        assert_eq!(shown(DockPlacement::Right, cx).min(px(40.)), shown(DockPlacement::Right, cx), "closed at once");
    }

    #[gpui_kit::test]
    fn a_folder_typed_as_a_relative_path_is_listed_once(cx: &mut TestAppContext) {
        let dir = project("pm9");
        let root = dir.canonicalize().unwrap();
        // "dir/." stands for a path typed another way (python-module-09).
        let (workspace, cx) = open_in(dir.join("."), cx);
        let roots = |cx: &mut VisualTestContext| cx.update(|_, cx| workspace.read(cx).explorer.read(cx).roots().to_vec());
        assert_eq!(roots(cx), [root.clone()]);
        // A session saved by an older Feather: the folder as typed, and the
        // project itself. Neither comes back as a second copy.
        let saved = crate::session::Session {
            project: root.clone(),
            folders: vec!["pm9".into(), root.clone(), dir.join(".")],
            ..Default::default()
        };
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.restore(saved, window, cx)));
        cx.run_until_parked();
        assert_eq!(roots(cx), [root]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn add_opens_a_file_and_lists_it_when_outside_the_project(cx: &mut TestAppContext) {
        let dir = project("add");
        let other = project("add-other");
        std::fs::write(other.join("notes.md"), "# notes\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        let roots = |cx: &mut VisualTestContext| cx.update(|_, cx| workspace.read(cx).explorer.read(cx).roots().len());
        // Inside the project: opened, nothing more listed.
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.add_path(dir.join("Makefile"), window, cx)));
        cx.run_until_parked();
        assert_eq!(roots(cx), 1);
        assert!(cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.canonicalize().unwrap().join("Makefile"), cx).is_some()));
        // Outside: opened and listed.
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.add_path(other.join("notes.md"), window, cx)));
        cx.run_until_parked();
        assert_eq!(roots(cx), 2);
        let notes = other.canonicalize().unwrap().join("notes.md");
        assert!(cx.update(|_, cx| workspace.read(cx).editor_of_path(&notes, cx).is_some()));
        // A folder: listed.
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.add_path(other.clone(), window, cx)));
        assert_eq!(roots(cx), 3);
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(other).unwrap();
    }

    #[gpui_kit::test]
    fn the_welcome_screen_shows_while_nothing_is_open(cx: &mut TestAppContext) {
        let dir = project("welcome");
        let (workspace, cx) = open_in(dir.clone(), cx);
        let welcomes = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                let w = workspace.read(cx);
                w.editors.iter().filter(|e| w.is_in_dock(e, cx) && e.read(cx).is_welcome(cx)).count()
            })
        };
        assert_eq!(welcomes(cx), 1, "at start, over the untitled editor");
        cx.simulate_input("x");
        assert_eq!(welcomes(cx), 0, "typing makes it a new file");
        cx.simulate_keystrokes("ctrl-z");
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        cx.run_until_parked();
        // Closing every file brings it back.
        for _ in 0..3 {
            cx.simulate_keystrokes("ctrl-w");
            cx.run_until_parked();
        }
        assert_eq!(welcomes(cx), 1, "back once nothing is open");
        // ctrl-n: a plain new file, no welcome screen over it.
        cx.simulate_keystrokes("ctrl-n");
        cx.run_until_parked();
        let blank_plain = cx.update(|_, cx| {
            let w = workspace.read(cx);
            w.editors.iter().filter(|e| w.is_in_dock(e, cx) && e.read(cx).is_blank(cx) && !e.read(cx).is_welcome(cx)).count()
        });
        assert_eq!(blank_plain, 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_prefix_and_tab_unfold_a_snippet_and_tab_walks_its_fields(cx: &mut TestAppContext) {
        let dir = project("snippet");
        std::fs::write(dir.join("a.c"), "").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("a.c"), window, cx)));
        cx.run_until_parked();
        let state = cx.update(|_, cx| workspace.read(cx).editor_of_path(&dir.join("a.c"), cx).unwrap().read(cx).state.clone());
        let text = |cx: &mut VisualTestContext| cx.update(|_, cx| state.read(cx).value().to_string());
        cx.simulate_input("if");
        cx.simulate_keystrokes("tab");
        assert_eq!(text(cx), "if (condition)\n{\n\t\n}");
        // The condition is selected: typing replaces it, Tab goes inside.
        cx.simulate_input("x > 0");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("y++;");
        assert_eq!(text(cx), "if (x > 0)\n{\n\ty++;\n}");
        // No snippet of that name: Tab indents as usual.
        cx.update(|_, cx| state.update(cx, |s, cx| s.set_selected_range(0..0, cx)));
        cx.simulate_input("zzz");
        cx.simulate_keystrokes("tab");
        assert!(text(cx).starts_with("zzz\t"), "{:?}", text(cx));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_theme_creator_saves_and_applies_a_theme(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        cx.dispatch_action(super::OpenThemeCreator);
        cx.run_until_parked();
        let creator = cx.update(|_, cx| workspace.read(cx).theme_creator.clone()).expect("opened");
        let text = cx.update(|_, cx| creator.read(cx).to_toml(cx));
        assert!(text.contains("name = \"Sombre (perso)\""), "{text}");
        assert!(text.contains("\"keyword\" = { color = \"#"), "{text}");
        assert!(text.contains("\"base.red.light\" = "), "{text}");
        // The file it writes is a theme Feather reads back.
        let parsed: gpui_kit::component::ThemeConfig = toml::from_str(&text).expect("a valid theme file");
        assert_eq!(parsed.name.as_ref(), "Sombre (perso)");
    }

    /// A one-page PDF (a square), with a correct cross-reference table.
    fn tiny_pdf() -> Vec<u8> {
        pdf_with("10 10 80 80 re 0 0 1 rg f")
    }

    /// A one-page PDF drawing `content`, with Helvetica as /F1.
    fn pdf_with(content: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
                .to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in offsets {
            out.extend(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        out
    }

    #[gpui_kit::test]
    fn a_pdf_opens_in_the_viewer_with_its_pages(cx: &mut TestAppContext) {
        let dir = project("pdf");
        std::fs::write(dir.join("subject.pdf"), tiny_pdf()).unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("subject.pdf"), window, cx)));
        for _ in 0..50 {
            cx.run_until_parked();
            let shown = cx.update(|_, cx| workspace.read(cx).pdf_views.first().map(|v| v.read(cx).pages_shown()));
            if shown == Some(1) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let views = cx.update(|_, cx| workspace.read(cx).pdf_views.len());
        assert_eq!(views, 1, "a viewer, not an editor");
        assert_eq!(cx.update(|_, cx| workspace.read(cx).pdf_views[0].read(cx).pages_shown()), 1, "its page drawn");
        // Opening it again shows the same tab.
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("subject.pdf"), window, cx)));
        assert_eq!(cx.update(|_, cx| workspace.read(cx).pdf_views.len()), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_explorer_marks_new_and_changed_files(cx: &mut TestAppContext) {
        let dir = project("git-states").canonicalize().unwrap();
        let git = |args: &[&str]| {
            std::process::Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap()
        };
        git(&["init", "-q"]);
        std::fs::write(dir.join("old.c"), "a\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "one"]);
        std::fs::write(dir.join("old.c"), "b\n").unwrap();
        std::fs::write(dir.join("new.c"), "c\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        let state = |cx: &mut VisualTestContext, name: &str| {
            cx.update(|_, cx| workspace.read(cx).explorer.read(cx).git_state(&dir.join(name)))
        };
        wait_until(cx, |cx| state(cx, "new.c").is_some());
        assert_eq!(state(cx, "new.c"), Some(crate::git_marks::FileState::Untracked));
        assert_eq!(state(cx, "old.c"), Some(crate::git_marks::FileState::Modified));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_pdf_opened_alone_lists_only_itself(cx: &mut TestAppContext) {
        let dir = project("pdf-alone").canonicalize().unwrap();
        std::fs::write(dir.join("sujet.pdf"), tiny_pdf()).unwrap();
        std::fs::write(dir.join("other.c"), "int x;\n").unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
        });
        let (workspace, cx) =
            cx.add_window_view(|window, cx| Workspace::new(Some(dir.join("sujet.pdf")), false, window, cx));
        cx.run_until_parked();
        let roots = cx.update(|_, cx| workspace.read(cx).explorer.read(cx).roots().to_vec());
        assert_eq!(roots, vec![dir.join("sujet.pdf")], "the PDF alone, not its folder");
        assert_eq!(cx.update(|_, cx| workspace.read(cx).pdf_views.len()), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_git_tab_stages_and_commits(cx: &mut TestAppContext) {
        let dir = project("git-tab").canonicalize().unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").arg("-C").arg(&dir).args(args).output().unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "user.email", "t@t"]);
        std::fs::write(dir.join("a.c"), "int a;\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "one"]);
        std::fs::write(dir.join("a.c"), "int b;\n").unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        let panel = cx.update(|_, cx| workspace.read(cx).git_panel.clone());
        let status = |cx: &mut VisualTestContext| cx.update(|_, cx| panel.read(cx).status().cloned());
        wait_until(cx, |cx| status(cx).is_some_and(|s| s.changes.len() == 1));
        assert_eq!(status(cx).unwrap().changes[0].path, "a.c");

        cx.update(|_, cx| panel.update(cx, |p, cx| p.stage(Some("a.c".into()), cx)));
        wait_until(cx, |cx| status(cx).is_some_and(|s| s.staged.len() == 1 && s.changes.is_empty()));

        cx.update(|window, cx| panel.update(cx, |p, cx| {
            p.set_message("deux", window, cx);
            p.commit(window, cx);
        }));
        wait_until(cx, |cx| status(cx).is_some_and(|s| s.staged.is_empty() && s.changes.is_empty()));
        assert_eq!(git(&["log", "-1", "--format=%s"]).trim(), "deux");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_k_and_an_arrow_go_to_the_panel_on_that_side(cx: &mut TestAppContext) {
        let dir = project("neighbors");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("src/main.c"), window, cx)));
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        };
        draw(cx);
        assert_eq!(focused(&workspace, cx), "editor");
        cx.simulate_keystrokes("ctrl-k left");
        draw(cx);
        assert_eq!(focused(&workspace, cx), "explorer");
        cx.simulate_keystrokes("ctrl-k right");
        draw(cx);
        assert_eq!(focused(&workspace, cx), "editor");
        cx.simulate_keystrokes("ctrl-k down");
        draw(cx);
        assert_eq!(focused(&workspace, cx), "terminal");
        cx.simulate_keystrokes("ctrl-k up");
        draw(cx);
        assert_eq!(focused(&workspace, cx), "editor");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_pdfs_text_can_be_selected_and_copied(cx: &mut TestAppContext) {
        let dir = project("pdf-text");
        std::fs::write(dir.join("notes.pdf"), pdf_with("BT /F1 12 Tf 20 60 Td (Bonjour) Tj 0 -20 Td (le monde) Tj ET")).unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("notes.pdf"), window, cx)));
        let mut view = None;
        for _ in 0..50 {
            cx.run_until_parked();
            view = cx.update(|_, cx| workspace.read(cx).pdf_views.first().filter(|v| v.read(cx).pages_shown() == 1).cloned());
            if view.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let view = view.expect("the page drawn");
        assert_eq!(cx.update(|_, cx| workspace.read(cx).center_groups(cx)).iter().map(|(_, p)| p.len()).sum::<usize>(), 1, "the PDF alone, no welcome tab");
        cx.update(|_, cx| view.update(cx, |v, cx| v.select_all(cx)));
        assert_eq!(cx.update(|_, cx| view.read(cx).selected_text()), "Bonjour\nle monde", "the words, spaced, line by line");
        cx.update(|_, cx| view.update(cx, |v, cx| v.copy(cx)));
        let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()));
        assert_eq!(copied.as_deref(), Some("Bonjour\nle monde"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn cascade_floats_each_typed_character_above_the_cursor(cx: &mut TestAppContext) {
        let dir = project("cascade");
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("Makefile"), window, cx)));
        cx.run_until_parked();
        let editor = cx.update(|_, cx| workspace.read(cx).editors.last().cloned()).unwrap();
        let floating = |cx: &mut VisualTestContext| cx.update(|_, cx| editor.read(cx).floating());
        // Off at first: nothing rises.
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.simulate_keystrokes("a");
        assert!(floating(cx).is_empty());
        cx.update(|_, cx| {
            let enabled: toml_edit::Array = ["cascade"].into_iter().collect();
            crate::config::set_setting(&["extensions", "enabled"], toml_edit::value(enabled), cx).unwrap();
            crate::config::reload_extensions(cx);
        });
        cx.simulate_keystrokes("b shift-c space ctrl-z");
        assert_eq!(floating(cx), ["b", "C"], "letters only, no space, no shortcut");
        // Gone after their time (1.2 s by default).
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(floating(cx).len(), 2, "drawn, still rising");
        std::thread::sleep(std::time::Duration::from_millis(1300));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(floating(cx).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn cascade_starts_at_the_cursor_even_in_a_scrolled_file(cx: &mut TestAppContext) {
        let dir = project("cascade-scroll");
        let long: String = (0..400).map(|i| format!("ligne {i}\n")).collect();
        std::fs::write(dir.join("long.txt"), long).unwrap();
        let (workspace, cx) = open_in(dir.clone(), cx);
        cx.update(|_, cx| {
            let enabled: toml_edit::Array = ["cascade"].into_iter().collect();
            crate::config::set_setting(&["extensions", "enabled"], toml_edit::value(enabled), cx).unwrap();
            crate::config::reload_extensions(cx);
        });
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("long.txt"), window, cx)));
        cx.run_until_parked();
        let editor = cx.update(|_, cx| workspace.read(cx).editors.last().cloned()).unwrap();
        // At the end of the file: the view has scrolled far down.
        cx.simulate_keystrokes("ctrl-end");
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.simulate_keystrokes("x");
        let (starts, area) = cx.update(|_, cx| editor.read(cx).floating_at(cx));
        assert_eq!(starts.len(), 1);
        assert!(area.contains(&starts[0]), "{:?} should start in the code area {area:?}", starts[0]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_markdown_preview_opens_beside_and_follows_the_typing(cx: &mut TestAppContext) {
        let dir = project("markdown");
        std::fs::write(dir.join("README.md"), "# Titre\n").unwrap();
        // In a Root, like the real window: it draws the text selection.
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
        });
        use gpui_kit::AppContext as _;
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| Workspace::new(Some(dir.clone()), false, window, cx));
            made = Some(workspace.clone());
            gpui_kit::base::Root::new(workspace, window, cx)
        });
        let workspace = made.unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_file(dir.join("README.md"), window, cx)));
        cx.run_until_parked();
        // Elsewhere (the terminal pastes with it): nothing.
        cx.simulate_keystrokes("ctrl-shift-e ctrl-shift-v");
        cx.run_until_parked();
        assert!(cx.update(|_, cx| workspace.read(cx).previews.is_empty()), "only from the editor");
        cx.simulate_keystrokes("ctrl-1 ctrl-shift-v");
        cx.run_until_parked();
        let preview = cx.update(|_, cx| workspace.read(cx).previews.first().cloned()).expect("a preview");
        assert_eq!(areas(&workspace, cx).len(), 2, "beside the file");
        assert_eq!(focused(&workspace, cx), "editor", "the focus stays in the file");
        cx.simulate_input("plus");
        assert!(cx.update(|_, cx| preview.read(cx).text(cx)).contains("plus"));
        // Again: the same preview.
        cx.simulate_keystrokes("ctrl-shift-v");
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| workspace.read(cx).previews.len()), 1);
        // Its text can be selected and copied.
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let bounds = cx.debug_bounds("markdown-view").expect("the preview is drawn");
        cx.simulate_click(bounds.origin + gpui_kit::point(bounds.size.width / 2., px(40.)), Modifiers::default());
        cx.simulate_keystrokes("ctrl-a");
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-c");
        let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())).unwrap_or_default();
        assert!(copied.contains("Titre"), "copied: {copied:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn dropping_a_file_on_another_puts_it_before(cx: &mut TestAppContext) {
        let dir = project("order");
        let (workspace, cx) = open_in(dir.clone(), cx);
        let explorer = cx.update(|_, cx| workspace.read(cx).explorer.clone());
        let listed = |cx: &mut VisualTestContext| cx.update(|_, cx| explorer.read(cx).listed());
        assert_eq!(listed(cx), ["src", "Makefile"], "folders first, as usual");
        let root = dir.canonicalize().unwrap();
        cx.update(|_, cx| explorer.update(cx, |x, cx| x.drop_before(&root.join("Makefile"), &root.join("src"), cx)));
        assert_eq!(listed(cx), ["Makefile", "src"]);
        // Into another folder: nothing moves (no file is moved on disk).
        cx.update(|_, cx| explorer.update(cx, |x, cx| x.drop_before(&root.join("src/main.c"), &root.join("Makefile"), cx)));
        assert_eq!(listed(cx), ["Makefile", "src"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_tab_mode_applies_from_startup(cx: &mut TestAppContext) {
        // Settings loaded before the window exists, as at a real startup.
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            crate::config::set_setting(&["tabs", "mode"], toml_edit::value("collapsed"), cx).unwrap();
        });
        let (workspace, cx) = cx.add_window_view(|window, cx| Workspace::new(None, false, window, cx));
        cx.run_until_parked();
        assert!(cx.update(|_, cx| workspace.read(cx).tab_mode.get() == crate::config::TabMode::Collapsed));
    }
}

