//! The command line: `feather [--preset-name] [--bench] [path]`.
//!
//! Every preset of the config folder is an option of its own: with
//! presets/speed.toml, `feather --speed my-project/` starts with it.

use std::path::PathBuf;

#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub path: Option<PathBuf>,
    pub bench: bool,
    pub preset: Option<String>,
    /// A new window even when the folder already has one.
    pub new_window: bool,
    /// The folder goes into the running Feather's last window instead.
    pub add: bool,
    /// `--install NAME`: installs a language server or tool, then exits.
    pub install: Option<String>,
    /// `--check PATH`: checks an extension or a theme, then exits.
    pub check: Option<PathBuf>,
    /// `--dump-api`: prints the Lua API's definitions, then exits.
    pub dump_api: bool,
}

/// What to do: open a window, or print something and exit with a code.
#[derive(Debug, PartialEq)]
pub enum Cli {
    Run(Args),
    Exit { text: String, code: i32 },
}

/// Reads the arguments (without the program name). `presets` are the
/// presets that exist, each an option.
pub fn parse(args: impl IntoIterator<Item = String>, presets: &[String]) -> Cli {
    let mut parsed = Args::default();
    let mut only_paths = false;
    let mut wants_install = false;
    let mut wants_check = false;
    for arg in args {
        if wants_check {
            parsed.check = Some(PathBuf::from(arg));
            wants_check = false;
            continue;
        }
        if wants_install && !arg.starts_with('-') {
            parsed.install = Some(arg);
            wants_install = false;
            continue;
        }
        if only_paths || !arg.starts_with('-') || arg == "-" {
            parsed.path = Some(PathBuf::from(arg));
            continue;
        }
        match arg.as_str() {
            "--" => only_paths = true,
            // Lets CI check that the binary starts without a display.
            "--version" | "-V" => {
                return Cli::Exit { text: format!("feather {}", env!("CARGO_PKG_VERSION")), code: 0 };
            }
            "--help" | "-h" => return Cli::Exit { text: usage(presets), code: 0 },
            "--bench" => parsed.bench = true,
            "--new-window" | "-n" => parsed.new_window = true,
            "--add" | "-a" => parsed.add = true,
            "--install" => wants_install = true,
            "--check" => wants_check = true,
            "--dump-api" => parsed.dump_api = true,
            _ => {
                let name = arg.trim_start_matches('-');
                if !arg.starts_with("--") || !presets.iter().any(|p| p == name) {
                    return Cli::Exit { text: format!("feather : option inconnue {arg}\n\n{}", usage(presets)), code: 2 };
                }
                if let Some(first) = &parsed.preset {
                    return Cli::Exit {
                        text: format!("feather : un seul preset à la fois (--{first} et {arg})"),
                        code: 2,
                    };
                }
                parsed.preset = Some(name.to_string());
            }
        }
    }
    if wants_check {
        return Cli::Exit { text: "feather : --check demande un fichier (extension .lua, dossier d'extension, thème .toml)".into(), code: 2 };
    }
    if wants_install {
        return Cli::Exit { text: "feather : --install demande un nom (clangd, basedpyright, autotyping…)".into(), code: 2 };
    }
    Cli::Run(parsed)
}

