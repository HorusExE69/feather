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

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::SystemTime,
};

use gpui_kit::{
    App, Global, KeyBinding, KeyBindingContextPredicate, NoAction, OperatingSystem, Window,
    WindowAppearance, px,
    component::{Theme, ThemeMode, input::TabSize},
};
use serde::Deserialize;

pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FEATHER_CONFIG_DIR") {
        return dir.into();
    }
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("feather")
}

/// Light or dark: fixed, or following the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EditorSettings {
    pub font_family: String,
    pub font_size: f32,
    /// Milliseconds after the last keystroke; 0 turns autosave off.
    pub autosave_delay_ms: u64,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self { font_family: "JetBrainsMono Nerd Font".into(), font_size: 13., autosave_delay_ms: 1000 }
    }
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
    pub theme: Appearance,
    pub editor: EditorSettings,
    pub terminal: TerminalSettings,
    pub ui: UiSettings,
    /// By language name ("c", "python"...), plus "default" for the others.
    pub indent: BTreeMap<String, Indent>,
}

impl Default for Settings {
    fn default() -> Self {
        let mut indent = BTreeMap::new();
        indent.insert("default".into(), Indent { tabs: Some(4), spaces: None });
        indent.insert("python".into(), Indent { tabs: None, spaces: Some(4) });
        Self {
            theme: Appearance::default(),
            editor: EditorSettings::default(),
            terminal: TerminalSettings::default(),
            ui: UiSettings::default(),
            indent,
        }
    }
}

impl Global for Settings {}

impl Settings {
    /// Parses settings.toml; a missing key keeps its default.
    pub fn parse(text: &str) -> Result<Self, String> {
        let settings: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        for (language, indent) in &settings.indent {
            if indent.tab_size().is_none() {
                return Err(format!("indent.{language} : il faut soit tabs, soit spaces (pas les deux)"));
            }
        }
        Ok(settings)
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
#[derive(Debug, PartialEq, Eq)]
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
            Some(name) => cx.build_action(name, None).map_err(|_| format!("action inconnue « {name} »"))?,
        };
        let context = binding
            .context
            .map(|c| KeyBindingContextPredicate::parse(c).map(Rc::new))
            .transpose()
            .map_err(|e| e.to_string())?;
        let key_binding = KeyBinding::load(&binding.keys, action, context, false, None, cx)
            .map_err(|_| format!("touches invalides « {} »", binding.keys))?;
        bindings.push(key_binding);
    }
    let base = cx.try_global::<BaseKeymap>().map(|b| b.0.clone()).unwrap_or_default();
    cx.clear_key_bindings();
    cx.bind_keys(base);
    cx.bind_keys(bindings);
    Ok(())
}

pub const DEFAULT_SETTINGS: &str = r#"# Réglages de Feather. Rechargés dès que tu enregistres ce fichier.
# Une ligne absente ou supprimée garde sa valeur par défaut.

# Thème : "dark" (sombre), "light" (clair) ou "system" (suit le système).
theme = "dark"

[editor]
font_family = "JetBrainsMono Nerd Font"
font_size = 13
# Sauvegarde automatique, en millisecondes après la dernière frappe.
# 0 la désactive (ctrl-s enregistre toujours).
autosave_delay_ms = 1000

[terminal]
font_family = "JetBrainsMono Nerd Font"
font_size = 13

[ui]
# Taille du texte de l'interface (onglets, explorateur, palette).
# font_size = 14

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

fn host_os() -> OperatingSystem {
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
    Ok(())
}

/// The last problem found in each file, shown in the status bar until fixed.
#[derive(Default)]
pub struct ConfigErrors {
    pub settings: Option<String>,
    pub keymap: Option<String>,
}

impl Global for ConfigErrors {}

impl ConfigErrors {
    pub fn first(&self) -> Option<&str> {
        self.settings.as_deref().or(self.keymap.as_deref())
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
    cx.set_global(Settings::default());
    cx.set_global(ConfigErrors::default());
    if cfg!(test) {
        return;
    }
    let dir = config_dir();
    if let Err(e) = ensure_files(&dir, cx) {
        cx.global_mut::<ConfigErrors>().settings = Some(format!("{} : {e}", dir.display()));
        return;
    }
    reload_settings(&dir, cx);
    reload_keymap(&dir, cx);
}

/// Rereads settings.toml. True when the settings changed; on a mistake the
/// previous settings stay and the error is recorded.
pub fn reload_settings(dir: &Path, cx: &mut App) -> bool {
    let result = std::fs::read_to_string(dir.join("settings.toml"))
        .map_err(|e| e.to_string())
        .and_then(|text| Settings::parse(&text));
    match result {
        Ok(settings) => {
            cx.global_mut::<ConfigErrors>().settings = None;
            if cx.global::<Settings>() != &settings {
                cx.set_global(settings);
                return true;
            }
        }
        Err(e) => cx.global_mut::<ConfigErrors>().settings = Some(format!("settings.toml : {}", compact(&e))),
    }
    false
}

/// Rereads keymap.toml and rebinds; on a mistake the previous bindings stay.
pub fn reload_keymap(dir: &Path, cx: &mut App) {
    let result = std::fs::read_to_string(dir.join("keymap.toml"))
        .map_err(|e| e.to_string())
        .and_then(|text| parse_keymap(&text))
        .and_then(|bindings| apply_keymap(&bindings, cx));
    cx.global_mut::<ConfigErrors>().keymap = result.err().map(|e| format!("keymap.toml : {}", compact(&e)));
}

/// Applies the theme and the fonts of the settings. With "system", the
/// window's appearance decides (dark until there is a window).
pub fn apply_theme(window: Option<&mut Window>, cx: &mut App) {
    let settings = cx.global::<Settings>().clone();
    let dark = match settings.theme {
        Appearance::Dark => true,
        Appearance::Light => false,
        Appearance::System => window
            .map(|w| matches!(w.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark))
            .unwrap_or(true),
    };
    Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    let theme = Theme::global_mut(cx);
    theme.mono_font_family = settings.editor.font_family.into();
    theme.mono_font_size = px(settings.editor.font_size);
    if let Some(size) = settings.ui.font_size {
        theme.font_size = px(size);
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
        let err = Settings::parse("theme = \"blue\"").unwrap_err();
        assert!(err.contains("blue"), "{err}");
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
