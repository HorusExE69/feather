//! The user's configuration, in the config folder (`~/.config/feather` on
//! Linux, `~/Library/Application Support/feather` on macOS, `%APPDATA%\feather`
//! on Windows; `FEATHER_CONFIG_DIR` overrides it):
//!
//! - `settings.toml`: theme, fonts, autosave, indentation by language;
//! - `keymap.toml`: shortcuts on top of the defaults.
//!
//! Both are created, commented, on first launch, and reloaded while Feather
//! runs. A mistake (unknown key, unknown action) is reported with its line,
//! and the last valid configuration stays in use.

use crate::i18n::{t, tf};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::SystemTime,
};

use gpui_kit::{
    App, Global, KeyBinding, KeyBindingContextPredicate, NoAction, OperatingSystem, SharedString,
    Window, WindowAppearance, px,
    component::{Theme, ThemeConfig, ThemeMode, ThemeRegistry, input::TabSize},
};
use serde::Deserialize;

pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FEATHER_CONFIG_DIR") {
        return dir.into();
    }
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("feather")
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EditorSettings {
    pub font_family: String,
    pub font_size: f32,
    /// Milliseconds after the last keystroke; 0 turns autosave off.
    pub autosave_delay_ms: u64,
    pub accept_completion: AcceptCompletion,
    /// Arrows at the top and bottom of the code for errors out of sight.
    pub error_arrows: bool,
    /// Spaces (•) and tabs (⇥) shown: in the selection, always, never.
    pub whitespace: Whitespace,
    /// The selection's corners rounded.
    pub rounded_selection: bool,
    /// The bar above the code: the file, then the class and function the
    /// cursor is in.
    pub breadcrumbs: bool,
    /// Which tool formats Python (shift-alt-f).
    pub python_formatter: PythonFormatter,
}

/// Python's formatter. Auto: the first installed of autopep8 (PEP 8, what
/// flake8 checks), ruff and black.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PythonFormatter {
    #[default]
    Auto,
    Autopep8,
    Ruff,
    Black,
}

