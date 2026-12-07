//! Extensions, in Lua: commands (in the palette, with a shortcut), hooks on
//! events (a file saved, opened) and themes.
//!
//! An extension is `extensions/<name>/init.lua` in the config folder (its
//! `themes/*.toml` come with it) or a single `extensions/<name>.lua`; a few
//! come built into Feather (the Verdant theme, the 42 tools). Each runs in
//! its own Lua, reloaded when its files are saved.
//!
//! API version 1, the global `feather`:
//!
//! ```lua
//! feather.api                            -- 1
//! feather.extension { description = "…", guide = [[how to use it]] }
//! feather.command {
//!   id = "hello.say", title = "Dire bonjour", key = "ctrl-alt-b",
//!   run = function(ctx) ctx:notify("Bonjour " .. (ctx.path or "")) end,
//! }
//! feather.on("save", function(ctx) … end)   -- also "open", "type"
//! local opt = feather.options { size = 11, color = "#f5c2e7" }
//! ```
//!
//! `feather.options` declares settings with their defaults and returns
//! their values: the defaults, or what settings.toml says
//! (`[extensions.options.<name>]`, editable on the extension's page).
//!
//! A command or hook gets a context: `ctx.path`, `ctx.language`, `ctx.text`,
//! `ctx.line` and `ctx.column` (from 1), and methods that ask Feather to do
//! something once the function has returned: `ctx:set_text(s)`,
//! `ctx:insert(s)` (at the cursor), `ctx:notify(s)` (status bar),
//! `ctx:open(path, line)`, `ctx:float { text = …, size = …, color = …,
//! seconds = …, rise = … }` (a small text above the cursor that rises and
//! fades; with "type", `ctx.typed` is what was just typed and `ctx.text` is
//! empty, to stay fast), and `ctx:run { "prog", "arg", cwd = …,
//! done = function(ctx, result) … end }`, which runs a program in the
//! background (result.code, result.stdout, result.stderr).

use crate::i18n::tf;
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use mlua::{Function, HookTriggers, Lua, RegistryKey, Table, VmState};

pub const API_VERSION: u32 = 1;

/// How long an extension's function may run before it is stopped (an
/// endless loop would freeze Feather).
const TIME_LIMIT: Duration = Duration::from_secs(2);

/// Extensions that come with Feather: name, Lua source, themes.
pub const BUILT_IN: &[(&str, &str, &[(&str, &str)])] = &[
    (
        "verdant",
        r#"feather.extension {
  description = "Le thème Verdant : menthe, sakura, lavande et pêche sur un fond prune.",
  guide = [[
Choisis-le dans Réglages → Apparence → Thème, ou mets theme = "Verdant" dans settings.toml. Les couleurs du terminal suivent.

Désactivée, l'extension retire Verdant de la liste des thèmes (le thème sombre reprend la main s'il était choisi).

Pour faire ton thème à partir de lui : copie crates/feather/themes/verdant.toml (dans le dépôt de Feather) dans le dossier themes/ de ta config, change name et les couleurs, puis choisis-le par son nom.
]],
}"#,
        &[("verdant.toml", include_str!("../themes/verdant.toml"))],
    ),
    ("norminette", include_str!("../extensions/norminette.lua"), &[]),
    ("header42", include_str!("../extensions/header42.lua"), &[]),
    ("lines42", include_str!("../extensions/lines42.lua"), &[]),
    ("pytypes", include_str!("../extensions/pytypes.lua"), &[]),
    ("cascade", include_str!("../extensions/cascade.lua"), &[]),
];

/// Built-in extensions off until turned on ([extensions] enabled): a
/// typing effect is not for everyone.
pub const OFF_BY_DEFAULT: &[&str] = &["cascade"];

/// Where an extension comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum Origin {
    BuiltIn,
    /// Its folder or file in the config folder.
    User(PathBuf),
}

#[derive(Debug, Clone)]
pub struct CommandInfo {
    pub id: String,
    pub title: String,
    pub key: Option<String>,
}

/// What one extension is, as the interface shows it.
#[derive(Debug, Clone)]
pub struct Info {
    pub name: String,
    pub origin: Origin,
    pub description: String,
    /// How to use it, in a few paragraphs ("- " starts a bullet).
    pub guide: String,
    pub enabled: bool,
    pub error: Option<String>,
    pub commands: Vec<CommandInfo>,
    /// Its themes' files (TOML text).
    pub themes: Vec<String>,
    /// Its settings (feather.options): name, default, value now.
    pub options: Vec<OptionInfo>,
    /// Off unless turned on (built-in ones in OFF_BY_DEFAULT).
    pub off_by_default: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OptionInfo {
    pub key: String,
    pub default: OptionValue,
    pub value: OptionValue,
}

/// An option's value: the type of its default.
#[derive(Debug, Clone, PartialEq)]
pub enum OptionValue {
    Number(f64),
    Text(String),
    Bool(bool),
}

impl OptionValue {
    /// As written in the extension's page.
    pub fn shown(&self) -> String {
        match self {
            Self::Number(n) if n.fract() == 0. && n.abs() < 1e15 => format!("{}", *n as i64),
            Self::Number(n) => n.to_string(),
            Self::Text(s) => s.clone(),
            Self::Bool(b) => b.to_string(),
        }
    }

    /// `text` read as a value of the same type, if it is one.
    pub fn parse_like(&self, text: &str) -> Option<OptionValue> {
        let text = text.trim();
        match self {
            Self::Number(_) => text.replace(',', ".").parse().ok().filter(|n: &f64| n.is_finite()).map(Self::Number),
            Self::Text(_) => Some(Self::Text(text.to_string())),
            Self::Bool(_) => match text {
                "true" | "oui" | "yes" | "1" => Some(Self::Bool(true)),
                "false" | "non" | "no" | "0" => Some(Self::Bool(false)),
                _ => None,
            },
        }
    }

