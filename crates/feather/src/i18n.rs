//! The interface's languages: `[ui] language = "fr"` (default), `"en"`, or
//! `"system"` (from LANG: French when it starts with "fr", else English).
//!
//! The French text is its own key: `t("Ouvrir un fichier…")` gives it in the
//! current language, the French itself when a language lacks it (a missing
//! translation shows French, it never crashes). `tf` fills `{}` in order.
//! Add a language: one more table and one more [`Lang`]. A test checks that
//! every `t("…")` / `tf("…")` of the sources has its English.

use std::{
    collections::HashMap,
    sync::{
        OnceLock,
        atomic::{AtomicU8, Ordering},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Fr,
    En,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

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

}

/// The interface's language from now on (the settings set it).
pub fn set(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

pub fn current() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::En,
        _ => Lang::Fr,
    }
}

/// `french` in the current language.
pub fn t(french: &'static str) -> &'static str {
    tr(current(), french)
}

/// `t` with each `{}` replaced, in order, by `args`.
pub fn tf(french: &'static str, args: &[&str]) -> String {
    let mut text = t(french).to_string();
    let mut from = 0;
    for arg in args {
        let Some(at) = text[from..].find("{}").map(|i| i + from) else { break };
        text.replace_range(at..at + 2, arg);
        from = at + arg.len();
    }
    text
}

pub fn tr(lang: Lang, french: &'static str) -> &'static str {
    match lang {
        Lang::Fr => french,
        Lang::En => {
            static EN_MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
            EN_MAP.get_or_init(|| EN.iter().copied().collect()).get(french).copied().unwrap_or(french)
        }
    }
}

/// French → English.
const EN: &[(&str, &str)] = &[
    // Welcome screen.
    ("Un éditeur de code rapide et minimaliste", "A fast, minimalist code editor"),
    ("Ouvrir un fichier…", "Open a file…"),
    ("Ouvrir un dossier…", "Open a folder…"),
    ("Chercher un fichier du projet", "Find a file in the project"),
    ("Nouveau fichier", "New file"),
    ("Récents", "Recent"),
    ("Ou commence simplement à taper : c'est un nouveau fichier.", "Or just start typing: it is a new file."),
    ("Chemin d'un fichier ou d'un dossier (pas de sélecteur de fichiers du système ici)", "Path of a file or a folder (no system file chooser here)"),
    ("Ouvrir « {} »", "Open “{}”"),
    ("Introuvable : {}", "Not found: {}"),
    // Espace de travail.
    ("L'aperçu est pour les fichiers Markdown (.md)", "The preview is for Markdown files (.md)"),
    (" (palette : « Installer un serveur de langage »)", " (palette: “Install a language server”)"),
    ("{} n'est pas installé : pas d'autocomplétion ni d'erreurs{}", "{} is not installed: no completion or errors{}"),
    ("Nom du nouveau preset (il deviendra l'option --nom)", "Name of the new preset (it becomes the --name option)"),
    ("Créer le preset « {} »", "Create the preset “{}”"),
    ("Ouvrir un preset", "Open a preset"),
    ("Installer (ou mettre à jour) un serveur de langage", "Install (or update) a language server"),
    ("Insérer un snippet (ou tape son préfixe puis Tab)", "Insert a snippet (or type its prefix, then Tab)"),
    ("Ouvrir en dessous : chercher un fichier", "Open below: find a file"),
    ("Ouvrir à côté : chercher un fichier", "Open beside: find a file"),
    ("sans titre", "untitled"),
    ("Un programme tourne dans le terminal : pas de cd", "A program is running in the terminal: no cd"),
    ("Chercher un fichier", "Find a file"),
    ("Ouvrir un fichier à côté (split)", "Open a file beside (split)"),
    ("Ouvrir un fichier en dessous (split)", "Open a file below (split)"),
    ("Aller à la ligne", "Go to line"),
    ("Aller à la définition", "Go to definition"),
    ("Proposer des complétions", "Show completions"),
    ("Enregistrer", "Save"),
    ("Fermer l'onglet", "Close tab"),
    ("Afficher ou masquer le terminal", "Show or hide the terminal"),
    ("Terminal : aller dans le dossier du fichier", "Terminal: go to the file's folder"),
    ("Afficher ou masquer les fichiers", "Show or hide the files"),
    ("Aller aux fichiers", "Go to the files"),
    ("Aller au code", "Go to the code"),
    ("Commenter ou décommenter", "Comment or uncomment"),
    ("Monter la ligne", "Move line up"),
    ("Descendre la ligne", "Move line down"),
    ("Dupliquer la ligne", "Duplicate line"),
    ("Supprimer la ligne", "Delete line"),
    ("Sélectionner la ligne", "Select line"),
    ("Sélectionner l'occurrence suivante", "Select next occurrence"),
    ("Ouvrir les réglages", "Open settings"),
    ("Extensions", "Extensions"),
    ("Chercher dans le projet", "Search the project"),
    ("Mode zen (le code seul)", "Zen mode (the code alone)"),
    ("Synchroniser la config maintenant", "Sync the config now"),
    ("Insérer un snippet…", "Insert a snippet…"),
    ("Créer un thème (créateur de thème)", "Create a theme (theme creator)"),
    ("Aperçu Markdown", "Markdown preview"),
    ("Ouvrir settings.toml", "Open settings.toml"),
    ("Ouvrir les raccourcis (keymap.toml)", "Open the shortcuts (keymap.toml)"),
    ("Créer un preset", "Create a preset"),
    ("Installer un serveur de langage", "Install a language server"),
    ("Afficher ou masquer les flèches d'erreurs", "Show or hide the error arrows"),
    ("Fichier suivant", "Next file"),
    ("Fichier précédent", "Previous file"),
    ("Zoomer", "Zoom in"),
    ("Dézoomer", "Zoom out"),
    ("Réinitialiser le zoom", "Reset zoom"),
    ("Quitter", "Quit"),
    // Réglages.
    ("Sombre", "Dark"),
    ("Clair", "Light"),
    ("Comme le système", "Like the system"),
    ("Apparence", "Appearance"),
    ("Thème", "Theme"),
    ("Sombre, clair, comme le système, ou un thème (Verdant, ou les tiens dans themes/).", "Dark, light, like the system, or a theme (Verdant, or yours in themes/)."),
    ("Taille du texte de l'interface", "Interface text size"),
    ("Onglets, explorateur, palette.", "Tabs, explorer, palette."),
    ("Opacité de la fenêtre", "Window opacity"),
    ("1 : opaque. En dessous, on voit à travers ; les menus et la palette restent opaques.", "1: opaque. Below that you see through it; menus and the palette stay opaque."),
    ("Animations", "Animations"),
    ("Curseur, ouverture des régions et défilement fluides ; transitions des menus.", "Smooth cursor, panel opening and scrolling; menu transitions."),
    ("Zoom du code", "Code zoom"),
    ("Agrandit le texte de l'éditeur de 1 px par cran (ctrl-= / ctrl-- / ctrl-0).", "Enlarges the editor's text by 1 px per step (ctrl-= / ctrl-- / ctrl-0)."),
    ("Un onglet par fichier", "One tab per file"),
    ("Aperçu (comme VSCode)", "Preview (like VSCode)"),
    ("Repliés sur le côté", "Folded on the side"),
    ("Compacts en haut (nom au survol)", "Compact at the top (name on hover)"),
    ("Entrée", "Enter"),
    ("Tab ou Entrée", "Tab or Enter"),
    ("Éditeur", "Editor"),
    ("Onglets", "Tabs"),
    ("Aperçu : un clic simple ouvre un aperçu remplacé par le suivant. Repliés : une bande sur le côté, au survol. Compacts : seul l'onglet actif montre son nom, les autres au survol.", "Preview: a single click opens a preview, replaced by the next one. Folded: a strip on the side, on hover. Compact: only the active tab shows its name, the others on hover."),
    ("Taille", "Size"),
    ("Sauvegarde automatique", "Autosave"),
    ("Enregistre tout seul après la dernière frappe.", "Saves by itself after the last keystroke."),
    ("Délai de sauvegarde (ms)", "Save delay (ms)"),
    ("Flèches d'erreurs", "Error arrows"),
    ("En haut et en bas du code, pour les erreurs hors de l'écran : plus à droite, plus loin.", "At the top and bottom of the code, for errors off screen: further right, further away."),
    ("Prendre la complétion", "Accept the completion"),
    ("Tab : Entrée va à la ligne. La touche de Tab se change dans Raccourcis (« Prendre la complétion »).", "Tab: Enter starts a new line. Tab's key is changed in Shortcuts (“Accept the completion”)."),
    ("Synchronisation", "Sync"),
    ("Dépôt git privé", "Private git repository"),
    ("Tabulation", "Tabs"),
    ("Espaces", "Spaces"),
    ("Indentation", "Indentation"),
    ("Tout seul, au premier fichier", "By itself, at the first file"),
    ("Quand je le demande", "When I ask"),
    ("Jamais", "Never"),
    ("Installation", "Installation"),
    ("Sans sudo, dans le dossier de données de Feather. Les serveurs trouvés sur le système servent aussi.", "Without sudo, in Feather's data folder. Servers found on the system are used too."),
    ("outil", "tool"),
    ("Mettre à jour", "Update"),
    ("Supprimer", "Remove"),
    ("Serveurs de langage", "Language servers"),
    ("appuie sur une touche… (Échap : annuler)", "press a key… (Escape: cancel)"),
    ("aucun", "none"),
    ("Modifier", "Change"),
    ("Défaut", "Default"),
    ("Raccourcis", "Shortcuts"),
    ("Réglages", "Settings"),
    // Réglages (suite).
    ("Par défaut (les autres langages)", "Default (the other languages)"),
    ("Vide au départ, par exemple git@github.com:toi/feather-config.git. La config y part 30 s après chaque modification et revient au lancement ; sur une autre machine, celle du dépôt remplace la sienne (l'ancienne est gardée de côté). Vide : pas de synchronisation.", "Empty at first, for example git@github.com:you/feather-config.git. The config goes there 30 s after each change and comes back at launch; on another machine, the repository's replaces its own (the old one is kept aside). Empty: no sync."),
    ("Installer ({})", "Install ({})"),
    ("Preset --{} actif : les changements vont dans presets/{}.toml.", "Preset --{} active: changes go to presets/{}.toml."),
    // Serveurs de langage.
    ("serveur inconnu", "unknown server"),
    ("pas de dossier de serveurs", "no servers folder"),
    ("Installation de {} ({})…", "Installing {} ({})…"),
    ("Installation de {} impossible : {}", "Could not install {}: {}"),
    ("installation…", "installing…"),
    ("installé par Feather", "installed by Feather"),
    ("installé par Feather ({})", "installed by Feather ({})"),
    ("trouvé sur le système", "found on the system"),
    ("pas installé", "not installed"),
    ("{} : pas d'entrée/sortie", "{}: no input/output"),
    ("GitHub : réponse illisible ({})", "GitHub: unreadable answer ({})"),
    ("pas d'archive {}{}-….zip dans {} {}", "no {}{}-….zip archive in {} {}"),
    ("{} introuvable dans l'archive", "{} not found in the archive"),
    ("{} introuvable après l'installation", "{} not found after the installation"),
    ("Node {} est trop ancien pour {} (il faut 18 ou plus)", "Node {} is too old for {} (18 or later is needed)"),
    // Panneaux.
    ("Fichiers", "Files"),
    ("Terminal (terminé)", "Terminal (ended)"),
    ("Tabulations : {}", "Tabs: {}"),
    ("Espaces : {}", "Spaces: {}"),
    ("Texte", "Text"),
    ("Aperçu", "Preview"),
    ("Aperçu du Markdown, à côté (ctrl-shift-v)", "Markdown preview, beside (ctrl-shift-v)"),
    ("Recherche", "Search"),
    ("Aucun résultat", "No results"),
    ("{}{} ligne(s) dans {} fichier(s) · {} ms", "{}{} line(s) in {} file(s) · {} ms"),
    ("Ligne {}", "Line {}"),
    ("{} problèmes ici · alt : détails · clic : y aller", "{} problems here · alt: details · click: go there"),
    ("alt : détails · clic : y aller", "alt: details · click: go there"),
    ("Tape un nom", "Type a name"),
    ("Aucun preset : crée-en un (« Créer un preset »)", "No preset: create one (“Create a preset”)"),
    ("Aller à la ligne {}", "Go to line {}"),
    ("Tape un numéro de ligne", "Type a line number"),
    ("Chercher un fichier  (> commandes, : ligne)", "Find a file  (> commands, : line)"),
    ("Chercher une commande", "Find a command"),
    ("Numéro de ligne", "Line number"),
    ("PDF illisible ({})", "Unreadable PDF ({})"),
    ("Lecture…", "Reading…"),
    ("{} / {} pages…", "{} / {} pages…"),
    ("{} page(s)", "{} page(s)"),
    ("Copier", "Copy"),
    ("Aperçu {}", "Preview {}"),
    // Thèmes, extensions, synchronisation.
    ("Fond", "Background"),
    ("Bordures", "Borders"),
    ("Couleur principale", "Main color"),
    ("Ligne choisie (palette, menus)", "Chosen row (palette, menus)"),
    ("Sélection", "Selection"),
    ("Curseur", "Cursor"),
    ("Texte discret", "Muted text"),
    ("Menus et palette", "Menus and palette"),
    ("Liste de fichiers", "File list"),
    ("Barre d'onglets", "Tab bar"),
    ("Onglet actif", "Active tab"),
    ("Barre d'état", "Status bar"),
    ("Fichier choisi", "Chosen file"),
    ("Erreurs", "Errors"),
    ("Avertissements", "Warnings"),
    ("Succès, lignes ajoutées", "Success, added lines"),
    ("Informations, lignes modifiées", "Information, changed lines"),
    ("Fond du code", "Code background"),
    ("Texte du code", "Code text"),
    ("Ligne du curseur", "Cursor line"),
    ("Numéros de ligne", "Line numbers"),
    ("Numéro de la ligne du curseur", "Cursor line number"),
    ("Mots-clés (if, def, return…)", "Keywords (if, def, return…)"),
    ("Chaînes", "Strings"),
    ("Commentaires", "Comments"),
    ("Fonctions", "Functions"),
    ("Types", "Types"),
    ("Nombres", "Numbers"),
    ("Constantes", "Constants"),
    ("Variables", "Variables"),
    ("Champs, propriétés", "Fields, properties"),
    ("Opérateurs", "Operators"),
    ("Ponctuation", "Punctuation"),
    ("Attributs, décorateurs", "Attributes, decorators"),
    ("Rouge", "Red"),
    ("Vert", "Green"),
    ("Jaune", "Yellow"),
    ("Bleu", "Blue"),
    ("Magenta", "Magenta"),
    ("Cyan", "Cyan"),
    ("Interface", "Interface"),
    ("Coloration du code", "Code highlighting"),
    ("Terminal", "Terminal"),
    ("{} (perso)", "{} (custom)"),
    ("Mon thème", "My theme"),
    ("Impossible d'écrire {} : {}", "Could not write {}: {}"),
    ("Enregistré dans {}", "Saved in {}"),
    ("Créateur de thème", "Theme creator"),
    ("Nom du thème", "Theme name"),
    ("Mode", "Mode"),
    ("Effets", "Effects"),
    ("Fluidité", "Smoothness"),
    ("curseur, défilement et panneaux qui glissent", "cursor, scrolling and sliding panels"),
    ("s'applique aux nouvelles fenêtres", "applies to new windows"),
    ("fournie avec Feather", "comes with Feather"),
    ("Désactiver", "Disable"),
    ("Activer", "Enable"),
    ("activée", "on"),
    ("coupée", "off"),
    ("Pas de guide pour cette extension.", "No guide for this extension."),
    ("Guide", "Guide"),
    ("Commandes", "Commands"),
    ("Config déjà à jour", "Config already up to date"),
    ("Config envoyée et mise à jour", "Config sent and updated"),
    ("Config mise à jour depuis le dépôt", "Config updated from the repository"),
    ("Config envoyée", "Config sent"),
    ("Dépôt de config créé avec la config de cette machine", "Config repository created with this machine's config"),
    ("Config du dépôt adoptée (l'ancienne est dans {})", "The repository's config was adopted (the old one is in {})"),
    ("Config du dépôt adoptée", "The repository's config was adopted"),
    ("Pas de dépôt de synchronisation : [sync] repo dans settings.toml", "No sync repository: [sync] repo in settings.toml"),
    ("Synchronisation : {}", "Sync: {}"),
    ("conflit avec le dépôt de config ({}) : à régler à la main dans {}", "conflict with the config repository ({}): to settle by hand in {}"),
    // Raccourcis.
    ("Envoyer le panneau à gauche", "Send the panel left"),
    ("Envoyer le panneau à droite", "Send the panel right"),
    ("Envoyer le panneau en bas", "Send the panel down"),
    ("Envoyer le panneau au centre", "Send the panel to the center"),
    ("Aller à la zone de code 1", "Go to code area 1"),
    ("Aller à la zone de code 2", "Go to code area 2"),
    ("Aller à la zone de code 3", "Go to code area 3"),
    ("Aller à la zone de code 4", "Go to code area 4"),
    // Erreurs de config.
    ("indent.{} : il faut soit tabs, soit spaces (pas les deux)", "indent.{}: either tabs or spaces (not both)"),
    ("action inconnue « {} »", "unknown action “{}”"),
    ("touches invalides « {} »", "invalid keys “{}”"),
    ("« {} » : un preset s'appelle en minuscules, chiffres, - ou _ (ex. speed)", "“{}”: a preset name is lowercase letters, digits, - or _ (e.g. speed)"),
    ("« {} » est déjà une option de Feather (--{})", "“{}” is already a Feather option (--{})"),
    ("il manque name = \"…\"", "name = \"…\" is missing"),
    ("settings.toml : thème inconnu « {} » (sombre à la place)", "settings.toml: unknown theme “{}” (dark instead)"),
    ("[{}] n'est pas une section", "[{}] is not a section"),
    ("{} n'est pas une table", "{} is not a table"),
    ("extension {} : {}", "extension {}: {}"),
    // Langue.
    ("Langue", "Language"),
    ("La langue de l'interface. Les fenêtres déjà ouvertes gardent certains noms jusqu'à leur réouverture.", "The interface's language. Windows already open keep a few names until they are reopened."),
    // Accueil.
    ("Accueil", "Welcome"),
    // Espaces visibles.
    ("Dans la sélection", "In the selection"),
    ("Toujours", "Always"),
    ("Espaces et tabulations visibles", "Visible spaces and tabs"),
    ("Un point pour chaque espace, ⇥ pour chaque tabulation.", "A dot for each space, ⇥ for each tab."),
    // Snippets.
    ("Préfixe du nouveau snippet (la sélection devient son contenu)", "Prefix of the new snippet (the selection becomes its body)"),
    ("Créer le snippet « {} »", "Create the snippet “{}”"),
    ("Snippet « {} » créé : tape-le puis Tab, ou prends-le dans l'autocomplétion", "Snippet “{}” created: type it then Tab, or pick it from the completion menu"),
    ("Créer un snippet (depuis la sélection)…", "Create a snippet (from the selection)…"),
    // Git.
    ("Message du commit", "Commit message"),
    ("git : {}", "git: {}"),
    ("Écris d'abord un message de commit", "Write a commit message first"),
    ("Rien à commiter", "Nothing to commit"),
    ("Commit fait", "Committed"),
    ("Poussé", "Pushed"),
    ("Récupéré", "Pulled"),
    ("Retirer de l'index", "Unstage"),
    ("Ajouter à l'index (git add)", "Stage (git add)"),
    ("Ce dossier n'est pas un dépôt git.", "This folder is not a git repository."),
    ("Pull", "Pull"),
    ("Récupérer (git pull --ff-only)", "Pull (git pull --ff-only)"),
    ("Push", "Push"),
    ("Pousser (git push)", "Push (git push)"),
    ("Commit (tout)", "Commit (all)"),
    ("Commit", "Commit"),
    ("git {}…", "git {}…"),
    ("Indexés ({})", "Staged ({})"),
    ("Modifications ({})", "Changes ({})"),
    ("Rien de modifié depuis le dernier commit.", "Nothing changed since the last commit."),
    ("Git : afficher l'onglet", "Git: show the tab"),
    // Panneaux voisins.
    ("Aller au panneau de gauche", "Go to the panel on the left"),
    ("Aller au panneau de droite", "Go to the panel on the right"),
    ("Aller au panneau du dessus", "Go to the panel above"),
    ("Aller au panneau du dessous", "Go to the panel below"),
    // Renommer et formater.
    ("Nouveau nom", "New name"),
    ("Renommer en « {} »", "Rename to “{}”"),
    ("Mets le curseur sur un nom pour le renommer", "Put the cursor on a name to rename it"),
    ("Renommer le symbole", "Rename symbol"),
    ("Formater le fichier", "Format file"),
    ("« {} » ne peut pas être renommé ici", "“{}” cannot be renamed here"),
    ("« {} » → « {} » : {} endroit(s), {} fichier(s)", "“{}” → “{}”: {} place(s), {} file(s)"),
    ("Renommer : {}", "Rename: {}"),
    ("Déjà formaté", "Already formatted"),
    ("Fichier formaté", "File formatted"),
    ("Formater : {}", "Format: {}"),
    ("Formaté selon la norme (c_formatter_42)", "Formatted to the norm (c_formatter_42)"),
    ("Fichier 42 : le formatage de clangd ne suit pas la norme. Installe c_formatter_42 (pip install --user c-formatter-42) pour formater selon la norme", "42 file: clangd's formatting does not follow the norm. Install c_formatter_42 (pip install --user c-formatter-42) to format to the norm"),
    ("c_formatter_42 : {}", "c_formatter_42: {}"),
    ("Pas de serveur de langage pour ce fichier", "No language server for this file"),
    ("Le serveur de langage démarre encore : réessaie dans un instant", "The language server is still starting: try again in a moment"),
    ("{} ne sait pas faire ça", "{} cannot do that"),
    ("Fichier formaté ({})", "File formatted ({})"),
    ("Pas de formateur Python : installe autopep8 (pip install --user autopep8), ruff ou black", "No Python formatter: install autopep8 (pip install --user autopep8), ruff or black"),
    ("{} n'est pas installé (pip install --user {})", "{} is not installed (pip install --user {})"),
    ("Automatique", "Automatic"),
    ("par défaut : {}", "default: {}"),
    ("Entrée ou un clic ailleurs pour valider ; dans settings.toml, sous [extensions.options.<nom>].", "Enter or a click elsewhere to confirm; in settings.toml, under [extensions.options.<name>]."),
    ("feather.on : événement inconnu « {} » (save, open, type)", "feather.on: unknown event “{}” (save, open, type)"),
    ("feather.options : « {} » doit être un nombre, un texte ou un booléen", "feather.options: “{}” must be a number, a text or a boolean"),
    ("Formateur Python", "Python formatter"),
    ("shift-alt-f. Automatique : le premier installé de autopep8 (PEP 8, ce que vérifie flake8), ruff et black.", "shift-alt-f. Automatic: the first installed of autopep8 (PEP 8, what flake8 checks), ruff and black."),
    // Retirer du workspace.
    ("Retirer de la liste des fichiers (rien n'est supprimé du disque)", "Take out of the file list (nothing is deleted from disk)"),
    ("Retirer du workspace…", "Remove from workspace…"),
    ("Rien d'ajouté à retirer : seul le projet est dans la liste", "Nothing added to remove: only the project is listed"),
    // Sélection.
    ("Sélection arrondie", "Rounded selection"),
    ("Les coins de la sélection arrondis.", "The selection's corners rounded."),
    // Barre de contexte.
    ("Barre de contexte", "Context bar"),
    ("Au-dessus du code : le fichier, puis la classe et la fonction où est le curseur.", "Above the code: the file, then the class and function the cursor is in."),
];

#[cfg(test)]
mod tests {
    use super::{EN, Lang, tf, tr};

    #[test]
    fn a_missing_text_stays_french() {
        assert_eq!(tr(Lang::En, "Récents"), "Recent");
        assert_eq!(tr(Lang::Fr, "Récents"), "Récents");
        assert_eq!(tr(Lang::En, "pas traduit"), "pas traduit");
        assert_eq!(tf("Ouvrir « {} »", &["a{}b"]), "Ouvrir « a{}b »", "an argument is not filled in turn");
        assert_eq!(Lang::from_setting("en"), Lang::En);
        assert_eq!(Lang::from_setting("fr"), Lang::Fr);
        assert_eq!(Lang::from_setting("n'importe"), Lang::Fr);
    }

    /// Every `t("…")` and `tf("…"` of the sources has its English, and the
    /// table has no text twice.
    #[test]
    fn every_text_of_the_interface_has_its_english() {
        let mut seen = std::collections::HashSet::new();
        for (fr, _) in EN {
            assert!(seen.insert(*fr), "twice in the table: {fr}");
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut missing = Vec::new();
        let mut files = vec![src.clone()];
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("i18n.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for opener in ["t(\"", "tf(\""] {
                let mut rest = text.as_str();
                while let Some(at) = rest.find(opener) {
                    // A call, not the end of another name (`print(`, `get(`).
                    let before = rest[..at].chars().next_back();
                    rest = &rest[at + opener.len()..];
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let Some(end) = literal_end(rest) else { continue };
                    let french = rest[..end].replace("\\\"", "\"").replace("\\n", "\n").replace("\\\\", "\\");
                    if !EN.iter().any(|(fr, _)| *fr == french) {
                        missing.push(format!("{}: {french}", path.file_name().unwrap().to_string_lossy()));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "no English for:\n{}", missing.join("\n"));
    }

    /// Where a string literal's text ends (at its closing quote).
    fn literal_end(text: &str) -> Option<usize> {
        let mut escaped = false;
        for (i, c) in text.char_indices() {
            match c {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => return Some(i),
                _ => escaped = false,
            }
        }
        None
    }
}