impl PythonFormatter {
    /// The tools to try, in order.
    pub fn tools(self) -> &'static [&'static str] {
        match self {
            Self::Auto => &["autopep8", "ruff", "black"],
            Self::Autopep8 => &["autopep8"],
            Self::Ruff => &["ruff"],
            Self::Black => &["black"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Whitespace {
    #[default]
    Selection,
    Always,
    Never,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font_family: "JetBrainsMono Nerd Font".into(),
            font_size: 13.,
            autosave_delay_ms: 1000,
            accept_completion: AcceptCompletion::default(),
            error_arrows: true,
            whitespace: Whitespace::default(),
            rounded_selection: true,
            breadcrumbs: true,
            python_formatter: PythonFormatter::default(),
        }
    }
}

/// Which key takes the proposal of the completion menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AcceptCompletion {
    /// Tab (or the key bound to editor::AcceptCompletion); Enter goes to
    /// the next line.
    #[default]
    Tab,
    Enter,
    Both,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TerminalSettings {
    pub font_family: String,
    pub font_size: f32,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self { font_family: "JetBrainsMono Nerd Font".into(), font_size: 13. }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct UiSettings {
    /// Text size of the interface; the theme's own when absent.
    pub font_size: Option<f32>,
    /// Zoom steps of the code (ctrl-= / ctrl-- / ctrl-0): each one adds 1 px
    /// to the editor's text only, kept between launches.
    pub zoom: i32,
    /// Opacity of the window's surfaces, 0.2 to 1 (opaque when absent).
    pub opacity: Option<f32>,
    /// Smooth wheel scrolling and gpui-kit's transitions (on when absent).
    pub animations: Option<bool>,
    /// "fr" (when absent), "en", or "system" (see i18n.rs).
    pub language: Option<String>,
}

impl UiSettings {
    pub fn animations(&self) -> bool {
        self.animations.unwrap_or(true)
    }
}

/// How open files are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TabMode {
    /// A tab per file.
    #[default]
    Normal,
    /// Like VSCode: a single click opens a preview tab (italic), replaced by
    /// the next preview until the file is edited or opened for good.
    Preview,
    /// No tab bar over the code: a strip on the side, opened on hover.
    Collapsed,
    /// The tab bar stays, but only the active file's tab shows its name: the
    /// others are thin slivers whose name shows while hovered.
    Compact,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct TabsSettings {
    pub mode: TabMode,
}

/// Whether a missing language server is installed by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AutoInstall {
    /// At the first file of its language.
    #[default]
    Always,
    /// Only when asked (palette: "Installer un serveur de langage").
    Ask,
    Never,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct SyncSettings {
    /// A private git repo holding the config folder (see sync.rs); none:
    /// no sync.
    pub repo: Option<String>,
}

impl SyncSettings {
    pub fn repo(&self) -> Option<&str> {
        self.repo.as_deref().map(str::trim).filter(|r| !r.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct ExtensionsSettings {
    /// Extensions turned off, by name.
    pub disabled: Vec<String>,
    /// Built-in extensions off by default that were turned on.
    pub enabled: Vec<String>,
    /// Each extension's settings (feather.options), by extension name.
    pub options: std::collections::BTreeMap<String, toml::Table>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct LspSettings {
    pub auto_install: AutoInstall,
}

/// `{ tabs = 4 }` or `{ spaces = 4 }`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Indent {
    pub tabs: Option<usize>,
    pub spaces: Option<usize>,
}

impl Indent {
    fn tab_size(self) -> Option<TabSize> {
        match (self.tabs, self.spaces) {
            (Some(n), None) => Some(TabSize { tab_size: n.clamp(1, 16), hard_tabs: true }),
            (None, Some(n)) => Some(TabSize { tab_size: n.clamp(1, 16), hard_tabs: false }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// "dark", "light", "system" (follows the system), or the name of a
    /// theme from the themes folder or built in, like "Verdant".
    pub theme: String,
    pub editor: EditorSettings,
    pub terminal: TerminalSettings,
    pub ui: UiSettings,
    pub tabs: TabsSettings,
    pub lsp: LspSettings,
    pub extensions: ExtensionsSettings,
    pub sync: SyncSettings,
    /// By language name ("c", "python"...), plus "default" for the others.
    pub indent: BTreeMap<String, Indent>,
}

impl Default for Settings {
    fn default() -> Self {
        let mut indent = BTreeMap::new();
        indent.insert("default".into(), Indent { tabs: Some(4), spaces: None });
        indent.insert("python".into(), Indent { tabs: None, spaces: Some(4) });
        Self {
            theme: "dark".into(),
            editor: EditorSettings::default(),
            terminal: TerminalSettings::default(),
            ui: UiSettings::default(),
            tabs: TabsSettings::default(),
            lsp: LspSettings::default(),
            extensions: ExtensionsSettings::default(),
            sync: SyncSettings::default(),
            indent,
        }
    }
}

impl Global for Settings {}

impl Settings {
    /// Parses settings.toml; a missing key keeps its default.
    pub fn parse(text: &str) -> Result<Self, String> {
        let settings: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        settings.checked()
    }

    /// settings.toml with a preset on top: each key the preset sets wins,
    /// the others keep settings.toml's value. A mistake names its file.
    pub fn layered(base: &str, preset: Option<(&str, &str)>) -> Result<Self, String> {
        let settings = Self::parse(base).map_err(|e| format!("settings.toml : {}", compact(&e)))?;
        let Some((name, text)) = preset else { return Ok(settings) };
        let file = format!("presets/{name}.toml");
        Self::parse(text).map_err(|e| format!("{file} : {}", compact(&e)))?;
        let mut table: toml::Table = toml::from_str(base).map_err(|e| e.to_string())?;
        let over: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
        // One level deep: a preset's [editor] font_size replaces that key
        // only, but its indent.c replaces settings.toml's indent.c whole.
        for (key, value) in over {
            match (table.get_mut(&key), value) {
                (Some(toml::Value::Table(section)), toml::Value::Table(values)) => section.extend(values),
                (_, value) => {
                    table.insert(key, value);
                }
            }
        }
        let settings: Self = toml::Value::Table(table).try_into().map_err(|e: toml::de::Error| format!("{file} : {e}"))?;
        settings.checked().map_err(|e| format!("{file} : {e}"))
    }

    fn checked(self) -> Result<Self, String> {
        let settings = self;
        for (language, indent) in &settings.indent {
            if indent.tab_size().is_none() {
                return Err(tf("indent.{} : il faut soit tabs, soit spaces (pas les deux)", &[language]));
            }
        }
        Ok(settings)
    }

    pub fn editor_font_size(&self) -> f32 {
        (self.editor.font_size + self.ui.zoom as f32).max(6.)
    }

    /// The terminal does not zoom: only the code does.
    pub fn terminal_font_size(&self) -> f32 {
        self.terminal.font_size.max(6.)
    }

    /// The indentation of a language: its own entry, else "default", else a
    /// tab of 4.
    pub fn indent(&self, language: &str) -> TabSize {
        let defaults = Settings::default();
        self.indent
            .get(language)
            .or_else(|| self.indent.get("default"))
            .or_else(|| defaults.indent.get(language))
            .and_then(|i| i.tab_size())
            .unwrap_or(TabSize { tab_size: 4, hard_tabs: true })
    }
}

/// keymap.toml: `"keys" = "action"` by section.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct KeymapFile {
    global: BTreeMap<String, String>,
    editor: BTreeMap<String, String>,
    terminal: BTreeMap<String, String>,
    explorer: BTreeMap<String, String>,
}

/// A section of keymap.toml and the key context it binds in.
const SECTIONS: &[(&str, Option<&str>)] =
    &[("global", None), ("editor", Some("EditorPanel")), ("terminal", Some("Terminal")), ("explorer", Some("Explorer"))];

/// One parsed line of keymap.toml.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserBinding {
    pub keys: String,
    /// `None` disables the keys (an empty action in the file).
    pub action: Option<String>,
    pub context: Option<&'static str>,
}

/// Parses keymap.toml. `mod-` becomes gpui's `secondary-` (Cmd on macOS,
/// Ctrl elsewhere).
pub fn parse_keymap(text: &str) -> Result<Vec<UserBinding>, String> {
    let file: KeymapFile = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut bindings = Vec::new();
    for (section, context) in SECTIONS {
        let entries = match *section {
            "global" => &file.global,
            "editor" => &file.editor,
            "terminal" => &file.terminal,
            _ => &file.explorer,
        };
        for (keys, action) in entries {
            let keys = keys
                .split(' ')
                .map(|stroke| stroke.replace("mod-", "secondary-"))
                .collect::<Vec<_>>()
                .join(" ");
            let action = (!action.trim().is_empty()).then(|| action.trim().to_string());
            bindings.push(UserBinding { keys, action, context: *context });
        }
    }
    Ok(bindings)
}

/// The keybindings registered at startup (gpui-kit's and Feather's
/// defaults), restored before applying keymap.toml on each reload.
pub struct BaseKeymap(pub Vec<KeyBinding>);

impl Global for BaseKeymap {}

impl BaseKeymap {
    pub fn capture(cx: &mut App) {
        let bindings: Vec<KeyBinding> = cx.key_bindings().borrow().bindings().cloned().collect();
        cx.set_global(BaseKeymap(bindings));
    }
}

/// Replaces the user's bindings: the base keymap, then keymap.toml.
pub fn apply_keymap(user: &[UserBinding], cx: &mut App) -> Result<(), String> {
    let mut bindings = Vec::with_capacity(user.len());
    for binding in user {
        let action = match &binding.action {
            None => Box::new(NoAction) as Box<dyn gpui_kit::Action>,
            Some(name) => cx.build_action(name, None).map_err(|_| tf("action inconnue « {} »", &[name]))?,
        };
        let context = binding
            .context
            .map(|c| KeyBindingContextPredicate::parse(c).map(Rc::new))
            .transpose()
            .map_err(|e| e.to_string())?;
        let key_binding = KeyBinding::load(&binding.keys, action, context, false, None, cx)
            .map_err(|_| tf("touches invalides « {} »", &[&binding.keys]))?;
        bindings.push(key_binding);
    }
    let base = cx.try_global::<BaseKeymap>().map(|b| b.0.clone()).unwrap_or_default();
    let from_extensions = extension_bindings(cx);
    cx.clear_key_bindings();
    cx.bind_keys(base);
    // Extensions' keys, then keymap.toml's, which always win.
    cx.bind_keys(from_extensions);
    cx.bind_keys(bindings);
    cx.set_global(LastUserBindings(user.to_vec()));
    Ok(())
}

/// keymap.toml's bindings last applied, to apply again with new extensions.
struct LastUserBindings(Vec<UserBinding>);

impl Global for LastUserBindings {}

/// The keys the enabled extensions give their commands.
fn extension_bindings(cx: &App) -> Vec<KeyBinding> {
    let Some(extensions) = cx.try_global::<crate::extensions::Extensions>() else { return Vec::new() };
    extensions
        .commands()
        .into_iter()
        .filter_map(|command| {
            let key = command.key?;
            let action = Box::new(crate::workspace::RunExtensionCommand { id: command.id });
            KeyBinding::load(&key, action, None, false, None, cx).ok()
        })
        .collect()
}

/// (Re)loads the extensions (built-in, and those of the config folder's
/// extensions/), then the themes and the keys that depend on them.
pub fn reload_extensions(cx: &mut App) {
    let dir = cx.try_global::<ConfigDir>().and_then(|d| d.0.clone()).map(|d| d.join("extensions"));
    let settings = cx.global::<Settings>().extensions.clone();
    let extensions = crate::extensions::Extensions::load(dir.as_deref(), &settings);
    cx.global_mut::<ConfigErrors>().extensions = extensions.first_error();
    cx.set_global(extensions);
    reload_themes(cx);
    let user = cx.try_global::<LastUserBindings>().map(|b| b.0.clone()).unwrap_or_default();
    let _ = apply_keymap(&user, cx);
}

pub const DEFAULT_SETTINGS: &str = r#"# Réglages de Feather. Rechargés dès que tu enregistres ce fichier.
# Une ligne absente ou supprimée garde sa valeur par défaut.
# Des variantes nommées vont dans presets/ : presets/speed.toml s'active avec
# `feather --speed` (palette : « Créer un preset »).

# Thème : "dark" (sombre), "light" (clair), "system" (suit le système),
# ou le nom d'un thème : "Verdant" est fourni, et tes thèmes vont dans le
# dossier themes/ à côté de ce fichier (voir themes/verdant.toml).
theme = "dark"

[editor]
font_family = "JetBrainsMono Nerd Font"
font_size = 13
# Sauvegarde automatique, en millisecondes après la dernière frappe.
# 0 la désactive (ctrl-s enregistre toujours).
autosave_delay_ms = 1000
# La touche qui prend la proposition de l'autocomplétion : "tab" (Entrée va
# alors à la ligne), "enter" ou "both". La touche de "tab" se change comme
# les autres raccourcis (action editor::AcceptCompletion).
accept_completion = "tab"
# Flèches en haut et en bas du code pour les erreurs hors de l'écran (plus
# à droite, plus loin). Palette : « Afficher ou masquer les flèches d'erreurs ».
error_arrows = true
# Les espaces (•) et les tabulations (⇥) visibles : "selection" (dans la
# sélection), "always" (partout) ou "never".
whitespace = "selection"
# Les coins de la sélection arrondis (false : carrés).
rounded_selection = true
# La barre au-dessus du code : le fichier, puis la classe et la fonction où
# est le curseur (un clic y va).
breadcrumbs = true
# Le formateur du Python (shift-alt-f) : "auto" (le premier installé de
# autopep8, ruff, black), "autopep8" (PEP 8, ce que vérifie flake8), "ruff"
# ou "black".
python_formatter = "auto"

[terminal]
font_family = "JetBrainsMono Nerd Font"
font_size = 13

[ui]
# Taille du texte de l'interface (onglets, explorateur, palette).
# font_size = 14
# Zoom du code (ctrl-= / ctrl-- / ctrl-0) : chaque cran ajoute 1 px au texte
# de l'éditeur seulement (pas à l'interface ni au terminal).
zoom = 0
# Transparence de la fenêtre : de 0.2 (très transparente) à 1 (opaque). Les
# menus et la palette restent opaques.
# opacity = 0.9
# Animations (curseur, régions et défilement fluides, transitions des menus) : false
# pour tout couper.
# animations = false
# Langue de l'interface : "fr", "en" (anglais) ou "system" (celle du système).
# language = "fr"

[tabs]
# Onglets : "normal" (un onglet par fichier), "preview" (comme VSCode : un
# clic simple ouvre un aperçu, remplacé par le suivant tant que tu ne modifies
# pas le fichier ou ne double-cliques pas dessus), "collapsed" (pas de
# barre d'onglets : une bande sur le côté, qui s'ouvre au survol) ou "compact"
# (la barre reste, mais seul l'onglet actif montre son nom : les autres sont
# de fines barres qui affichent le leur au survol).
# ctrl-tab / ctrl-shift-tab passent d'un fichier à l'autre dans tous les modes.
mode = "normal"

[lsp]
# Serveurs de langage (autocomplétion, erreurs) : "always" les installe tout
# seuls au premier fichier de leur langage (sans sudo, dans le dossier de
# données de Feather), "ask" seulement quand tu le demandes (palette :
# « Installer un serveur de langage », ou Réglages → Serveurs de langage),
# "never" jamais.
auto_install = "always"

[extensions]
# Les extensions coupées, par nom (Réglages → Extensions). Les tiennes vont
# dans le dossier extensions/ à côté de ce fichier : extensions/nom.lua, ou
# extensions/nom/init.lua (avec ses thèmes dans extensions/nom/themes/).
disabled = []
# Les extensions fournies coupées au départ (cascade) qui ont été allumées.
enabled = []
# Les réglages d'une extension (sa page dans Réglages → Extensions), par
# exemple :
# [extensions.options.cascade]
# size = 12
# color = "keyword"   (ou une couleur en hexadécimal, #rrggbb)

[sync]
# Synchronisation de la config entre tes machines : un dépôt git privé (vide
# au départ), avec ta clé SSH. Feather y envoie ce dossier (réglages,
# raccourcis, presets, thèmes, extensions) 30 s après chaque modification et
# le récupère au lancement. Sur une autre machine, la config du dépôt
# remplace la sienne (l'ancienne est gardée de côté).
# repo = "git@github.com:toi/feather-config.git"

# Indentation par langage : { tabs = 4 } ou { spaces = 4 }.
# "default" vaut pour tous les langages sans ligne à eux.
# Noms : c, cpp, python, rust, bash, make, markdown, toml, text.
[indent]
default = { tabs = 4 }
python = { spaces = 4 }
"#;

/// keymap.toml as created on first launch: the sections, with every default
/// shortcut of Feather's own actions as a commented example.
pub fn default_keymap(cx: &App) -> String {
    let mut text = String::from(
        "# Raccourcis de Feather, en plus de ceux par défaut : en cas de conflit,\n\
         # ceux d'ici gagnent. Rechargés dès que tu enregistres ce fichier.\n\
         #\n\
         # Format : \"touches\" = \"action\". \"mod\" vaut Cmd sur macOS et Ctrl ailleurs.\n\
         # Un raccourci en deux temps s'écrit avec un espace : \"ctrl-k z\".\n\
         # Une action vide désactive le raccourci par défaut : \"ctrl-b\" = \"\".\n\
         # Pour activer une ligne d'exemple, enlève le # devant.\n",
    );
    for (section, context) in SECTIONS {
        text.push_str(&format!("\n[{section}]\n"));
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        let mut lines: Vec<String> = keymap
            .bindings()
            .filter(|b| {
                let name = b.action().name();
                let ours = ["feather::", "editor::", "explorer::"].iter().any(|p| name.starts_with(p));
                let same_context = match (context, b.predicate()) {
                    (None, None) => true,
                    (Some(c), Some(p)) => p.to_string() == *c,
                    _ => false,
                };
                ours && same_context
            })
            .map(|b| {
                let keys = b.keystrokes().iter().map(|k| k.unparse(host_os())).collect::<Vec<_>>().join(" ");
                format!("# \"{keys}\" = \"{}\"\n", b.action().name())
            })
            .collect();
        lines.sort();
        lines.dedup();
        text.extend(lines);
    }
    text
}

pub fn host_os() -> OperatingSystem {
    if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else if cfg!(target_os = "windows") {
        OperatingSystem::Windows
    } else {
        OperatingSystem::Linux
    }
}

/// Creates the config folder and the two files when they are missing.
pub fn ensure_files(dir: &Path, cx: &App) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let settings = dir.join("settings.toml");
    if !settings.exists() {
        std::fs::write(&settings, DEFAULT_SETTINGS)?;
    }
    let keymap = dir.join("keymap.toml");
    if !keymap.exists() {
        std::fs::write(&keymap, default_keymap(cx))?;
    }
    std::fs::create_dir_all(dir.join("themes"))?;
    std::fs::create_dir_all(dir.join("extensions"))?;
    let mut known = PREVIOUS_VERDANTS.to_vec();
    known.push(fingerprint(BUILTIN_THEMES[0].as_bytes()));
    remove_verdant_copy(&dir.join("themes"), &known)
}

/// Verdant is an extension now (Réglages → Extensions turns it off). The
/// copy earlier versions put in themes/ would bring it back regardless:
/// gone, unless it was edited (then it is the user's own theme).
fn remove_verdant_copy(themes: &Path, known: &[u64]) -> std::io::Result<()> {
    let copy = themes.join("verdant.toml");
    if std::fs::read(&copy).is_ok_and(|text| known.contains(&fingerprint(&text))) {
        std::fs::remove_file(&copy)?;
    }
    Ok(())
}

/// The fingerprints of the earlier built-in Verdants. When changing
/// themes/verdant.toml, add the old file's fingerprint here.
const PREVIOUS_VERDANTS: &[u64] = &[
    0x214c_846a_67c4_3400, // 76bc3b3: the first one (invisible selection)
];

/// FNV-1a: stable from one Rust version to the next, unlike std's hasher.
pub(crate) fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

/// The last problem found in each file, shown in the status bar until fixed.
#[derive(Default)]
pub struct ConfigErrors {
    pub settings: Option<String>,
    pub keymap: Option<String>,
    pub themes: Option<String>,
    pub extensions: Option<String>,
    pub sync: Option<String>,
}

impl Global for ConfigErrors {}

impl ConfigErrors {
    pub fn first(&self) -> Option<&str> {
        self.settings.as_deref().or(self.keymap.as_deref()).or(self.themes.as_deref()).or(self.extensions.as_deref()).or(self.sync.as_deref())
    }
}

/// A TOML error on one line: "where" and "what", without the source excerpt.
fn compact(error: &str) -> String {
    let lines: Vec<&str> = error.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    match (lines.first(), lines.last()) {
        (Some(first), Some(last)) if first != last && !last.starts_with('|') && !last.starts_with('^') => {
            format!("{first} : {last}")
        }
        (Some(first), _) => first.to_string(),
        _ => error.to_string(),
    }
}

/// Loads both files at startup (writing them first if missing). Tests run
/// on the defaults and never touch the user's files.
pub fn load(cx: &mut App) {
    let original = f32::from(Theme::global(cx).font_size);
    cx.set_global(UiDefaults(original));
    cx.set_global(Settings::default());
    cx.set_global(ConfigErrors::default());
    if cfg!(test) {
        cx.set_global(ConfigDir(None));
        reload_extensions(cx);
        return;
    }
    let dir = config_dir();
    cx.set_global(ConfigDir(Some(dir.clone())));
    if let Err(e) = ensure_files(&dir, cx) {
        cx.global_mut::<ConfigErrors>().settings = Some(format!("{} : {e}", dir.display()));
        return;
    }
    reload_settings(&dir, cx);
    reload_keymap(&dir, cx);
    reload_extensions(cx);
}

/// Rereads settings.toml. True when the settings changed; on a mistake the
/// previous settings stay and the error is recorded.
pub fn reload_settings(dir: &Path, cx: &mut App) -> bool {
    let preset = active_preset(cx).map(str::to_string);
    let result = std::fs::read_to_string(dir.join("settings.toml"))
        .map_err(|e| format!("settings.toml : {e}"))
        .and_then(|base| {
            let preset = match &preset {
                Some(name) => Some((
                    name.as_str(),
                    std::fs::read_to_string(preset_path(dir, name)).map_err(|e| format!("presets/{name}.toml : {e}"))?,
                )),
                None => None,
            };
            Settings::layered(&base, preset.as_ref().map(|(n, t)| (*n, t.as_str())))
        });
    match result {
        Ok(settings) => {
            cx.global_mut::<ConfigErrors>().settings = None;
            if cx.global::<Settings>() != &settings {
                cx.set_global(settings);
                return true;
            }
        }
        Err(e) => cx.global_mut::<ConfigErrors>().settings = Some(e),
    }
    false
}

/// The preset Feather was started with (`feather --speed`), if any. Set
/// before [`load`].
pub struct ActivePreset(pub Option<String>);

impl Global for ActivePreset {}

pub fn active_preset(cx: &App) -> Option<&str> {
    cx.try_global::<ActivePreset>().and_then(|p| p.0.as_deref())
}

/// Options of Feather itself: no preset may take their name.
pub const RESERVED_FLAGS: &[&str] = &["version", "bench", "help", "new-window", "add", "install", "preset", "check", "dump-api"];

/// A preset's name is its command-line option: lowercase letters, digits,
/// `-` and `_`, starting with a letter or a digit.
pub fn check_preset_name(name: &str) -> Result<(), String> {
    let valid = name.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if !valid {
        return Err(tf("« {} » : un preset s'appelle en minuscules, chiffres, - ou _ (ex. speed)", &[name]));
    }
    if RESERVED_FLAGS.contains(&name) {
        return Err(tf("« {} » est déjà une option de Feather (--{})", &[name, name]));
    }
    Ok(())
}

/// The config folder in use: none in tests, which write no file.
pub fn loaded_dir(cx: &App) -> Option<PathBuf> {
    cx.try_global::<ConfigDir>().and_then(|d| d.0.clone())
}

pub fn preset_path(dir: &Path, name: &str) -> PathBuf {
    dir.join("presets").join(format!("{name}.toml"))
}

/// The presets of the config folder (presets/*.toml), sorted by name.
pub fn list_presets(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join("presets"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "toml"))
                .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                .filter(|name| check_preset_name(name).is_ok())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

const PRESET_TEMPLATE: &str = r#"# Preset « {name} » : `feather --{name} dossier` ouvre Feather avec ces réglages.
# Même format que settings.toml, mais seulement ce qui change : chaque clé
# d'ici remplace celle de settings.toml, les autres restent. Rechargé dès
# que tu enregistres. Avec ce preset actif, les réglages modifiés depuis
# l'interface (et le zoom) s'enregistrent ici.
#
# Exemple, enlève les # pour l'activer :
#
# theme = "light"
#
# [editor]
# font_size = 15
#
# [tabs]
# mode = "compact"
"#;

/// Creates presets/<name>.toml from a commented example (an existing one is
/// kept) and returns its path.
pub fn create_preset(name: &str, cx: &App) -> Result<PathBuf, String> {
    check_preset_name(name)?;
    let dir = loaded_dir(cx).ok_or("pas de dossier de config")?;
    let path = preset_path(&dir, name);
    if !path.exists() {
        std::fs::create_dir_all(dir.join("presets")).map_err(|e| e.to_string())?;
        std::fs::write(&path, PRESET_TEMPLATE.replace("{name}", name)).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

/// Rereads keymap.toml and rebinds; on a mistake the previous bindings stay.
pub fn reload_keymap(dir: &Path, cx: &mut App) {
    let result = std::fs::read_to_string(dir.join("keymap.toml"))
        .map_err(|e| e.to_string())
        .and_then(|text| parse_keymap(&text))
        .and_then(|bindings| apply_keymap(&bindings, cx));
    cx.global_mut::<ConfigErrors>().keymap = result.err().map(|e| format!("keymap.toml : {}", compact(&e)));
}

/// Themes shipped inside Feather.
const BUILTIN_THEMES: &[&str] = &[include_str!("../themes/verdant.toml")];

/// Every theme that can be picked by name: the built-in ones, then the
/// themes folder's (a file with the same name replaces a built-in theme).
#[derive(Default)]
pub struct Themes(pub Vec<Rc<ThemeConfig>>);

impl Global for Themes {}

impl Themes {
    pub fn find(&self, name: &str) -> Option<&Rc<ThemeConfig>> {
        self.0.iter().find(|t| t.name.as_ref().eq_ignore_ascii_case(name))
    }

    pub fn names(&self) -> Vec<SharedString> {
        self.0.iter().map(|t| t.name.clone()).collect()
    }
}

/// A theme file: gpui-kit's theme format, in TOML; every key is optional.
pub fn parse_theme(text: &str) -> Result<ThemeConfig, String> {
    let theme: ThemeConfig = toml::from_str(text).map_err(|e| e.to_string())?;
    if theme.name.is_empty() {
        return Err(t("il manque name = \"…\"").into());
    }
    Ok(theme)
}

/// Reloads the built-in themes and the themes folder's; a broken file is
/// skipped and reported.
pub fn reload_themes(cx: &mut App) {
    // The enabled extensions' themes (Verdant is one), then the folder's.
    let from_extensions = cx.try_global::<crate::extensions::Extensions>().map(|e| e.themes()).unwrap_or_default();
    let mut themes: Vec<Rc<ThemeConfig>> =
        from_extensions.iter().filter_map(|text| parse_theme(text).ok()).map(Rc::new).collect();
    let mut error = None;
    if let Some(dir) = cx.try_global::<ConfigDir>().and_then(|d| d.0.clone()) {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join("themes"))
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect())
            .unwrap_or_default();
        files.sort();
        for path in files {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| parse_theme(&t)) {
                Ok(theme) => {
                    themes.retain(|t| !t.name.as_ref().eq_ignore_ascii_case(&theme.name));
                    themes.push(Rc::new(theme));
                }
                Err(e) => error = Some(format!("themes/{name} : {}", compact(&e))),
            }
        }
    }
    cx.set_global(Themes(themes));
    cx.global_mut::<ConfigErrors>().themes = error;
}

/// The see-through window's one background ([ui] opacity), painted by the
/// workspace under everything; `None` when the window is opaque.
pub struct WindowTint(pub Option<gpui_kit::Hsla>);

impl Global for WindowTint {}

/// Applies the theme and the fonts of the settings. With "system", the
/// window's appearance decides (dark until there is a window).
pub fn apply_theme(window: Option<&mut Window>, cx: &mut App) {
    let settings = cx.global::<Settings>().clone();
    let system_dark = window
        .as_ref()
        .map(|w| matches!(w.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark))
        .unwrap_or(true);
    let custom = cx.try_global::<Themes>().and_then(|t| t.find(&settings.theme)).cloned();
    let (default_dark, default_light) = {
        let registry = ThemeRegistry::global(cx);
        (registry.default_dark_theme().clone(), registry.default_light_theme().clone())
    };
    let mut unknown = false;
    let mode = {
        let theme = Theme::global_mut(cx);
        // Back to the defaults, then the chosen theme on top.
        theme.dark_theme = default_dark;
        theme.light_theme = default_light;
        match settings.theme.as_str() {
            "dark" => ThemeMode::Dark,
            "light" => ThemeMode::Light,
            "system" => if system_dark { ThemeMode::Dark } else { ThemeMode::Light },
            _ => match custom {
                Some(config) => {
                    if config.mode.is_dark() {
                        theme.dark_theme = config.clone();
                    } else {
                        theme.light_theme = config.clone();
                    }
                    config.mode
                }
                None => {
                    unknown = true;
                    ThemeMode::Dark
                }
            },
        }
    };
    if unknown {
        cx.global_mut::<ConfigErrors>().settings =
            Some(tf("settings.toml : thème inconnu « {} » (sombre à la place)", &[&settings.theme]));
    }
    Theme::change(mode, None, cx);
    cx.set_reduce_motion(!settings.ui.animations());
    crate::i18n::set(crate::i18n::Lang::from_setting(settings.ui.language.as_deref().unwrap_or("fr")));
    let ui_size = settings.ui.font_size.unwrap_or(ui_default_font_size(cx)).max(8.);
    let theme = Theme::global_mut(cx);
    theme.mono_font_family = settings.editor.font_family.clone().into();
    theme.mono_font_size = px(settings.editor_font_size());
    // Always from the theme's original size (captured at startup): starting
    // from the current one would pile every change onto the previous ones.
    theme.font_size = px(ui_size);

    // Transparency: the big surfaces see-through, menus and palette not.
    // Through Theme::update, which carries the colors over to the theme's
    // tokens and to the base layer (editing the colors alone left them
    // opaque there).
    let opacity = settings.ui.opacity.unwrap_or(1.).clamp(0.2, 1.);
    if opacity < 1. {
        // One layer carries the opacity: the workspace paints WindowTint
        // under everything. The theme's background (which several layers of
        // gpui-kit paint, stacking up to nearly opaque) and the content
        // surfaces become clear.
        let mut tint = Theme::global(cx).colors.background;
        tint.a *= opacity;
        cx.set_global(WindowTint(Some(tint)));
        Theme::update(cx, |theme| {
            let c = &mut theme.colors;
            c.background.a = 0.;
            // Bars too: gpui-kit also paints panels with the tab bar's color.
            for color in [
                &mut c.tab_active,
                &mut c.sidebar,
                &mut c.list,
                &mut c.table,
                &mut c.accordion,
                &mut c.tab_bar,
                &mut c.tab,
                &mut c.title_bar,
                &mut c.status_bar,
            ] {
                color.a = 0.;
            }
            let highlight = std::sync::Arc::make_mut(&mut theme.highlight_theme);
            for color in [&mut highlight.style.editor_background, &mut highlight.style.editor_gutter_background]
                .into_iter()
                .flatten()
            {
                color.a = 0.;
            }
        });
    }
    if opacity >= 1. {
        cx.set_global(WindowTint(None));
    }
    if let Some(window) = window {
        window.set_background_appearance(if opacity < 1. {
            gpui_kit::WindowBackgroundAppearance::Transparent
        } else {
            gpui_kit::WindowBackgroundAppearance::Opaque
        });
    }
}

/// The interface text size of the theme before any setting touched it.
pub struct UiDefaults(pub f32);

impl Global for UiDefaults {}

pub fn ui_default_font_size(cx: &App) -> f32 {
    cx.try_global::<UiDefaults>().map(|d| d.0).unwrap_or(16.)
}

/// Where settings.toml lives; `None` in tests, where changes stay in memory.
pub struct ConfigDir(pub Option<PathBuf>);

impl Global for ConfigDir {}

/// Changes one setting, as from the settings page: written into
/// settings.toml (keeping its comments and layout), then reread, so the file
/// stays the only source of truth. `keys` is the TOML path, like
/// `["editor", "font_size"]`.
///
/// With a preset active, the change goes into the preset's file instead.
pub fn set_setting(keys: &[&str], value: toml_edit::Item, cx: &mut App) -> Result<(), String> {
    let dir = cx.try_global::<ConfigDir>().and_then(|d| d.0.clone());
    let preset = active_preset(cx).map(str::to_string);
    let read_base = |cx: &App| match &dir {
        Some(d) => std::fs::read_to_string(d.join("settings.toml")).unwrap_or_else(|_| DEFAULT_SETTINGS.to_string()),
        None => cx.try_global::<SettingsText>().map(|t| t.0.clone()).unwrap_or_else(|| DEFAULT_SETTINGS.to_string()),
    };
    let read_preset = |name: &str, cx: &App| match &dir {
        Some(d) => std::fs::read_to_string(preset_path(d, name)).unwrap_or_default(),
        None => cx.try_global::<PresetText>().map(|t| t.0.clone()).unwrap_or_default(),
    };
    let base = read_base(cx);
    let preset_text = preset.as_deref().map(|name| read_preset(name, cx));
    let (new_base, new_preset) = match &preset_text {
        Some(text) => (base, Some(edit_toml(text, keys, value)?)),
        None => (edit_toml(&base, keys, value)?, None),
    };
    let settings = Settings::layered(&new_base, preset.as_deref().zip(new_preset.as_deref()))?;
    match (&dir, &preset, new_preset) {
        (Some(d), Some(name), Some(text)) => std::fs::write(preset_path(d, name), text).map_err(|e| e.to_string())?,
        (Some(d), _, _) => std::fs::write(d.join("settings.toml"), &new_base).map_err(|e| e.to_string())?,
        (None, Some(_), Some(text)) => cx.set_global(PresetText(text)),
        (None, _, _) => cx.set_global(SettingsText(new_base)),
    }
    if cx.global::<Settings>() != &settings {
        cx.set_global(settings);
    }
    cx.global_mut::<ConfigErrors>().settings = None;
    Ok(())
}

/// A keymap.toml section and its key context.
pub fn section_of_context(context: Option<&str>) -> &'static str {
    SECTIONS.iter().find(|(_, c)| *c == context).map(|(s, _)| *s).unwrap_or("global")
}

fn context_of_section(section: &str) -> Option<&'static str> {
    SECTIONS.iter().find(|(s, _)| *s == section).and_then(|(_, c)| *c)
}

/// The default binding of an action (from the startup keymap): its section
/// in keymap.toml and its keys.
pub fn default_binding(action: &str, cx: &App) -> Option<(&'static str, String)> {
    let base = cx.try_global::<BaseKeymap>()?;
    base.0.iter().rev().find(|b| b.action().name() == action).map(|b| {
        let context = b.predicate().map(|p| p.to_string());
        let keys = b.keystrokes().iter().map(|k| k.unparse(host_os())).collect::<Vec<_>>().join(" ");
        (section_of_context(context.as_deref()), keys)
    })
}

/// The keys an action has now, after keymap.toml: its own line there, else
/// its default unless keymap.toml disables it. `None` for no shortcut.
pub fn current_keys(action: &str, section: &str, cx: &App) -> Option<String> {
    let text = keymap_text(cx);
    let user = parse_keymap(&text).unwrap_or_default();
    let context = context_of_section(section);
    let in_section = |b: &&UserBinding| b.context == context;
    if let Some(b) = user.iter().filter(in_section).find(|b| b.action.as_deref() == Some(action)) {
        return Some(b.keys.replace("secondary-", "mod-"));
    }
    let (_, keys) = default_binding(action, cx)?;
    let disabled = user.iter().filter(in_section).any(|b| b.action.is_none() && b.keys == keys);
    (!disabled).then_some(keys)
}

/// Whether keymap.toml changes this action's shortcut.
pub fn is_rebound(action: &str, section: &str, cx: &App) -> bool {
    let user = parse_keymap(&keymap_text(cx)).unwrap_or_default();
    let context = context_of_section(section);
    let default = default_binding(action, cx).map(|(_, k)| k);
    user.iter().filter(|b| b.context == context).any(|b| {
        b.action.as_deref() == Some(action) || (b.action.is_none() && Some(&b.keys) == default.as_ref())
    })
}

/// Gives an action new keys, as from the settings page: its line in
/// keymap.toml, and its default keys disabled (comments kept).
pub fn rebind(action: &str, section: &str, keys: &str, cx: &mut App) -> Result<(), String> {
    let default = default_binding(action, cx).map(|(_, k)| k);
    edit_keymap(section, cx, |table| {
        table.retain(|_, item| item.as_str() != Some(action));
        if let Some(default) = default.filter(|d| d != keys) {
            table.insert(&default, toml_edit::value(""));
        }
        table.insert(keys, toml_edit::value(action));
    })
}

/// Back to an action's default keys.
pub fn reset_binding(action: &str, section: &str, cx: &mut App) -> Result<(), String> {
    let default = default_binding(action, cx).map(|(_, k)| k);
    edit_keymap(section, cx, |table| {
        table.retain(|keys, item| {
            let mine = item.as_str() == Some(action);
            let disables_default = item.as_str() == Some("") && Some(keys) == default.as_deref();
            !mine && !disables_default
        });
    })
}

fn keymap_text(cx: &App) -> String {
    match cx.try_global::<ConfigDir>().and_then(|d| d.0.clone()) {
        Some(dir) => std::fs::read_to_string(dir.join("keymap.toml")).unwrap_or_default(),
        None => cx.try_global::<KeymapText>().map(|t| t.0.clone()).unwrap_or_default(),
    }
}

/// Edits one section of keymap.toml, writes it, and applies it.
fn edit_keymap(section: &str, cx: &mut App, edit: impl FnOnce(&mut toml_edit::Table)) -> Result<(), String> {
    let text = keymap_text(cx);
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let entry = doc.as_table_mut().entry(section).or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
    let table = entry.as_table_mut().ok_or_else(|| tf("[{}] n'est pas une section", &[section]))?;
    edit(table);
    let new_text = doc.to_string();
    let bindings = parse_keymap(&new_text)?;
    apply_keymap(&bindings, cx)?;
    match cx.try_global::<ConfigDir>().and_then(|d| d.0.clone()) {
        Some(dir) => std::fs::write(dir.join("keymap.toml"), &new_text).map_err(|e| e.to_string())?,
        None => cx.set_global(KeymapText(new_text)),
    }
    cx.global_mut::<ConfigErrors>().keymap = None;
    Ok(())
}

/// In tests (no config folder), keymap.toml kept in memory.
struct KeymapText(String);

impl Global for KeymapText {}

/// In tests (no config folder), the settings file kept in memory.
pub(crate) struct SettingsText(pub String);

impl Global for SettingsText {}

/// The active preset's text, in tests (they write no file).
pub(crate) struct PresetText(pub String);

impl Global for PresetText {}

/// Sets `keys` to `value` in a TOML document, creating tables as needed,
/// without touching the rest of the text.
pub fn edit_toml(text: &str, keys: &[&str], value: toml_edit::Item) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let (last, tables) = keys.split_last().ok_or("empty key")?;
    let mut table = doc.as_table_mut();
    for key in tables {
        let entry = table.entry(key).or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
        table = entry.as_table_mut().ok_or_else(|| tf("{} n'est pas une table", &[key]))?;
    }
    // Replace the value only: the key keeps the comments attached to it.
    match table.entry(last) {
        toml_edit::Entry::Occupied(mut entry) => *entry.get_mut() = value,
        toml_edit::Entry::Vacant(entry) => {
            entry.insert(value);
        }
    }
    Ok(doc.to_string())
}

/// Notices when a folder's files change (added, removed or modified).
#[derive(Default)]
/// Notices when anything changes in a folder, down to two levels (an
/// extension's init.lua and its themes).
pub struct TreeWatch {
    seen: Vec<(PathBuf, Option<SystemTime>)>,
}

impl TreeWatch {
    pub fn changed(&mut self, dir: &Path) -> bool {
        let mut now = Vec::new();
        let mut stack = vec![(dir.to_path_buf(), 0)];
        while let Some((current, depth)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&current) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                now.push((path.clone(), entry.metadata().and_then(|m| m.modified()).ok()));
                if depth < 2 && path.is_dir() {
                    stack.push((path, depth + 1));
                }
            }
        }
        now.sort();
        let changed = now != self.seen;
        self.seen = now;
        changed
    }
}