    fn from_toml(&self, value: &toml::Value) -> Option<OptionValue> {
        match (self, value) {
            (Self::Number(_), toml::Value::Integer(i)) => Some(Self::Number(*i as f64)),
            (Self::Number(_), toml::Value::Float(f)) => Some(Self::Number(*f)),
            (Self::Text(_), toml::Value::String(s)) => Some(Self::Text(s.clone())),
            (Self::Bool(_), toml::Value::Boolean(b)) => Some(Self::Bool(*b)),
            _ => None,
        }
    }

    pub fn to_toml(&self) -> toml_edit::Item {
        match self {
            Self::Number(n) if n.fract() == 0. && n.abs() < 1e15 => toml_edit::value(*n as i64),
            Self::Number(n) => toml_edit::value(*n),
            Self::Text(s) => toml_edit::value(s.as_str()),
            Self::Bool(b) => toml_edit::value(*b),
        }
    }
}

/// Something an extension asked for, applied by Feather afterwards.
#[derive(Debug)]
pub enum Action {
    SetText(String),
    Insert(String),
    Notify(String),
    Open(PathBuf, Option<usize>),
    Run(RunRequest),
    /// A small text above the cursor that rises and fades.
    Float(Float),
    /// The file's problems from this source (they replace the earlier ones).
    Diagnostics { source: String, items: Vec<Problem> },
}

/// A problem an extension reports. Line and column from 1; no end column
/// means to the end of the line.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub line: usize,
    pub column: usize,
    pub end_column: Option<usize>,
    pub message: String,
    /// "error", "warning", "info" or "hint".
    pub severity: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Float {
    pub text: String,
    /// Font size in pixels.
    pub size: f32,
    /// "#rrggbb", "#rrggbbaa", or a theme color: "primary", "foreground",
    /// "muted", or a syntax one ("keyword", "string", "function"…).
    pub color: String,
    /// Before it is gone.
    pub seconds: f32,
    /// How far it rises, in pixels.
    pub rise: f32,
}

#[derive(Debug)]
pub struct RunRequest {
    pub extension: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// The `done` function, kept in the extension's Lua.
    pub done: Option<Rc<RegistryKey>>,
}

/// What a command or hook gets to know.
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub path: Option<PathBuf>,
    pub language: String,
    pub text: String,
    pub line: usize,
    pub column: usize,
    /// For "type": the text just typed.
    pub typed: String,
}

/// A finished program, for a `done` function.
#[derive(Debug, Clone)]
pub struct RunResult {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

struct Loaded {
    info: Info,
    lua: Option<Lua>,
    commands: HashMap<String, RegistryKey>,
    hooks: HashMap<String, Vec<RegistryKey>>,
}

/// Every extension, loaded or not.
#[derive(Default)]
pub struct Extensions {
    loaded: Vec<Loaded>,
    /// The settings they were loaded with ([extensions]).
    settings: crate::config::ExtensionsSettings,
}

impl gpui_kit::Global for Extensions {}

impl Extensions {
    /// Loads the built-in extensions and those of `dir` (the config folder's
    /// `extensions/`); those turned off are listed but not run. An extension
    /// of the folder replaces a built-in one of the same name.
    pub fn load(dir: Option<&Path>, settings: &crate::config::ExtensionsSettings) -> Self {
        let mut sources: Vec<(String, Origin, String, Vec<String>)> = BUILT_IN
            .iter()
            .map(|(name, lua, themes)| {
                (name.to_string(), Origin::BuiltIn, lua.to_string(), themes.iter().map(|(_, t)| t.to_string()).collect())
            })
            .collect();
        for (name, path, source, themes) in dir.map(read_user_extensions).unwrap_or_default() {
            sources.retain(|(n, ..)| *n != name);
            sources.push((name, Origin::User(path), source, themes));
        }
        sources.sort_by(|a, b| a.0.cmp(&b.0));
        let loaded = sources
            .into_iter()
            .map(|(name, origin, source, themes)| {
                let off_by_default = origin == Origin::BuiltIn && OFF_BY_DEFAULT.contains(&name.as_str());
                let enabled = if off_by_default { settings.enabled.contains(&name) } else { !settings.disabled.contains(&name) };
                let info = Info {
                    name: name.clone(),
                    origin,
                    description: String::new(),
                    guide: String::new(),
                    enabled,
                    error: None,
                    commands: Vec::new(),
                    themes,
                    options: Vec::new(),
                    off_by_default,
                };
                let mut loaded = Loaded { info, lua: None, commands: HashMap::new(), hooks: HashMap::new() };
                // A built-in one that is off still says what it does (its
                // description, guide and settings), without running.
                let built_in = loaded.info.origin == Origin::BuiltIn;
                if enabled || built_in {
                    let saved = settings.options.get(&name).cloned().unwrap_or_default();
                    if let Err(e) = loaded.start(&source, saved) {
                        loaded.info.error = Some(e);
                    }
                }
                if !enabled {
                    loaded.hooks.clear();
                    loaded.commands.clear();
                    loaded.lua = None;
                }
                loaded
            })
            .collect();
        Self { loaded, settings: settings.clone() }
    }

    /// The settings they were loaded with.
    pub fn settings(&self) -> &crate::config::ExtensionsSettings {
        &self.settings
    }

    /// Whether an enabled extension waits for `event` (checked before
    /// building a context on each keystroke).
    pub fn listens(&self, event: &str) -> bool {
        self.loaded.iter().any(|l| l.info.enabled && l.hooks.get(event).is_some_and(|h| !h.is_empty()))
    }

    pub fn infos(&self) -> impl Iterator<Item = &Info> {
        self.loaded.iter().map(|l| &l.info)
    }

    /// The first extension that failed, for the status bar.
    pub fn first_error(&self) -> Option<String> {
        self.loaded.iter().find_map(|l| l.info.error.as_ref().map(|e| tf("extension {} : {}", &[&l.info.name, &e.to_string()])))
    }

    /// The themes of the enabled extensions.
    pub fn themes(&self) -> Vec<String> {
        self.loaded.iter().filter(|l| l.info.enabled).flat_map(|l| l.info.themes.clone()).collect()
    }

