//! Config sync: the config folder (settings, keys, presets, themes,
//! extensions) is kept in a private git repo, `[sync] repo = "…"`. Feather
//! syncs at launch, 30 seconds after a change, every 5 minutes, and from the
//! palette. Language servers, sessions and the window's layout stay on each
//! machine: they live in other folders.
//!
//! It drives the `git` command (with the user's own SSH keys or credential
//! helper) and never asks anything: no password prompt, a time limit, and a
//! failure becomes a message in the status bar.
//!
//! The first sync on a machine: an empty repo receives this machine's
//! config; a repo that has one replaces it, the old folder being kept in the
//! state folder (config-backup-…).

use crate::i18n::{t, tf};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// What a sync did.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Nothing to send, nothing new.
    UpToDate,
    /// This machine's changes sent, others' received, or both.
    Synced { received: bool, sent: bool },
    /// The repo was empty: it now has this machine's config.
    Initialized,
    /// The repo's config replaced this machine's, kept in `backup`.
    Adopted { backup: Option<PathBuf> },
}

impl Outcome {
    pub fn describe(&self) -> String {
        match self {
            Outcome::UpToDate => t("Config déjà à jour").into(),
            Outcome::Synced { received: true, sent: true } => t("Config envoyée et mise à jour").into(),
            Outcome::Synced { received: true, .. } => t("Config mise à jour depuis le dépôt").into(),
            Outcome::Synced { .. } => t("Config envoyée").into(),
            Outcome::Initialized => t("Dépôt de config créé avec la config de cette machine").into(),
            Outcome::Adopted { backup: Some(b) } => {
                tf("Config du dépôt adoptée (l'ancienne est dans {})", &[&b.display().to_string()])
            }
            Outcome::Adopted { backup: None } => t("Config du dépôt adoptée").into(),
        }
    }
}

/// Longest a git command may take (a fetch over a slow network).
const TIMEOUT: Duration = Duration::from_secs(60);
/// A change is sent once the folder has been quiet this long.
const QUIET: Duration = Duration::from_secs(30);
/// Others' changes are fetched this often while Feather runs.
const EVERY: Duration = Duration::from_secs(5 * 60);

/// One sync at a time (the loop and the palette's command).
static RUNNING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The palette asked for a sync now.
#[derive(Default)]
pub struct Requested(pub bool);

impl gpui_kit::Global for Requested {}

/// Syncs in the background for the whole app (every window): at launch,
/// after a change, every 5 minutes, and when asked. `notice` shows a message
/// in the windows.
pub fn start(notice: impl Fn(String, &mut gpui_kit::App) + 'static, cx: &mut gpui_kit::App) {
    use gpui_kit::AppContext as _;
    cx.set_global(Requested::default());
    if cfg!(test) {
        return;
    }
    let dir = crate::config::config_dir();
    let backups = crate::session::state_dir().unwrap_or_else(|| std::env::temp_dir().join("feather"));
    cx.spawn(async move |cx| {
        let mut watch = ConfigWatch::default();
        watch.changed(&dir);
        let mut changed_at: Option<Instant> = None;
        let mut synced_at: Option<Instant> = None;
        let mut synced_repo: Option<String> = None;
        loop {
            let (repo, requested) = cx.update(|cx| {
                let repo = cx.global::<crate::config::Settings>().sync.repo().map(str::to_string);
                (repo, std::mem::take(&mut cx.global_mut::<Requested>().0))
            });
            match repo {
                None => {
                    if requested {
                        cx.update(|cx| {
                            notice(t("Pas de dépôt de synchronisation : [sync] repo dans settings.toml").into(), cx)
                        });
                    }
                }
                Some(repo) => {
                    if watch.changed(&dir) {
                        changed_at = Some(Instant::now());
                    }
                    let due = requested
                        || synced_repo.as_ref() != Some(&repo)
                        || changed_at.is_some_and(|t| t.elapsed() >= QUIET)
                        || synced_at.is_some_and(|t| t.elapsed() >= EVERY);
                    if due {
                        let (dir2, repo2, backups2) = (dir.clone(), repo.clone(), backups.clone());
                        let result = cx.background_spawn(async move { sync(&dir2, &repo2, &backups2) }).await;
                        // What the sync itself wrote is not a change to send.
                        watch.changed(&dir);
                        changed_at = None;
                        synced_at = Some(Instant::now());
                        synced_repo = Some(repo);
                        cx.update(|cx| {
                            let error = result.as_ref().err().map(|e| tf("Synchronisation : {}", &[first_line(e)]));
                            cx.global_mut::<crate::config::ConfigErrors>().sync = error;
                            match &result {
                                Ok(outcome @ (Outcome::Initialized | Outcome::Adopted { .. })) => {
                                    notice(outcome.describe(), cx)
                                }
                                Ok(outcome) if requested => notice(outcome.describe(), cx),
                                Err(e) if requested => notice(tf("Synchronisation : {}", &[first_line(e)]), cx),
                                _ => {}
                            }
                            cx.refresh_windows();
                        });
                    }
                }
            }
            cx.background_executor().timer(Duration::from_secs(2)).await;
        }
    })
    .detach();
}