#[derive(Default)]
pub struct FolderWatch {
    seen: Vec<(PathBuf, Option<SystemTime>)>,
}

impl FolderWatch {
    pub fn changed(&mut self, dir: &Path) -> bool {
        let mut now: Vec<(PathBuf, Option<SystemTime>)> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten().map(|e| (e.path(), e.metadata().and_then(|m| m.modified()).ok())).collect()
            })
            .unwrap_or_default();
        now.sort();
        let changed = now != self.seen;
        self.seen = now;
        changed
    }
}

/// Notices when a file changes, by its modification time.
#[derive(Default)]
pub struct FileWatch {
    seen: Option<SystemTime>,
}

impl FileWatch {
    /// True on the first call and whenever the file changed since.
    pub fn changed(&mut self, path: &Path) -> bool {
        let now = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let changed = now != self.seen || self.seen.is_none();
        self.seen = now;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_file_parses_to_the_defaults() {
        assert_eq!(Settings::parse(DEFAULT_SETTINGS).unwrap(), Settings::default());
        assert_eq!(Settings::parse("").unwrap(), Settings::default(), "every key is optional");
    }

    #[test]
    fn mistakes_are_reported_with_their_line() {
        let err = Settings::parse("theme = \"dark\"\n[editor]\nfontsize = 12\n").unwrap_err();
        assert!(err.contains("line 3") && err.contains("fontsize"), "{err}");
        let err = Settings::parse("theme = 3").unwrap_err();
        assert!(err.contains("line 1"), "{err}");
        let err = Settings::parse("[indent]\nc = { tabs = 4, spaces = 4 }").unwrap_err();
        assert!(err.contains("indent.c"), "{err}");
    }

    #[test]
    fn indentation_by_language() {
        let pair = |t: TabSize| (t.tab_size, t.hard_tabs);
        let s = Settings::parse("[indent]\ndefault = { spaces = 2 }\nc = { tabs = 8 }").unwrap();
        assert_eq!(pair(s.indent("c")), (8, true));
        assert_eq!(pair(s.indent("rust")), (2, false));
        let d = Settings::default();
        assert_eq!(pair(d.indent("python")), (4, false));
        assert_eq!(pair(d.indent("c")), (4, true));
    }

    #[test]
    fn editing_keeps_comments_and_layout() {
        let text = "# Mon thème préféré\ntheme = \"dark\"\n\n[editor]\n# taille\nfont_size = 13\n";
        let out = edit_toml(text, &["editor", "font_size"], toml_edit::value(15)).unwrap();
        assert_eq!(out, text.replace("font_size = 13", "font_size = 15"));
        let out = edit_toml(text, &["indent", "c"], toml_edit::value(toml_edit::InlineTable::new())).unwrap();
        assert!(out.starts_with(text) && out.contains("[indent]"), "{out}");
    }

    #[test]
    fn zoom_adds_to_the_code_only() {
        let s = Settings::parse("[editor]\nfont_size = 13\n[terminal]\nfont_size = 12\n[ui]\nzoom = 2\n").unwrap();
        assert_eq!((s.editor_font_size(), s.terminal_font_size()), (15., 12.), "only the code zooms");
    }

    #[test]
    fn an_untouched_verdant_copy_goes_and_an_edited_one_stays() {
        assert!(!PREVIOUS_VERDANTS.contains(&fingerprint(BUILTIN_THEMES[0].as_bytes())), "the current one is not old");
        let dir = std::env::temp_dir().join(format!("feather-test-verdant-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("verdant.toml");
        let known = [fingerprint(b"an older verdant")];

        std::fs::write(&copy, "an older verdant, edited").unwrap();
        remove_verdant_copy(&dir, &known).unwrap();
        assert!(copy.exists(), "an edited copy is the user's theme");

        std::fs::write(&copy, "an older verdant").unwrap();
        remove_verdant_copy(&dir, &known).unwrap();
        assert!(!copy.exists(), "an untouched copy goes: the extension brings Verdant");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_preset_replaces_only_the_keys_it_sets() {
        let base = "theme = \"dark\"\n[editor]\nfont_size = 13\nfont_family = \"Mono\"\n[indent]\nc = { tabs = 4 }\n";
        let preset = "[editor]\nfont_size = 16\n[indent]\nc = { spaces = 2 }\n";
        let settings = Settings::layered(base, Some(("speed", preset))).unwrap();
        assert_eq!(settings.editor.font_size, 16.);
        assert_eq!(settings.editor.font_family, "Mono", "the rest of [editor] stays");
        assert_eq!(settings.theme, "dark");
        let c = settings.indent["c"];
        assert_eq!((c.tabs, c.spaces), (None, Some(2)), "indent.c replaced whole, not mixed");
        assert_eq!(Settings::layered(base, None).unwrap().editor.font_size, 13.);
    }

    #[test]
    fn a_mistake_names_its_file() {
        let err = Settings::layered("", Some(("speed", "[editor]\nfontsize = 12\n"))).unwrap_err();
        assert!(err.starts_with("presets/speed.toml") && err.contains("fontsize"), "{err}");
        let err = Settings::layered("theme = 3", Some(("speed", ""))).unwrap_err();
        assert!(err.starts_with("settings.toml"), "{err}");
    }

    #[test]
    fn a_preset_name_must_make_an_option() {
        for name in ["speed", "exam-42", "c_only"] {
            assert!(check_preset_name(name).is_ok(), "{name}");
        }
        for name in ["", "Speed", "-x", "a b", "help", "version"] {
            assert!(check_preset_name(name).is_err(), "{name}");
        }
        let dir = std::env::temp_dir().join(format!("feather-test-presets-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("presets")).unwrap();
        for file in ["speed.toml", "exam.toml", "Bad Name.toml", "notes.txt"] {
            std::fs::write(dir.join("presets").join(file), "").unwrap();
        }
        assert_eq!(list_presets(&dir), ["exam", "speed"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_preset_template_parses_and_names_its_option() {
        let text = PRESET_TEMPLATE.replace("{name}", "speed");
        assert!(text.contains("feather --speed"));
        assert_eq!(Settings::parse(&text).unwrap(), Settings::default(), "only comments");
    }

    #[test]
    fn the_built_in_themes_parse() {
        for text in BUILTIN_THEMES {
            let theme = parse_theme(text).unwrap();
            assert!(!theme.name.is_empty());
        }
        assert_eq!(parse_theme(BUILTIN_THEMES[0]).unwrap().name.as_ref(), "Verdant");
        assert!(parse_theme("mode = \"dark\"").unwrap_err().contains("name"));
    }

    #[test]
    fn toml_errors_fit_on_one_line() {
        let err = Settings::parse("[editor]\nfontsize = 12\n").unwrap_err();
        let short = compact(&err);
        assert!(!short.contains('\n') && short.contains("line 2") && short.contains("fontsize"), "{short}");
    }

    #[test]
    fn keymap_sections_mod_and_unbinding() {
        let bindings = parse_keymap(
            "[global]\n\"mod-p\" = \"feather::OpenFileFinder\"\n\"ctrl-b\" = \"\"\n\
             [editor]\n\"ctrl-k mod-c\" = \"editor::ToggleComment\"\n",
        )
        .unwrap();
        assert_eq!(
            bindings,
            vec![
                UserBinding { keys: "ctrl-b".into(), action: None, context: None },
                UserBinding { keys: "secondary-p".into(), action: Some("feather::OpenFileFinder".into()), context: None },
                UserBinding {
                    keys: "ctrl-k secondary-c".into(),
                    action: Some("editor::ToggleComment".into()),
                    context: Some("EditorPanel"),
                },
            ]
        );
        assert!(parse_keymap("[bureau]\n").unwrap_err().contains("bureau"));
    }
}
