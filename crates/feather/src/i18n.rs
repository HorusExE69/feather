//! The interface's languages: `[ui] language = "fr"` (default), `"en"`, or
//! `"system"` (from LANG: French when it starts with "fr", else English).
//!
//! Every text has a key; [`t`] gives it in the current language, falling
//! back to French, then to the key itself (a missing text shows, it does not
//! crash). Add a language: one more table and one more [`Lang`].

use gpui_kit::{App, Global};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Fr,
    En,
}

impl Global for Lang {}

impl Lang {
    /// From the setting's value; `system` reads LANG / LC_ALL / LC_MESSAGES.
    pub fn from_setting(value: &str) -> Lang {
        match value.trim().to_ascii_lowercase().as_str() {
            "en" | "english" | "anglais" => Lang::En,
            "system" | "systeme" | "système" => {
                let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
                    .iter()
                    .filter_map(|v| std::env::var(v).ok())
                    .find(|v| !v.is_empty())
                    .unwrap_or_default();
                if locale.starts_with("fr") { Lang::Fr } else { Lang::En }
            }
            _ => Lang::Fr,
        }
    }

    fn table(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Lang::Fr => FR,
            Lang::En => EN,
        }
    }
}

/// The text of `key` in the current language.
pub fn t(key: &'static str, cx: &App) -> String {
    tr(cx.try_global::<Lang>().copied().unwrap_or_default(), key).to_string()
}

/// `t` with `{}` replaced, in order, by `args`.
pub fn tf(key: &'static str, args: &[&str], cx: &App) -> String {
    let mut text = t(key, cx);
    for arg in args {
        if let Some(at) = text.find("{}") {
            text.replace_range(at..at + 2, arg);
        }
    }
    text
}

/// The text of `key` in the current language, for the places that need a
/// `&'static str`.
pub fn ts(key: &'static str, cx: &App) -> &'static str {
    tr(cx.try_global::<Lang>().copied().unwrap_or_default(), key)
}

pub fn tr(lang: Lang, key: &'static str) -> &'static str {
    let find = |table: &'static [(&'static str, &'static str)]| table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    find(lang.table()).or_else(|| find(FR)).unwrap_or(key)
}

const FR: &[(&str, &str)] = &[
    ("welcome.tagline", "Un éditeur de code rapide et minimaliste"),
    ("welcome.open_file", "Ouvrir un fichier…"),
    ("welcome.open_folder", "Ouvrir un dossier…"),
    ("welcome.find_file", "Chercher un fichier du projet"),
    ("welcome.new_file", "Nouveau fichier"),
    ("welcome.recent", "Récents"),
    ("welcome.type_hint", "Ou commence simplement à taper : c'est un nouveau fichier."),
    ("open_path.prompt", "Chemin d'un fichier ou d'un dossier (pas de sélecteur de fichiers du système ici)"),
    ("open_path.free", "Ouvrir « {} »"),
    ("open_path.missing", "Introuvable : {}"),
    ("palette.open_file_dialog", "Ouvrir un fichier…"),
    ("palette.open_folder_dialog", "Ouvrir un dossier…"),
    ("palette.new_file", "Nouveau fichier"),
];

const EN: &[(&str, &str)] = &[
    ("welcome.tagline", "A fast, minimalist code editor"),
    ("welcome.open_file", "Open a file…"),
    ("welcome.open_folder", "Open a folder…"),
    ("welcome.find_file", "Find a file in the project"),
    ("welcome.new_file", "New file"),
    ("welcome.recent", "Recent"),
    ("welcome.type_hint", "Or just start typing: it is a new file."),
    ("open_path.prompt", "Path of a file or a folder (no system file chooser here)"),
    ("open_path.free", "Open “{}”"),
    ("open_path.missing", "Not found: {}"),
    ("palette.open_file_dialog", "Open a file…"),
    ("palette.open_folder_dialog", "Open a folder…"),
    ("palette.new_file", "New file"),
];

#[cfg(test)]
mod tests {
    use super::{EN, FR, Lang, tr};

    #[test]
    fn every_text_exists_in_every_language() {
        for (key, _) in FR {
            assert!(EN.iter().any(|(k, _)| k == key), "no English for {key}");
        }
        for (key, _) in EN {
            assert!(FR.iter().any(|(k, _)| k == key), "no French for {key}");
        }
        let mut keys: Vec<_> = FR.iter().map(|(k, _)| k).collect();
        keys.sort();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len(), "a key twice");
    }

    #[test]
    fn a_missing_text_falls_back_to_french_then_the_key() {
        assert_eq!(tr(Lang::En, "welcome.recent"), "Recent");
        assert_eq!(tr(Lang::En, "no.such.key"), "no.such.key");
        assert_eq!(Lang::from_setting("en"), Lang::En);
        assert_eq!(Lang::from_setting("fr"), Lang::Fr);
        assert_eq!(Lang::from_setting("n'importe"), Lang::Fr);
    }
}