    /// Every enabled command.
    pub fn commands(&self) -> Vec<CommandInfo> {
        self.loaded.iter().filter(|l| l.info.enabled).flat_map(|l| l.info.commands.clone()).collect()
    }

    /// Runs a command; what it asked for comes back.
    pub fn run_command(&mut self, id: &str, context: &Context) -> Result<Vec<Action>, String> {
        let loaded = self.loaded.iter_mut().find(|l| l.commands.contains_key(id)).ok_or("commande inconnue")?;
        let name = loaded.info.name.clone();
        let result = loaded.call(&loaded.commands[id], context, None);
        result.map_err(|e| format!("{name} : {e}"))
    }

    /// Runs every hook of `event`; errors are kept per extension.
    pub fn fire(&mut self, event: &str, context: &Context) -> Vec<Action> {
        let mut actions = Vec::new();
        for loaded in &mut self.loaded {
            let Some(hooks) = loaded.hooks.get(event) else { continue };
            for hook in hooks {
                match loaded.call(hook, context, None) {
                    Ok(mut more) => actions.append(&mut more),
                    Err(e) => loaded.info.error = Some(e),
                }
            }
        }
        actions
    }

    /// A program started by `ctx:run` finished: its `done` function runs.
    pub fn finish_run(&mut self, request: &RunRequest, result: RunResult, context: &Context) -> Vec<Action> {
        let Some(done) = &request.done else { return Vec::new() };
        let Some(loaded) = self.loaded.iter_mut().find(|l| l.info.name == request.extension) else { return Vec::new() };
        match loaded.call(done, context, Some(result)) {
            Ok(actions) => actions,
            Err(e) => {
                loaded.info.error = Some(e);
                Vec::new()
            }
        }
    }
}

impl Loaded {
    fn start(&mut self, source: &str, saved: toml::Table) -> Result<(), String> {
        let lua = Lua::new();
        let registered: Rc<RefCell<Registered>> = Rc::default();
        install_api(&lua, &registered, saved).map_err(|e| e.to_string())?;
        guard(&lua);
        lua.load(source).set_name(self.info.name.as_str()).exec().map_err(|e| short(&e))?;
        let registered = std::mem::take(&mut *registered.borrow_mut());
        self.info.description = registered.description;
        self.info.guide = registered.guide;
        self.info.options = registered.options;
        for (info, run) in registered.commands {
            self.commands.insert(info.id.clone(), run);
            self.info.commands.push(info);
        }
        self.hooks = registered.hooks;
        self.lua = Some(lua);
        Ok(())
    }