/// Syncs `dir` with `repo`. `backups`: where a replaced config goes.
pub fn sync(dir: &Path, repo: &str, backups: &Path) -> Result<Outcome, String> {
    let _one = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    if !dir.join(".git").exists() {
        return first_sync(dir, repo, backups);
    }
    if git(dir, &["remote", "get-url", "origin"]).ok().as_deref() != Some(repo) {
        // The repo changed in the settings: the new one from now on.
        let _ = git(dir, &["remote", "remove", "origin"]);
        git(dir, &["remote", "add", "origin", repo])?;
        git(dir, &["fetch", "origin"])?;
        let branch = remote_branch(dir)?;
        git(dir, &["branch", "--set-upstream-to", &format!("origin/{branch}")])?;
    }
    let committed = commit_all(dir)?;
    let before = git(dir, &["rev-parse", "HEAD"])?;
    git(dir, &["fetch", "origin"])?;
    let upstream = git(dir, &["rev-parse", "@{u}"])?;
    let received = git(dir, &["merge-base", "--is-ancestor", &upstream, "HEAD"]).is_err();
    if received {
        if let Err(e) = git_as_someone(dir, &["rebase", "@{u}"]) {
            let _ = git(dir, &["rebase", "--abort"]);
            // Leave the local commit undone, so that the files stay as the
            // user wrote them and the next sync tries again.
            if committed {
                let _ = git(dir, &["reset", "-q", &format!("{before}~1")]);
            }
            return Err(tf(
                "conflit avec le dépôt de config ({}) : à régler à la main dans {}",
                &[first_line(&e), &dir.display().to_string()],
            ));
        }
    }
    let ahead = git(dir, &["rev-list", "--count", "@{u}..HEAD"])?.parse::<u32>().unwrap_or(0) > 0;
    if ahead {
        git(dir, &["push", "origin", "HEAD"])?;
    }
    Ok(if !received && !ahead { Outcome::UpToDate } else { Outcome::Synced { received, sent: ahead } })
}

fn first_sync(dir: &Path, repo: &str, backups: &Path) -> Result<Outcome, String> {
    let refs = git(Path::new("."), &["ls-remote", "--heads", repo])?;
    if refs.trim().is_empty() {
        // An empty repo: this machine's config goes in.
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        git(dir, &["init", "-q"])?;
        git(dir, &["checkout", "-q", "-b", "main"])?;
        git(dir, &["remote", "add", "origin", repo])?;
        commit_all(dir)?;
        git(dir, &["push", "-q", "-u", "origin", "main"])?;
        return Ok(Outcome::Initialized);
    }
    // The repo has a config: cloned next to the folder, then put in its place.
    let parent = dir.parent().ok_or("dossier de config sans parent")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "feather".into());
    let clone = parent.join(format!(".{name}.sync-clone"));
    let _ = std::fs::remove_dir_all(&clone);
    git(parent, &["clone", "-q", repo, &clone.to_string_lossy()])?;
    let has_files = std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some());
    let backup = if has_files {
        std::fs::create_dir_all(backups).map_err(|e| e.to_string())?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let backup = backups.join(format!("config-backup-{stamp}"));
        move_dir(dir, &backup)?;
        Some(backup)
    } else {
        let _ = std::fs::remove_dir(dir);
        None
    };
    move_dir(&clone, dir)?;
    Ok(Outcome::Adopted { backup })
}