fn usage(presets: &[String]) -> String {
    let mut text = String::from(
        "Usage : feather [--PRESET] [-n | -a] [DOSSIER | FICHIER]\n\
         \n\
         Sans chemin, Feather ouvre le dossier courant. Si Feather tourne déjà,\n\
         il y ouvre le chemin (la fenêtre du dossier passe au premier plan).\n\
         \n\
         Options :\n  \
           --PRESET     les réglages du preset presets/PRESET.toml, par-dessus settings.toml\n  \
           -n, --new-window\n               \
                        une nouvelle fenêtre, même si ce dossier est déjà ouvert\n  \
           -a, --add    ajoute le dossier à la dernière fenêtre de Feather (liste de\n               \
                        fichiers et ctrl-p), au lieu d'une fenêtre à lui\n  \
           --install NOM\n               \
                        installe un serveur de langage ou un outil (clangd,\n               \
                        basedpyright, bash-language-server, autotyping) et s'arrête\n  \
           --check FICHIER\n               \
                        vérifie une extension (.lua ou son dossier) ou un thème\n               \
                        (.toml) sans ouvrir l'éditeur\n  \
           --dump-api   écrit les définitions de l'API Lua pour lua-language-server\n  \
           --bench      mesure les performances (voir docs/DESIGN.md)\n  \
           --version    affiche la version\n  \
           --help       affiche cette aide\n",
    );
    if presets.is_empty() {
        text.push_str("\nAucun preset pour l'instant : la palette (ctrl-shift-p) → « Créer un preset ».\n");
    } else {
        text.push_str("\nPresets :\n");
        for name in presets {
            text.push_str(&format!("  --{name}\n"));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Cli {
        let presets = vec!["speed".to_string(), "exam".to_string()];
        parse(args.iter().map(|a| a.to_string()), &presets)
    }

    #[test]
    fn a_preset_is_an_option_of_its_own() {
        assert_eq!(
            run(&["--speed", "my project"]),
            Cli::Run(Args { path: Some("my project".into()), preset: Some("speed".into()), ..Args::default() })
        );
        assert_eq!(run(&["src/main.c"]), Cli::Run(Args { path: Some("src/main.c".into()), ..Args::default() }));
        assert_eq!(run(&[]), Cli::Run(Args::default()));
    }

    #[test]
    fn an_unknown_option_or_two_presets_are_refused() {
        let Cli::Exit { text, code: 2 } = run(&["--fast"]) else { panic!("refused") };
        assert!(text.contains("--fast") && text.contains("--speed") && text.contains("--exam"), "{text}");
        assert!(matches!(run(&["-speed"]), Cli::Exit { code: 2, .. }), "two dashes");
        assert!(matches!(run(&["--speed", "--exam"]), Cli::Exit { code: 2, .. }));
    }

    #[test]
    fn dash_n_forces_a_new_window() {
        for flag in ["-n", "--new-window"] {
            assert_eq!(run(&[flag, "."]), Cli::Run(Args { path: Some(".".into()), new_window: true, ..Args::default() }));
        }
    }

    #[test]
    fn dash_a_adds_the_folder_to_the_window() {
        for flag in ["-a", "--add"] {
            assert_eq!(run(&[flag, "tests"]), Cli::Run(Args { path: Some("tests".into()), add: true, ..Args::default() }));
        }
    }

    #[test]
    fn check_takes_a_path_and_dump_api_stands_alone() {
        assert_eq!(run(&["--check", "my.lua"]), Cli::Run(Args { check: Some("my.lua".into()), ..Args::default() }));
        assert!(matches!(run(&["--check"]), Cli::Exit { code: 2, .. }));
        assert_eq!(run(&["--dump-api"]), Cli::Run(Args { dump_api: true, ..Args::default() }));
    }

    #[test]
    fn install_takes_a_name() {
        assert_eq!(run(&["--install", "autotyping"]), Cli::Run(Args { install: Some("autotyping".into()), ..Args::default() }));
        assert!(matches!(run(&["--install"]), Cli::Exit { code: 2, .. }));
    }

    #[test]
    fn after_two_dashes_everything_is_a_path() {
        assert_eq!(run(&["--", "--speed"]), Cli::Run(Args { path: Some("--speed".into()), ..Args::default() }));
    }

    #[test]
    fn help_lists_the_presets() {
        let Cli::Exit { text, code: 0 } = run(&["--help"]) else { panic!("help") };
        assert!(text.contains("  --speed\n") && text.contains("  --exam\n"), "{text}");
        let Cli::Exit { text, .. } = parse(["-h".to_string()], &[]) else { panic!("help") };
        assert!(text.contains("Créer un preset"), "{text}");
    }
}