    /// Calls one of the extension's functions with a fresh context.
    fn call(&self, key: &RegistryKey, context: &Context, result: Option<RunResult>) -> Result<Vec<Action>, String> {
        let lua = self.lua.as_ref().ok_or("extension non chargée")?;
        let actions: Rc<RefCell<Vec<Action>>> = Rc::default();
        let run = || -> mlua::Result<()> {
            let function: Function = lua.registry_value(key)?;
            let ctx = context_table(lua, context, &actions, &self.info.name)?;
            START.with(|s| s.set(Some(Instant::now())));
            match result {
                Some(r) => {
                    let table = lua.create_table()?;
                    table.set("code", r.code)?;
                    table.set("stdout", r.stdout)?;
                    table.set("stderr", r.stderr)?;
                    function.call::<()>((ctx, table))
                }
                None => function.call::<()>(ctx),
            }
        };
        let outcome = run();
        START.with(|s| s.set(None));
        outcome.map_err(|e| short(&e))?;
        Ok(std::mem::take(&mut *actions.borrow_mut()))
    }
}

/// What an extension declared while it loaded.
#[derive(Default)]
struct Registered {
    description: String,
    guide: String,
    commands: Vec<(CommandInfo, RegistryKey)>,
    hooks: HashMap<String, Vec<RegistryKey>>,
    options: Vec<OptionInfo>,
}

fn install_api(lua: &Lua, registered: &Rc<RefCell<Registered>>, saved: toml::Table) -> mlua::Result<()> {
    let feather = lua.create_table()?;
    feather.set("api", API_VERSION)?;
    let r = registered.clone();
    feather.set(
        "extension",
        lua.create_function(move |_, spec: Table| {
            let mut r = r.borrow_mut();
            r.description = spec.get::<Option<String>>("description")?.unwrap_or_default();
            r.guide = spec.get::<Option<String>>("guide")?.unwrap_or_default();
            Ok(())
        })?,
    )?;
    let r = registered.clone();
    feather.set(
        "command",
        lua.create_function(move |lua, spec: Table| {
            let id: String = spec.get("id").map_err(|_| mlua::Error::runtime("feather.command : il faut un id"))?;
            let title: String = spec.get::<Option<String>>("title")?.unwrap_or_else(|| id.clone());
            let key: Option<String> = spec.get("key")?;
            let run: Function = spec.get("run").map_err(|_| mlua::Error::runtime("feather.command : il faut run"))?;
            r.borrow_mut().commands.push((CommandInfo { id, title, key }, lua.create_registry_value(run)?));
            Ok(())
        })?,
    )?;
    let r = registered.clone();
    feather.set(
        "on",
        lua.create_function(move |lua, (event, run): (String, Function)| {
            if !matches!(event.as_str(), "save" | "open" | "type") {
                return Err(mlua::Error::runtime(tf("feather.on : événement inconnu « {} » (save, open, type)", &[&event.to_string()])));
            }
            r.borrow_mut().hooks.entry(event).or_default().push(lua.create_registry_value(run)?);
            Ok(())
        })?,
    )?;
    // Settings with their defaults; their values come back (settings.toml's
    // when it has one of the right type).
    let r = registered.clone();
    feather.set(
        "options",
        lua.create_function(move |lua, defaults: Table| {
            let values = lua.create_table()?;
            let mut declared: Vec<OptionInfo> = Vec::new();
            for pair in defaults.pairs::<String, mlua::Value>() {
                let (key, value) = pair?;
                let default = match value {
                    mlua::Value::Integer(i) => OptionValue::Number(i as f64),
                    mlua::Value::Number(n) => OptionValue::Number(n),
                    mlua::Value::Boolean(b) => OptionValue::Bool(b),
                    mlua::Value::String(s) => OptionValue::Text(s.to_str()?.to_string()),
                    _ => return Err(mlua::Error::runtime(tf("feather.options : « {} » doit être un nombre, un texte ou un booléen", &[&key]))),
                };
                let value = saved.get(&key).and_then(|v| default.from_toml(v)).unwrap_or_else(|| default.clone());
                match &value {
                    OptionValue::Number(n) => values.set(key.as_str(), *n)?,
                    OptionValue::Text(s) => values.set(key.as_str(), s.as_str())?,
                    OptionValue::Bool(b) => values.set(key.as_str(), *b)?,
                }
                declared.push(OptionInfo { key, default, value });
            }
            declared.sort_by(|a, b| a.key.cmp(&b.key));
            r.borrow_mut().options.extend(declared);
            Ok(values)
        })?,
    )?;
    // The path of a program Feather installed (Réglages → Serveurs de
    // langage, or feather --install) or of one in the PATH, or nil.
    feather.set(
        "find",
        lua.create_function(|_, name: String| {
            Ok(crate::lsp::servers::find_tool(&name).map(|p| p.to_string_lossy().into_owned()))
        })?,
    )?;
    lua.globals().set("feather", feather)
}

thread_local! {
    /// When the extension function now running started.
    static START: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// Stops a function that runs too long.
fn guard(lua: &Lua) {
    let _ = lua.set_hook(HookTriggers::new().every_nth_instruction(10_000), |_, _| {
        let too_long = START.with(|s| s.get()).is_some_and(|start| start.elapsed() > TIME_LIMIT);
        if too_long {
            Err(mlua::Error::runtime("arrêtée : plus de 2 secondes (boucle sans fin ?)"))
        } else {
            Ok(VmState::Continue)
        }
    });
}

/// The `ctx` a function gets: what is known, and methods that record actions.
fn context_table(lua: &Lua, context: &Context, actions: &Rc<RefCell<Vec<Action>>>, extension: &str) -> mlua::Result<Table> {
    let ctx = lua.create_table()?;
    ctx.set("path", context.path.as_ref().map(|p| p.to_string_lossy().into_owned()))?;
    ctx.set("language", context.language.clone())?;
    ctx.set("text", context.text.clone())?;
    ctx.set("line", context.line)?;
    ctx.set("column", context.column)?;
    ctx.set("typed", context.typed.clone())?;
    let record = |make: fn(String) -> Action| {
        let actions = actions.clone();
        lua.create_function(move |_, (_, text): (Table, String)| {
            actions.borrow_mut().push(make(text));
            Ok(())
        })
    };
    ctx.set("set_text", record(Action::SetText)?)?;
    ctx.set("insert", record(Action::Insert)?)?;
    ctx.set("notify", record(Action::Notify)?)?;
    let a = actions.clone();
    ctx.set(
        "open",
        lua.create_function(move |_, (_, path, line): (Table, String, Option<usize>)| {
            a.borrow_mut().push(Action::Open(PathBuf::from(path), line));
            Ok(())
        })?,
    )?;
    let a = actions.clone();
    ctx.set(
        "float",
        lua.create_function(move |_, (_, spec): (Table, Table)| {
            let text: String = spec.get::<Option<String>>("text")?.unwrap_or_default();
            if text.is_empty() {
                return Ok(());
            }
            a.borrow_mut().push(Action::Float(Float {
                text,
                size: spec.get::<Option<f32>>("size")?.unwrap_or(11.).clamp(4., 96.),
                color: spec.get::<Option<String>>("color")?.unwrap_or_else(|| "primary".into()),
                seconds: spec.get::<Option<f32>>("seconds")?.unwrap_or(1.).clamp(0.05, 30.),
                rise: spec.get::<Option<f32>>("rise")?.unwrap_or(40.).clamp(0., 2000.),
            }));
            Ok(())
        })?,
    )?;
    let a = actions.clone();
    ctx.set(
        "diagnostics",
        lua.create_function(move |_, (_, source, list): (Table, String, Table)| {
            let mut items = Vec::new();
            for item in list.sequence_values::<Table>() {
                let item = item?;
                items.push(Problem {
                    line: item.get::<Option<usize>>("line")?.unwrap_or(1).max(1),
                    column: item.get::<Option<usize>>("column")?.unwrap_or(1).max(1),
                    end_column: item.get("end_column")?,
                    message: item.get::<Option<String>>("message")?.unwrap_or_default(),
                    severity: item.get::<Option<String>>("severity")?.unwrap_or_else(|| "warning".into()),
                });
            }
            a.borrow_mut().push(Action::Diagnostics { source, items });
            Ok(())
        })?,
    )?;
    let a = actions.clone();
    let extension = extension.to_string();
    ctx.set(
        "run",
        lua.create_function(move |lua, (_, spec): (Table, Table)| {
            let mut words: Vec<String> = Vec::new();
            for value in spec.sequence_values::<String>() {
                words.push(value?);
            }
            let Some(program) = words.first().cloned() else {
                return Err(mlua::Error::runtime("ctx:run : il faut un programme"));
            };
            let cwd: Option<String> = spec.get("cwd")?;
            let done: Option<Function> = spec.get("done")?;
            let done = done.map(|f| lua.create_registry_value(f)).transpose()?.map(Rc::new);
            a.borrow_mut().push(Action::Run(RunRequest {
                extension: extension.clone(),
                program,
                args: words[1..].to_vec(),
                cwd: cwd.map(PathBuf::from),
                done,
            }));
            Ok(())
        })?,
    )?;
    Ok(ctx)
}

/// The extensions of the config folder: (name, where, Lua source, themes).
fn read_user_extensions(dir: &Path) -> Vec<(String, PathBuf, String, Vec<String>)> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return found };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
        if path.is_dir() {
            let Ok(source) = std::fs::read_to_string(path.join("init.lua")) else { continue };
            let themes = std::fs::read_dir(path.join("themes"))
                .map(|rd| {
                    let mut files: Vec<PathBuf> =
                        rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect();
                    files.sort();
                    files.iter().filter_map(|f| std::fs::read_to_string(f).ok()).collect()
                })
                .unwrap_or_default();
            found.push((stem, path, source, themes));
        } else if path.extension().is_some_and(|x| x == "lua") {
            if let Ok(source) = std::fs::read_to_string(&path) {
                found.push((stem, path, source, Vec::new()));
            }
        }
    }
    found
}