/// Renames, or copies then removes across file systems (the state folder
/// may be on another disk than the config).
fn move_dir(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    copy_dir(from, to).map_err(|e| format!("copie de {} : {e}", from.display()))?;
    std::fs::remove_dir_all(from).map_err(|e| e.to_string())
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The branch the remote's HEAD points to (main, master…).
fn remote_branch(dir: &Path) -> Result<String, String> {
    let _ = git(dir, &["remote", "set-head", "origin", "--auto"]);
    let head = git(dir, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]).unwrap_or_else(|_| "origin/main".into());
    Ok(head.trim_start_matches("origin/").to_string())
}

/// Commits every change, named after this machine. False: nothing to commit.
fn commit_all(dir: &Path) -> Result<bool, String> {
    git(dir, &["add", "-A"])?;
    if git(dir, &["diff", "--cached", "--quiet"]).is_ok() {
        return Ok(false);
    }
    let message = format!("Feather : config de {}", machine_name());
    git_as_someone(dir, &["commit", "-q", "-m", &message])?;
    Ok(true)
}

/// Runs a git command that writes commits (commit, rebase) as the user's git
/// name when there is one, else as Feather: a machine where git was never set
/// up must still sync.
fn git_as_someone(dir: &Path, args: &[&str]) -> Result<String, String> {
    let known = |key| git(dir, &["config", key]).is_ok_and(|v| !v.is_empty());
    let mut all = Vec::new();
    if !known("user.name") {
        all.extend(["-c", "user.name=Feather"]);
    }
    if !known("user.email") {
        all.extend(["-c", "user.email=feather@localhost"]);
    }
    all.extend(args);
    git(dir, &all)
}

pub fn machine_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "cette machine".into())
}

fn first_line(text: &str) -> &str {
    text.lines().find(|l| !l.trim().is_empty()).unwrap_or(text).trim()
}

/// Runs git in `dir`; its output (trimmed) or its error message.
pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        // Never wait for someone to type: no password prompt, no SSH question.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=15")
        .env("GIT_EDITOR", "true")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git introuvable ({e})"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() > TIMEOUT => {
                let _ = child.kill();
                return Err(format!("git {} : pas de réponse après {} s", args.join(" "), TIMEOUT.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if err.is_empty() { format!("git {} a échoué", args.join(" ")) } else { err })
    }
}

/// Notices changes in the config folder (git's own folder left out), down
/// to the files of an extension's folder.
#[derive(Default)]
pub struct ConfigWatch {
    seen: Vec<(PathBuf, Option<std::time::SystemTime>)>,
}

