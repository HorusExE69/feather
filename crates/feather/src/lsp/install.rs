//! Installing language servers without sudo, into Feather's servers folder:
//! a release archive from GitHub (clangd), a Python package in a private
//! environment (basedpyright, which brings its own Node), or an npm package
//! (needs Node 18 or newer).
//!
//! Downloads go through the system's `curl`, archives through `unzip` (or
//! `tar` on Windows): nothing more in Feather itself. Each installed server
//! has a `feather.toml` in its folder saying where its program is.

use crate::i18n::tf;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

use serde::{Deserialize, Serialize};

use super::servers::ServerSpec;

pub enum Recipe {
    /// The latest release of `repo`: the asset named `<prefix><os>-….zip`,
    /// unpacked; the program is the file `program` found inside.
    GitHub { repo: &'static str, prefix: &'static str, program: &'static str },
    /// `package` from PyPI, in a virtual environment of its own.
    Pip { package: &'static str },
    /// `package` from npm.
    Npm { package: &'static str },
}

/// What `feather.toml` records of an installed server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Installed {
    pub command: PathBuf,
    pub version: String,
}

pub fn server_dir(servers: &Path, spec: &ServerSpec) -> PathBuf {
    servers.join(spec.name)
}

/// The installed copy of a server, if any (and its program is there).
pub fn installed(servers: &Path, spec: &ServerSpec) -> Option<Installed> {
    let text = std::fs::read_to_string(server_dir(servers, spec).join("feather.toml")).ok()?;
    let installed: Installed = toml::from_str(&text).ok()?;
    installed.command.is_file().then_some(installed)
}

/// Installs (or updates) `spec` into `servers`. Blocking: run it off the
/// interface's thread. Returns the installed version.
pub fn install(servers: &Path, spec: &ServerSpec) -> Result<Installed, String> {
    let dir = server_dir(servers, spec);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{} : {e}", dir.display()))?;
    let installed = match &spec.recipe {
        Recipe::GitHub { repo, prefix, program } => install_github(&dir, repo, prefix, program)?,
        Recipe::Pip { package } => install_pip(&dir, package, spec.command)?,
        Recipe::Npm { package } => install_npm(&dir, package, spec.command)?,
    };
    let manifest = toml::to_string(&installed).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("feather.toml"), manifest).map_err(|e| e.to_string())?;
    Ok(installed)
}

/// Removes Feather's copy of a server (never one from the PATH).
pub fn remove(servers: &Path, spec: &ServerSpec) -> Result<(), String> {
    let dir = server_dir(servers, spec);
    if dir.exists() { std::fs::remove_dir_all(&dir).map_err(|e| e.to_string()) } else { Ok(()) }
}

/// The word release assets use for this system.
fn os_word() -> &'static str {
    if cfg!(target_os = "macos") {
        "mac"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// The asset for this system: `<prefix><os>-….zip`.
fn pick_asset<'a>(assets: &'a [Asset], prefix: &str, os: &str) -> Option<&'a Asset> {
    let start = format!("{prefix}{os}-");
    assets.iter().find(|a| a.name.starts_with(&start) && a.name.ends_with(".zip"))
}

fn install_github(dir: &Path, repo: &str, prefix: &str, program: &str) -> Result<Installed, String> {
    let json = run_output(
        Command::new("curl").args(["-fsSL", "--connect-timeout", "20", "-H", "Accept: application/vnd.github+json"]).arg(
            format!("https://api.github.com/repos/{repo}/releases/latest"),
        ),
    )?;
    let release: Release = serde_json::from_str(&json).map_err(|e| tf("GitHub : réponse illisible ({})", &[&e.to_string()]))?;
    let asset = pick_asset(&release.assets, prefix, os_word())
        .ok_or_else(|| tf("pas d'archive {}{}-….zip dans {} {}", &[&prefix.to_string(), &os_word().to_string(), &repo.to_string(), &release.tag_name]))?;
    let archive = dir.join("download.zip");
    let partial = dir.join("download.zip.part");
    run(Command::new("curl")
        .args(["-fL", "--retry", "2", "--connect-timeout", "20", "--max-time", "1200", "-o"])
        .arg(&partial)
        .arg(&asset.browser_download_url))?;
    std::fs::rename(&partial, &archive).map_err(|e| e.to_string())?;
    let target = dir.join(&release.tag_name);
    let _ = std::fs::remove_dir_all(&target);
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    let unpacked = if cfg!(windows) {
        run(Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(&target))
    } else {
        run(Command::new("unzip").args(["-q", "-o"]).arg(&archive).arg("-d").arg(&target))
    };
    let _ = std::fs::remove_file(&archive);
    unpacked?;
    let name = if cfg!(windows) { format!("{program}.exe") } else { program.to_string() };
    let command = find_file(&target, &name).ok_or_else(|| tf("{} introuvable dans l'archive", &[&name.to_string()]))?;
    make_executable(&command);
    // Older versions go.
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path != target {
                let _ = std::fs::remove_dir_all(path);
            }
        }
    }
    Ok(Installed { command, version: release.tag_name })
}