/// A Lua error on one line, without the traceback.
fn short(error: &mlua::Error) -> String {
    let text = error.to_string();
    text.lines().next().unwrap_or("erreur").trim().to_string()
}

/// `feather --check`: loads an extension (a .lua file, or a folder with
/// init.lua and themes) and says what it declares, or its error.
pub fn check_extension(path: &Path) -> Result<String, String> {
    let (source, themes) = if path.is_dir() {
        let source = std::fs::read_to_string(path.join("init.lua")).map_err(|e| format!("init.lua : {e}"))?;
        let mut themes = Vec::new();
        if let Ok(entries) = std::fs::read_dir(path.join("themes")) {
            for entry in entries.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "toml")) {
                themes.push(entry.path());
            }
        }
        (source, themes)
    } else {
        (std::fs::read_to_string(path).map_err(|e| e.to_string())?, Vec::new())
    };
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let info = Info {
        name: name.clone(),
        origin: Origin::User(path.to_path_buf()),
        description: String::new(),
        guide: String::new(),
        enabled: true,
        error: None,
        commands: Vec::new(),
        themes: Vec::new(),
        options: Vec::new(),
        off_by_default: false,
    };
    let mut loaded = Loaded { info, lua: None, commands: HashMap::new(), hooks: HashMap::new() };
    loaded.start(&source, toml::Table::new())?;
    let mut report = format!("extension « {name} » : OK (API {API_VERSION})\n");
    if loaded.info.description.is_empty() {
        report.push_str("  (pas de description : feather.extension { description = \"…\" })\n");
    } else {
        report.push_str(&format!("  {}\n", loaded.info.description));
    }
    for command in &loaded.info.commands {
        let key = command.key.as_ref().map(|k| format!(" [{k}]")).unwrap_or_default();
        report.push_str(&format!("  commande {} : {}{key}\n", command.id, command.title));
    }
    for option in &loaded.info.options {
        report.push_str(&format!("  option {} = {}\n", option.key, option.default.shown()));
    }
    let mut events: Vec<&String> = loaded.hooks.keys().collect();
    events.sort();
    for event in events {
        report.push_str(&format!("  sur « {event} » : {} fonction(s)\n", loaded.hooks[event].len()));
    }
    for theme in themes {
        report.push_str(&format!("  thème {} : à vérifier avec feather --check {}\n", theme.display(), theme.display()));
    }
    Ok(report.trim_end().to_string())
}