impl ConfigWatch {
    pub fn changed(&mut self, dir: &Path) -> bool {
        let mut now = Vec::new();
        let mut stack = vec![(dir.to_path_buf(), 0)];
        while let Some((current, depth)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&current) else { continue };
            for entry in entries.flatten() {
                if entry.file_name() == ".git" {
                    continue;
                }
                let path = entry.path();
                now.push((path.clone(), entry.metadata().and_then(|m| m.modified()).ok()));
                if depth < 3 && path.is_dir() {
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

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{Outcome, git, sync};

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("feather-test-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn bare(root: &Path) -> String {
        let repo = root.join("remote.git");
        git(root, &["init", "-q", "--bare", "-b", "main", &repo.to_string_lossy()]).unwrap();
        repo.to_string_lossy().into_owned()
    }

    fn write(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(path: PathBuf) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn the_first_machine_fills_the_repo_and_the_second_adopts_it() {
        let root = scratch("first");
        let repo = bare(&root.0);
        let (a, b, backups) = (root.0.join("a/feather"), root.0.join("b/feather"), root.0.join("state"));
        write(a.join("settings.toml"), "theme = \"Verdant\"\n");
        write(a.join("extensions/todo/init.lua"), "-- todo\n");
        assert_eq!(sync(&a, &repo, &backups), Ok(Outcome::Initialized));
        assert_eq!(sync(&a, &repo, &backups), Ok(Outcome::UpToDate));

        write(b.join("settings.toml"), "theme = \"light\"\n");
        let Ok(Outcome::Adopted { backup: Some(backup) }) = sync(&b, &repo, &backups) else { panic!("adopted") };
        assert_eq!(read(b.join("settings.toml")), "theme = \"Verdant\"\n");
        assert_eq!(read(b.join("extensions/todo/init.lua")), "-- todo\n");
        assert_eq!(read(backup.join("settings.toml")), "theme = \"light\"\n", "the old config is kept");
    }

    #[test]
    fn a_change_goes_to_the_other_machine() {
        let root = scratch("change");
        let repo = bare(&root.0);
        let (a, b, backups) = (root.0.join("a/feather"), root.0.join("b/feather"), root.0.join("state"));
        write(a.join("settings.toml"), "theme = \"dark\"\n");
        sync(&a, &repo, &backups).unwrap();
        sync(&b, &repo, &backups).unwrap();

        write(a.join("settings.toml"), "theme = \"Verdant\"\n");
        write(a.join("presets/speed.toml"), "[editor]\n");
        assert_eq!(sync(&a, &repo, &backups), Ok(Outcome::Synced { received: false, sent: true }));
        // Meanwhile, b changed another file: both are kept.
        write(b.join("keymap.toml"), "# b\n");
        assert_eq!(sync(&b, &repo, &backups), Ok(Outcome::Synced { received: true, sent: true }));
        assert_eq!(read(b.join("settings.toml")), "theme = \"Verdant\"\n");
        assert!(b.join("presets/speed.toml").exists());
        assert_eq!(sync(&a, &repo, &backups), Ok(Outcome::Synced { received: true, sent: false }));
        assert_eq!(read(a.join("keymap.toml")), "# b\n");
    }

    #[test]
    fn a_conflict_leaves_the_local_files_as_they_were() {
        let root = scratch("conflict");
        let repo = bare(&root.0);
        let (a, b, backups) = (root.0.join("a/feather"), root.0.join("b/feather"), root.0.join("state"));
        write(a.join("settings.toml"), "theme = \"dark\"\n");
        sync(&a, &repo, &backups).unwrap();
        sync(&b, &repo, &backups).unwrap();
        write(a.join("settings.toml"), "theme = \"Verdant\"\n");
        sync(&a, &repo, &backups).unwrap();
        write(b.join("settings.toml"), "theme = \"light\"\n");
        let error = sync(&b, &repo, &backups).unwrap_err();
        assert!(error.contains("conflit"), "{error}");
        assert_eq!(read(b.join("settings.toml")), "theme = \"light\"\n", "what b wrote stays");
        // Still a conflict next time, and still nothing lost.
        assert!(sync(&b, &repo, &backups).is_err());
        assert_eq!(read(b.join("settings.toml")), "theme = \"light\"\n");
    }

    #[test]
    fn an_unreachable_repo_is_an_error_not_a_wait() {
        let root = scratch("unreachable");
        let dir = root.0.join("feather");
        write(dir.join("settings.toml"), "");
        let missing = root.0.join("nothing-here.git").to_string_lossy().into_owned();
        assert!(sync(&dir, &missing, &root.0.join("state")).is_err());
        assert!(!dir.join(".git").exists(), "the folder is untouched");
    }
}
