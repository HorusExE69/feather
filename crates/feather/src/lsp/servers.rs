//! The language servers Feather knows, and where their programs are.

use std::path::{Path, PathBuf};

use super::install::{self, Recipe};

pub struct ServerSpec {
    pub name: &'static str,
    /// The program, looked for in Feather's servers folder, then the PATH.
    pub command: &'static str,
    pub args: &'static [&'static str],
    /// Feather's language names (see `editor_panel::language_for`).
    pub languages: &'static [&'static str],
    /// Characters after which completion opens by itself (besides letters).
    pub triggers: &'static [char],
    /// How Feather installs it.
    pub recipe: Recipe,
    /// Its settings (JSON), given when it asks for its configuration.
    pub settings: &'static str,
    /// What installing it downloads (and takes), roughly.
    pub size: &'static str,
}

pub const SERVERS: &[ServerSpec] = &[
    ServerSpec {
        name: "clangd",
        command: "clangd",
        // No index written into the project (.cache/clangd), which could end
        // up committed; no #include added behind your back; labels without
        // the space or dot clangd puts in front for that.
        args: &["--background-index=false", "--header-insertion=never", "--header-insertion-decorators=false"],
        languages: &["c", "cpp"],
        triggers: &['.', '>', ':', '"', '<', '/'],
        recipe: Recipe::GitHub { repo: "clangd/clangd", prefix: "clangd-", program: "clangd" },
        settings: "{}",
        // Measured with clangd 23.1.0: a 118 MB archive, 225 MB unpacked.
        size: "120 Mo, 225 Mo installé",
    },
    ServerSpec {
        name: "basedpyright",
        command: "basedpyright-langserver",
        args: &["--stdio"],
        languages: &["python"],
        triggers: &['.'],
        // From PyPI, which brings its own Node (the 42 machines' is too old).
        recipe: Recipe::Pip { package: "basedpyright" },
        // basedpyright's own default (\"recommended\") reports an unused
        // file.write() result or two strings side by side; \"standard\" is
        // pyright's usual level, close to mypy's. A pyrightconfig.json or a
        // [tool.basedpyright] of the project still wins.
        settings: r#"{ "basedpyright": { "analysis": { "typeCheckingMode": "standard" } } }"#,
        size: "≈ 50 Mo",
    },
    ServerSpec {
        name: "bash-language-server",
        command: "bash-language-server",
        args: &["start"],
        languages: &["bash"],
        triggers: &['$', '-'],
        recipe: Recipe::Npm { package: "bash-language-server" },
        settings: "{}",
        size: "≈ 10 Mo",
    },
    // Not a server: a tool, for the pytypes extension (adds the obvious
    // type annotations to a Python file).
    ServerSpec {
        name: "autotyping",
        command: "autotyping",
        args: &[],
        languages: &[],
        triggers: &[],
        recipe: Recipe::Pip { package: "autotyping" },
        settings: "{}",
        // Measured: 30 MB on disk, its Python environment included.
        size: "≈ 3 Mo, 30 Mo installé",
    },
];

/// A program an extension asks for by name (`feather.find`): the copy
/// Feather installed, or one in the PATH.
pub fn find_tool(name: &str) -> Option<PathBuf> {
    match spec_by_name(name) {
        Some(spec) => find_command_in(servers_dir().as_deref(), spec),
        None => path_candidates(name).into_iter().find(|p| is_executable(p)),
    }
}

pub fn spec_for(language: &str) -> Option<&'static ServerSpec> {
    SERVERS.iter().find(|s| s.languages.contains(&language))
}

/// The protocol's name for a language.
pub fn language_id(language: &str) -> &'static str {
    match language {
        "c" => "c",
        "cpp" => "cpp",
        "python" => "python",
        "bash" => "shellscript",
        _ => "plaintext",
    }
}

/// Where Feather installs servers: `<local data>/feather/servers`.
pub fn servers_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FEATHER_SERVERS_DIR") {
        return Some(PathBuf::from(dir));
    }
    dirs::data_local_dir().map(|d| d.join("feather").join("servers"))
}

pub fn spec_by_name(name: &str) -> Option<&'static ServerSpec> {
    SERVERS.iter().find(|s| s.name == name)
}

/// The program of a server: the copy Feather installed, one put in its
/// `bin/` folder by hand, then the PATH.
pub fn find_command_in(servers: Option<&Path>, spec: &ServerSpec) -> Option<PathBuf> {
    if let Some(installed) = servers.and_then(|dir| install::installed(dir, spec)) {
        return Some(installed.command);
    }
    let own = servers.map(|d| d.join("bin").join(spec.command));
    own.into_iter().chain(path_candidates(spec.command)).find(|p| is_executable(p))
}

fn path_candidates(command: &str) -> Vec<PathBuf> {
    let Some(path) = std::env::var_os("PATH") else { return Vec::new() };
    std::env::split_paths(&path)
        .flat_map(|dir| {
            let plain = dir.join(command);
            if cfg!(windows) { vec![plain.with_extension("exe"), plain.with_extension("cmd"), plain] } else { vec![plain] }
        })
        .collect()
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// clangd's flags for a file with no compile_commands.json: the warnings
/// 42 asks for, and the project's include folders (include/, includes/,
/// inc/, also one level down, as in libft/includes).
pub fn clangd_fallback_flags(root: &Path) -> Vec<String> {
    const NAMES: &[&str] = &["include", "includes", "inc", "headers"];
    let mut flags = vec!["-Wall".to_string(), "-Wextra".to_string()];
    let mut dirs = vec![root.to_path_buf()];
    if let Ok(entries) = std::fs::read_dir(root) {
        let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        children.sort();
        dirs.extend(children.into_iter().filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))));
    }
    for dir in dirs {
        for name in NAMES {
            let include = dir.join(name);
            if include.is_dir() {
                flags.push(format!("-I{}", include.display()));
            }
        }
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_has_its_server() {
        assert_eq!(spec_for("c").unwrap().name, "clangd");
        assert_eq!(spec_for("cpp").unwrap().name, "clangd");
        assert_eq!(spec_for("python").unwrap().name, "basedpyright");
        assert_eq!(spec_for("bash").unwrap().name, "bash-language-server");
        assert!(spec_for("markdown").is_none());
        assert_eq!(language_id("bash"), "shellscript");
    }

    #[test]
    fn clangd_finds_the_include_folders_of_a_42_project() {
        let root = std::env::temp_dir().join(format!("feather-test-includes-{}", std::process::id()));
        for dir in ["includes", "libft/includes", "src", ".git/include"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let flags = clangd_fallback_flags(&root);
        assert_eq!(
            flags,
            [
                "-Wall".to_string(),
                "-Wextra".to_string(),
                format!("-I{}", root.join("includes").display()),
                format!("-I{}", root.join("libft/includes").display()),
            ]
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