/// The API as lua-language-server definitions (`feather --dump-api`), for
/// completion and type checks while writing an extension.
pub const API_DEFINITIONS: &str = r#"---@meta
-- Feather's extension API, version 1. Written by `feather --dump-api`.
-- Put this file where lua-language-server sees it (next to your
-- extension, or in a folder listed in .luarc.json's workspace.library).

---@class FeatherCommandSpec
---@field id string Unique, like "my_extension.do_it".
---@field title? string Shown in the palette (the id by default).
---@field key? string A default key, like "ctrl-alt-j" (keymap.toml wins).
---@field run fun(ctx: FeatherContext)

---@class FeatherExtensionSpec
---@field description? string One line, shown in the Extensions tab.
---@field guide? string How to use it: paragraphs split by blank lines, "- " for bullets.

---@class FeatherRunSpec
---@field [integer] string The program, then its arguments.
---@field cwd? string The folder it runs in.
---@field done? fun(ctx: FeatherContext, result: FeatherRunResult) Called when it ends.

---@class FeatherRunResult
---@field code integer Exit code (-1 if it could not start).
---@field stdout string
---@field stderr string

---@class FeatherProblem
---@field line integer From 1.
---@field column? integer From 1 (1 by default).
---@field end_column? integer From 1; to the end of the line when absent.
---@field message string
---@field severity? "error"|"warning"|"info"|"hint" "warning" by default.

---@class FeatherContext
---@field path string|nil The file, if it has one.
---@field language string "c", "python", "bash", "markdown", "text"…
---@field text string The whole text, as in the editor (saved or not).
---@field line integer The cursor's line, from 1.
---@field column integer The cursor's column, from 1.
---@field typed string For "type": the text just typed ("" otherwise).
local FeatherContext = {}

---@class FeatherFloatSpec
---@field text string
---@field size? number Font size in pixels (11).
---@field color? string Hex (#rrggbb, #rrggbbaa) or a theme color: "primary", "foreground", "muted", "keyword", "string", "function"… ("primary").
---@field seconds? number Before it is gone (1).
---@field rise? number How far it rises, in pixels (40).

--- Replaces the whole text (one undo step). Nothing happens if it is the same.
---@param text string
function FeatherContext:set_text(text) end

--- Types text at the cursor (over the selection).
---@param text string
function FeatherContext:insert(text) end

--- A short message in the status bar.
---@param message string
function FeatherContext:notify(message) end

--- Opens a file, at a line if given.
---@param path string
---@param line? integer
function FeatherContext:open(path, line) end

--- Runs a program in the background; `done` gets a fresh context and the result.
---@param spec FeatherRunSpec
function FeatherContext:run(spec) end

--- A small text above the cursor that rises and fades.
---@param spec FeatherFloatSpec
function FeatherContext:float(spec) end

--- The file's problems from `source` (they replace that source's earlier ones),
--- underlined with the language server's.
---@param source string
---@param problems FeatherProblem[]
function FeatherContext:diagnostics(source, problems) end

---@class Feather
---@field api integer The API version: 1.
feather = {}

---@param spec FeatherExtensionSpec
function feather.extension(spec) end

--- A command: in the palette, and on its key if it has one.
---@param spec FeatherCommandSpec
function feather.command(spec) end

--- Runs `run` on an event: "save" (after each write), "open", or "type"
--- (each time text is typed; ctx.typed is that text, ctx.text is empty).
---@param event "save"|"open"|"type"
---@param run fun(ctx: FeatherContext)
function feather.on(event, run) end

--- Settings with their defaults (numbers, texts, booleans). Returns their
--- values: settings.toml's ([extensions.options.<name>], editable on the
--- extension's page in ctrl-shift-x) or the defaults.
---@generic T: table
---@param defaults T
---@return T
function feather.options(defaults) end

--- The path of a program Feather installed (feather --install) or found in the PATH.
---@param name string
---@return string|nil
function feather.find(name) end
"#;

/// Runs a program (blocking: off the interface's thread).
#[cfg(test)]
pub fn run_program(request: &RunRequest) -> RunResult {
    run_line(&request.program, &request.args, request.cwd.as_deref())
}

/// The same, from its parts (which, unlike the request, can go to another
/// thread).
pub fn run_line(program: &str, args: &[String], cwd: Option<&Path>) -> RunResult {
    let mut command = std::process::Command::new(program);
    command.args(args);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    match command.output() {
        Ok(out) => RunResult {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        },
        Err(e) => RunResult { code: -1, stdout: String::new(), stderr: format!("{program} : {e}") },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(name: &str, source: &str) -> (PathBuf, Extensions) {
        let dir = std::env::temp_dir().join(format!("feather-test-ext-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{name}.lua")), source).unwrap();
        let extensions = Extensions::load(Some(&dir), &Default::default());
        (dir, extensions)
    }

    #[test]
    fn a_command_reads_the_context_and_asks_for_actions() {
        let (dir, mut extensions) = with(
            "hello",
            r#"
            feather.extension { description = "dit bonjour" }
            feather.command { id = "hello.say", title = "Dire bonjour", key = "ctrl-alt-b", run = function(ctx)
                ctx:notify("bonjour " .. ctx.language .. " " .. ctx.line)
                ctx:insert("/* " .. #ctx.text .. " */")
            end }
            "#,
        );
        let info = extensions.infos().find(|i| i.name == "hello").unwrap();
        assert_eq!(info.description, "dit bonjour");
        assert_eq!(info.commands[0].key.as_deref(), Some("ctrl-alt-b"));
        let context = Context { language: "c".into(), text: "int x;".into(), line: 3, ..Default::default() };
        let actions = extensions.run_command("hello.say", &context).unwrap();
        assert!(matches!(&actions[0], Action::Notify(s) if s == "bonjour c 3"));
        assert!(matches!(&actions[1], Action::Insert(s) if s == "/* 6 */"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_hook_runs_a_program_and_its_done_function_gets_the_result() {
        let (dir, mut extensions) = with(
            "check",
            r#"
            feather.on("save", function(ctx)
                ctx:run { "echo", "hi", done = function(ctx, r) ctx:notify(r.code .. ":" .. r.stdout) end }
            end)
            "#,
        );
        let actions = extensions.fire("save", &Context::default());
        let Some(Action::Run(request)) = actions.into_iter().next() else { panic!("a run") };
        assert_eq!((request.program.as_str(), request.args.clone()), ("echo", vec!["hi".to_string()]));
        let result = run_program(&request);
        let actions = extensions.finish_run(&request, result, &Context::default());
        assert!(matches!(&actions[0], Action::Notify(s) if s == "0:hi\n"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mistakes_and_endless_loops_are_reported_not_fatal() {
        let (dir, mut extensions) = with(
            "broken",
            r#"
            feather.command { id = "broken.loop", run = function() while true do end end }
            feather.on("open", function() error("oops") end)
            "#,
        );
        let started = Instant::now();
        let error = extensions.run_command("broken.loop", &Context::default()).unwrap_err();
        assert!(error.contains("2 secondes"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(4));
        extensions.fire("open", &Context::default());
        assert!(extensions.first_error().unwrap().contains("oops"));
        std::fs::write(dir.join("syntax.lua"), "feather.command {").unwrap();
        let reloaded = Extensions::load(Some(&dir), &Default::default());
        assert!(reloaded.infos().find(|i| i.name == "syntax").unwrap().error.is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn header_ctx(text: &str) -> Context {
        Context { path: Some("/home/me/libft/ft_strlen.c".into()), language: "c".into(), text: text.into(), line: 1, column: 1, typed: String::new() }
    }

    fn set_text(actions: Vec<Action>) -> Option<String> {
        actions.into_iter().find_map(|a| match a {
            Action::SetText(t) => Some(t),
            _ => None,
        })
    }

    #[test]
    fn header42_adds_the_42_header_then_keeps_created_and_updates_on_real_changes() {
        let mut extensions = Extensions::load(None, &Default::default());
        let with_header = set_text(extensions.run_command("header42.insert", &header_ctx("int\tx;\n")).unwrap()).unwrap();
        let lines: Vec<&str> = with_header.lines().collect();
        assert!(lines[..11].iter().all(|l| l.chars().count() == 80), "11 lines of 80 columns");
        assert!(lines[0].starts_with("/* ****"));
        assert!(lines[3].contains("ft_strlen.c") && lines[3].ends_with(":+:      :+:    :+:   */"));
        assert!(lines[5].contains("By: "));
        assert!(lines[7].contains("Created: ") && lines[8].contains("Updated: "));
        assert!(with_header.ends_with("\nint\tx;\n"));

        // Run again on a file with one: Created stays, the code too.
        let created = lines[7].to_string();
        let again = set_text(extensions.run_command("header42.insert", &header_ctx(&with_header)).unwrap()).unwrap();
        assert_eq!(again.lines().nth(7).unwrap(), created);
        assert!(again.ends_with("\nint\tx;\n"));

        // On save: only after a real change (the update itself is not one).
        extensions.fire("open", &header_ctx(&with_header));
        assert!(set_text(extensions.fire("save", &header_ctx(&with_header))).is_none(), "nothing changed");
        let edited = with_header.replace("int\tx;", "int\ty;");
        let updated = set_text(extensions.fire("save", &header_ctx(&edited))).expect("changed: Updated again");
        assert!(set_text(extensions.fire("save", &header_ctx(&updated))).is_none(), "no endless saves");
    }

    #[test]
    fn lines42_flags_functions_over_25_lines_in_42_files() {
        let mut extensions = Extensions::load(None, &Default::default());
        let body: String = (0..30).map(|i| format!("\tx += {i};\n")).collect();
        let text = format!("/*  #+#    #+#  */\nint\tlong_one(void)\n{{\n{body}}}\n\nint\tshort_one(void)\n{{\n\treturn (0);\n}}\n");
        let actions = extensions.fire("open", &Context { language: "c".into(), text: text.clone(), ..Default::default() });
        let Some(Action::Diagnostics { source, items }) = actions.into_iter().next() else { panic!("diagnostics") };
        assert_eq!(source, "lignes");
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].line, items[0].message.as_str()), (2, "long_one : 30 lignes (25 au plus)"));
        // Without a 42 header: not its business.
        let plain = text.replacen("#+#    #+#", "", 1);
        assert!(extensions.fire("open", &Context { language: "c".into(), text: plain, ..Default::default() }).is_empty());
    }

    #[test]
    fn norminette_errors_are_read_with_their_columns() {
        let mut extensions = Extensions::load(None, &Default::default());
        let text = "/*  #+#    #+#  */\nint main(void){\n\t  return 0;\n}\n";
        let context = Context { path: Some("/tmp/norm.c".into()), language: "c".into(), text: text.into(), ..Default::default() };
        let actions = extensions.fire("open", &context);
        let Some(Action::Run(request)) = actions.into_iter().find(|a| matches!(a, Action::Run(_))) else { panic!("a run") };
        assert_eq!((request.program.as_str(), request.args.clone()), ("norminette", vec!["/tmp/norm.c".to_string()]));
        let stdout = "norm.c: Error!\nError: BRACE_NEWLINE        (line:   2, col:  15):\t\u{1b}[93mExpected newline before brace\u{1b}[0m\nError: SPACE_REPLACE_TAB    (line:   3, col:   7):\tFound space when expecting tab\n";
        let result = RunResult { code: 1, stdout: stdout.into(), stderr: String::new() };
        let actions = extensions.finish_run(&request, result, &context);
        let Some(Action::Diagnostics { source, items }) = actions.into_iter().next() else { panic!("diagnostics") };
        assert_eq!(source, "norminette");
        assert_eq!(items[0].message, "Expected newline before brace (BRACE_NEWLINE)", "colors gone");
        assert_eq!((items[0].line, items[0].column), (2, 15));
        // "\t  return": visual column 7 is after the tab (4) and two spaces.
        assert_eq!((items[1].line, items[1].column), (3, 4));
    }

    #[test]
    fn pytypes_is_for_python_files_only() {
        let mut extensions = Extensions::load(None, &Default::default());
        let actions = extensions.run_command("pytypes.safe", &Context { language: "c".into(), ..Default::default() }).unwrap();
        assert!(matches!(&actions[..], [Action::Notify(s)] if s.contains("Python")));
        let actions = extensions.run_command("pytypes.on_save", &Context::default()).unwrap();
        assert!(matches!(&actions[..], [Action::Notify(s)] if s.contains("activés")));
    }

    #[test]
    fn pytypes_aggressive_types_variables_with_certain_literals() {
        let mut extensions = Extensions::load(None, &Default::default());
        let code = "def main():\n    coucou = \"coucou\"\n    tabbb = [1,4,2,7,5]\n    ratio = 0.5\n    flags = {\"a\": True}\n    empty = []\n    mixed = [1, \"a\"]\n    n = len(tabbb)\n    coucou = \"encore\"\n\n    print(coucou)\n";
        let context = Context { language: "python".into(), text: code.into(), ..Default::default() };
        let actions = extensions.run_command("pytypes.aggressive", &context).unwrap();
        // With autotyping installed, it runs it first; without, the variables only.
        let actions = match actions.into_iter().find(|a| matches!(a, Action::Run(_) | Action::SetText(_))) {
            Some(Action::Run(request)) => extensions.finish_run(&request, run_program(&request), &context),
            Some(other) => vec![other],
            None => panic!("nothing done"),
        };
        let typed = actions.iter().find_map(|a| match a {
            Action::SetText(t) => Some(t.clone()),
            _ => None,
        }).expect("typed");
        for line in [
            "    coucou: str = \"coucou\"",
            "    tabbb: list[int] = [1,4,2,7,5]",
            "    ratio: float = 0.5",
            "    flags: dict[str, bool] = {\"a\": True}",
            "    empty = []",
            "    mixed = [1, \"a\"]",
            "    n = len(tabbb)",
            "    coucou = \"encore\"",
        ] {
            assert!(typed.lines().any(|l| l == line), "{line:?} in:\n{typed}");
        }
        assert!(typed.ends_with("print(coucou)\n"));
    }

    /// With the real autotyping, installed by Feather:
    /// `cargo test real_autotyping -- --ignored`.
    #[test]
    #[ignore]
    fn real_autotyping_adds_the_types() {
        if crate::lsp::servers::find_tool("autotyping").is_none() {
            return;
        }
        let mut extensions = Extensions::load(None, &Default::default());
        let text = "def show(maze, verbose=False):\n    print(maze)\n";
        let context = Context { language: "python".into(), text: text.into(), ..Default::default() };
        let actions = extensions.run_command("pytypes.safe", &context).unwrap();
        let Some(Action::Run(request)) = actions.into_iter().next() else { panic!("a run") };
        let result = run_program(&request);
        let actions = extensions.finish_run(&request, result, &context);
        let typed = actions.iter().find_map(|a| match a {
            Action::SetText(t) => Some(t.clone()),
            _ => None,
        });
        eprintln!("{typed:?}");
        assert_eq!(typed.as_deref(), Some("def show(maze, verbose: bool=False) -> None:\n    print(maze)\n"));
    }

    #[test]
    fn check_reports_what_an_extension_declares_or_its_error() {
        let (dir, _) = with("checked", r#"feather.extension { description = "vérifiée" }
feather.command { id = "checked.go", title = "Aller", key = "ctrl-alt-g", run = function() end }
feather.on("save", function() end)"#);
        let report = check_extension(&dir.join("checked.lua")).unwrap();
        assert!(report.contains("OK") && report.contains("vérifiée"), "{report}");
        assert!(report.contains("commande checked.go : Aller [ctrl-alt-g]") && report.contains("sur « save »"), "{report}");
        std::fs::write(dir.join("broken.lua"), "feather.on(\"tick\", function() end)").unwrap();
        let error = check_extension(&dir.join("broken.lua")).unwrap_err();
        assert!(error.contains("tick"), "{error}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_api_definitions_cover_the_whole_api() {
        for name in ["feather.extension", "feather.command", "feather.on", "feather.find", ":set_text", ":insert", ":notify", ":open", ":run", ":diagnostics"] {
            assert!(API_DEFINITIONS.contains(name), "{name}");
        }
    }

    /// The SKILL's examples (.claude/skills/feather/examples) load and do
    /// what their guides say.
    #[test]
    fn the_skill_examples_work() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.claude/skills/feather/examples");
        let mut extensions = Extensions::load(Some(&examples), &Default::default());
        assert!(extensions.first_error().is_none(), "{:?}", extensions.first_error());
        assert!(extensions.themes().iter().any(|t| t.contains("Todo nuit")), "todo42 brings its theme");

        let ctx = Context { path: Some("/p/main.c".into()), language: "c".into(), line: 4, ..Default::default() };
        let actions = extensions.run_command("hello.sign", &ctx).unwrap();
        assert!(matches!(&actions[0], Action::Insert(s) if s == "/* écrit dans main.c */"));

        let text = "int x; // TODO: rename\n\n/* FIXME leak */\n";
        let actions = extensions.fire("open", &Context { text: text.into(), ..Default::default() });
        let items = actions.iter().find_map(|a| match a {
            Action::Diagnostics { source, items } if source == "todo" => Some(items.clone()),
            _ => None,
        });
        let items = items.expect("todo42 underlines");
        assert_eq!(items.iter().map(|p| (p.line, p.severity.as_str())).collect::<Vec<_>>(), [(1, "warning"), (3, "error")]);
        assert_eq!(items[0].message, "TODO : rename");
    }

    #[test]
    fn cascade_is_off_until_turned_on_then_floats_what_is_typed_with_its_options() {
        use crate::config::ExtensionsSettings;
        let off = Extensions::load(None, &Default::default());
        let cascade = off.infos().find(|i| i.name == "cascade").expect("built in");
        assert!(!cascade.enabled && cascade.off_by_default);
        assert!(!off.listens("type"));

        let mut options = toml::Table::new();
        options.insert("size".into(), toml::Value::Integer(14));
        options.insert("color".into(), toml::Value::String("#ff8800".into()));
        // The wrong type: the default stays.
        options.insert("seconds".into(), toml::Value::String("long".into()));
        let settings = ExtensionsSettings {
            enabled: vec!["cascade".into()],
            options: [("cascade".to_string(), options)].into_iter().collect(),
            ..Default::default()
        };
        let mut on = Extensions::load(None, &settings);
        assert!(on.listens("type"));
        let info = on.infos().find(|i| i.name == "cascade").unwrap().clone();
        assert!(info.enabled && info.error.is_none(), "{:?}", info.error);
        let shown: Vec<(String, String, String)> =
            info.options.iter().map(|o| (o.key.clone(), o.default.shown(), o.value.shown())).collect();
        assert_eq!(
            shown,
            [
                ("color".to_string(), "primary".to_string(), "#ff8800".to_string()),
                ("rise".to_string(), "48".to_string(), "48".to_string()),
                ("seconds".to_string(), "1.2".to_string(), "1.2".to_string()),
                ("size".to_string(), "11".to_string(), "14".to_string()),
            ]
        );
        let typed = |s: &str| Context { typed: s.into(), ..Default::default() };
        let actions = on.fire("type", &typed("é"));
        match actions.as_slice() {
            [Action::Float(f)] => {
                assert_eq!((f.text.as_str(), f.size, f.color.as_str(), f.rise), ("é", 14., "#ff8800", 48.));
                assert!((f.seconds - 1.2).abs() < 1e-6);
            }
            other => panic!("{other:?}"),
        }
        assert!(on.fire("type", &typed(" ")).is_empty(), "a space does not rise");
        assert!(off.settings() != on.settings());
    }

    #[test]
    fn options_read_back_what_is_typed_in_their_field_by_type() {
        use super::OptionValue::*;
        assert_eq!(Number(1.).parse_like(" 2,5 "), Some(Number(2.5)));
        assert_eq!(Number(1.).parse_like("abc"), None);
        assert_eq!(Bool(true).parse_like("non"), Some(Bool(false)));
        assert_eq!(Text("a".into()).parse_like(" #fff "), Some(Text("#fff".into())));
        assert_eq!(Number(12.).shown(), "12");
        assert_eq!(Number(0.75).shown(), "0.75");
    }

    #[test]
    fn verdant_is_a_built_in_extension_that_can_be_turned_off() {
        let on = Extensions::load(None, &Default::default());
        assert_eq!(on.themes().len(), 1);
        assert!(on.first_error().is_none(), "the built-in extensions load: {:?}", on.first_error());
        for info in on.infos() {
            assert!(!info.guide.trim().is_empty() && !info.description.is_empty(), "{} has a description and a guide", info.name);
        }
        assert!(on.themes()[0].contains("name = \"Verdant\""));
        let off = Extensions::load(None, &crate::config::ExtensionsSettings { disabled: vec!["verdant".to_string()], ..Default::default() });
        assert!(off.themes().is_empty());
        assert!(!off.infos().find(|i| i.name == "verdant").unwrap().enabled);
    }
}