fn install_pip(dir: &Path, package: &str, command: &str) -> Result<Installed, String> {
    let venv = dir.join("venv");
    let python = if cfg!(windows) { "python" } else { "python3" };
    if !venv.exists() {
        run(Command::new(python).args(["-m", "venv"]).arg(&venv))?;
    }
    let bin = venv.join(if cfg!(windows) { "Scripts" } else { "bin" });
    run(Command::new(bin.join(python)).args(["-m", "pip", "install", "--quiet", "--upgrade", package]))?;
    let version = run_output(Command::new(bin.join(python)).args(["-m", "pip", "show", package]))
        .ok()
        .and_then(|show| show.lines().find_map(|l| l.strip_prefix("Version:").map(|v| v.trim().to_string())))
        .unwrap_or_default();
    let program = bin.join(if cfg!(windows) { format!("{command}.exe") } else { command.to_string() });
    if !program.is_file() {
        return Err(tf("{} introuvable après l'installation", &[&program.display().to_string()]));
    }
    Ok(Installed { command: program, version })
}

fn install_npm(dir: &Path, package: &str, command: &str) -> Result<Installed, String> {
    let node = run_output(Command::new("node").arg("--version")).map_err(|_| "Node n'est pas installé".to_string())?;
    let major = node.trim().trim_start_matches('v').split('.').next().and_then(|m| m.parse::<u32>().ok()).unwrap_or(0);
    if major < 18 {
        return Err(tf("Node {} est trop ancien pour {} (il faut 18 ou plus)", &[node.trim(), &package.to_string()]));
    }
    run(Command::new("npm").args(["install", "--silent", "--prefix"]).arg(dir).arg(package))?;
    let program = dir.join("node_modules").join(".bin").join(if cfg!(windows) { format!("{command}.cmd") } else { command.to_string() });
    if !program.is_file() {
        return Err(tf("{} introuvable après l'installation", &[&program.display().to_string()]));
    }
    Ok(Installed { command: program, version: String::new() })
}

fn run(command: &mut Command) -> Result<(), String> {
    run_output(command).map(|_| ())
}

/// Runs a program; its error output becomes the error.
fn run_output(command: &mut Command) -> Result<String, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command.output().map_err(|e| format!("{program} : {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let error = String::from_utf8_lossy(&output.stderr);
        let last = error.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("échec");
        Err(format!("{program} : {}", last.trim()))
    }
}

/// A file named `name` under `dir`, preferring one in a `bin` folder.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|n| n == name) {
                found.push(path);
            }
        }
    }
    found.sort_by_key(|p| !p.parent().is_some_and(|d| d.ends_with("bin")));
    found.into_iter().next()
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Ok(meta) = path.metadata() {
            let mut permissions = meta.permissions();
            permissions.set_mode(permissions.mode() | 0o755);
            let _ = std::fs::set_permissions(path, permissions);
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> Asset {
        Asset { name: name.into(), browser_download_url: format!("https://example.invalid/{name}") }
    }

    #[test]
    fn the_archive_for_this_system_is_picked() {
        let assets = vec![
            asset("clangd_indexing_tools-linux-19.1.2.zip"),
            asset("clangd-linux-19.1.2.zip"),
            asset("clangd-mac-19.1.2.zip"),
            asset("clangd-windows-19.1.2.zip"),
            asset("clangd-linux-19.1.2.zip.sha256"),
        ];
        assert_eq!(pick_asset(&assets, "clangd-", "linux").unwrap().name, "clangd-linux-19.1.2.zip");
        assert_eq!(pick_asset(&assets, "clangd-", "mac").unwrap().name, "clangd-mac-19.1.2.zip");
        assert!(pick_asset(&assets, "clangd-", "freebsd").is_none());
    }

    #[test]
    fn the_program_is_found_in_the_unpacked_tree_and_recorded() {
        let servers = std::env::temp_dir().join(format!("feather-test-install-{}", std::process::id()));
        let spec = crate::lsp::servers::spec_for("c").unwrap();
        let tree = server_dir(&servers, spec).join("19.1.2/clangd_19.1.2");
        std::fs::create_dir_all(tree.join("bin")).unwrap();
        std::fs::create_dir_all(tree.join("lib/clang")).unwrap();
        std::fs::write(tree.join("bin/clangd"), "").unwrap();
        std::fs::write(tree.join("lib/clang/clangd"), "").unwrap();
        let command = find_file(&server_dir(&servers, spec), "clangd").unwrap();
        assert_eq!(command, tree.join("bin/clangd"), "the one in bin/");

        assert_eq!(installed(&servers, spec), None, "nothing recorded yet");
        let record = Installed { command: command.clone(), version: "19.1.2".into() };
        std::fs::write(server_dir(&servers, spec).join("feather.toml"), toml::to_string(&record).unwrap()).unwrap();
        assert_eq!(installed(&servers, spec), Some(record));
        remove(&servers, spec).unwrap();
        assert_eq!(installed(&servers, spec), None);
        std::fs::remove_dir_all(servers).unwrap();
    }
}
