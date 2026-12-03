//! What changed since the last commit, line by line, for the marks in the
//! editor's gutter (green: added, blue: changed, red: removed here). From
//! `git diff` on the saved file: the autosave keeps it close to live.

use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Added,
    Changed,
    /// Lines removed just after this one.
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub kind: Kind,
    /// Lines from 1, end excluded.
    pub lines: Range<usize>,
}

/// The file's changes since HEAD, or `None` when it is not in a git
/// repository, not tracked, or git is missing.
pub fn changes(path: &Path) -> Option<Vec<Change>> {
    let dir = path.parent()?;
    let tracked = Command::new("git").arg("-C").arg(dir).args(["ls-files", "--error-unmatch", "--"]).arg(path).output().ok()?;
    if !tracked.status.success() {
        return None;
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["diff", "--no-color", "--no-ext-diff", "-U0", "HEAD", "--"])
        .arg(path)
        .output()
        .ok()?;
    out.status.success().then(|| parse(&String::from_utf8_lossy(&out.stdout)))
}

/// A file's state in its repository, for the explorer's marks, from the
/// most to the least pressing: a folder shows its most pressing file's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileState {
    /// Committed, but the commit is not pushed yet.
    Unpushed,
    /// New and staged (git add).
    Added,
    /// New, never added.
    Untracked,
    /// Changed since the last commit.
    Modified,
}

/// The states of a repository's files that differ from what is pushed, by
/// absolute path, and of the folders that hold them (up to the repository's
/// top). Empty out of a repository or without git.
pub fn repo_states(dir: &Path) -> HashMap<PathBuf, FileState> {
    let mut states = HashMap::new();
    let Some(top) = git_text(dir, &["rev-parse", "--show-toplevel"]).map(|t| PathBuf::from(t.trim())) else {
        return states;
    };
    let top = top.canonicalize().unwrap_or(top);
    if let Some(status) = git_text(&top, &["status", "--porcelain=v1", "-z", "--untracked-files=all"]) {
        let mut entries = status.split('\0');
        while let Some(entry) = entries.next() {
            if entry.len() < 4 {
                continue;
            }
            let (code, path) = entry.split_at(3);
            let code = code.as_bytes();
            // A rename or a copy is followed by the old name.
            if matches!(code[0], b'R' | b'C') {
                entries.next();
            }
            let state = match (code[0], code[1]) {
                (b'?', b'?') => FileState::Untracked,
                (b'!', b'!') => continue,
                (b'D', _) | (_, b'D') => continue,
                (b'A', _) => FileState::Added,
                _ => FileState::Modified,
            };
            mark(&mut states, &top, &top.join(path), state);
        }
    }
    // Committed, not pushed: the commits that no remote has (only when there
    // is a remote: a repository that never pushes is not behind).
    let has_remote = git_text(&top, &["remote"]).is_some_and(|r| !r.trim().is_empty());
    if has_remote {
        let log = git_text(&top, &["-c", "core.quotePath=false", "log", "--name-only", "--format=", "HEAD", "--not", "--remotes"]);
        for name in log.iter().flat_map(|l| l.lines()).filter(|l| !l.is_empty()) {
            let path = top.join(name);
            if path.exists() {
                mark(&mut states, &top, &path, FileState::Unpushed);
            }
        }
    }
    states
}

/// `path` and its folders up to `top` get `state`, unless they have a more
/// pressing one.
fn mark(states: &mut HashMap<PathBuf, FileState>, top: &Path, path: &Path, state: FileState) {
    for at in path.ancestors() {
        let slot = states.entry(at.to_path_buf()).or_insert(state);
        if *slot < state {
            *slot = state;
        }
        if at == top {
            break;
        }
    }
}

fn git_text(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The hunks of a `git diff -U0`: `@@ -old,count +new,count @@`.
pub fn parse(diff: &str) -> Vec<Change> {
    let mut found = Vec::new();
    for line in diff.lines().filter(|l| l.starts_with("@@ ")) {
        let mut parts = line.split_whitespace().skip(1);
        let (Some(old), Some(new)) = (parts.next(), parts.next()) else { continue };
        let span = |s: &str| -> Option<(usize, usize)> {
            let s = &s[1..];
            let mut it = s.split(',');
            let start = it.next()?.parse().ok()?;
            let count = it.next().map_or(Some(1), |c| c.parse().ok())?;
            Some((start, count))
        };
        let (Some((_, removed)), Some((start, added))) = (span(old), span(new)) else { continue };
        let change = match (removed, added) {
            (_, 0) => Change { kind: Kind::Removed, lines: start.max(1)..start.max(1) + 1 },
            (0, n) => Change { kind: Kind::Added, lines: start..start + n },
            (_, n) => Change { kind: Kind::Changed, lines: start..start + n },
        };
        found.push(change);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_become_added_changed_and_removed_lines() {
        let diff = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -3,0 +4,2 @@ ctx\n+a\n+b\n@@ -10 +12 @@\n-x\n+y\n@@ -20,3 +21,0 @@\n-p\n";
        assert_eq!(
            parse(diff),
            [
                Change { kind: Kind::Added, lines: 4..6 },
                Change { kind: Kind::Changed, lines: 12..13 },
                Change { kind: Kind::Removed, lines: 21..22 },
            ]
        );
    }

    #[test]
    fn a_tracked_file_edited_since_the_commit() {
        let dir = std::env::temp_dir().join(format!("feather-test-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap()
        };
        if !git(&["init", "-q"]).status.success() {
            return; // no git here
        }
        std::fs::write(dir.join("a.c"), "one\ntwo\nthree\n").unwrap();
        git(&["add", "a.c"]);
        git(&["commit", "-qm", "first"]);
        std::fs::write(dir.join("a.c"), "one\nTWO\nthree\nfour\n").unwrap();
        assert_eq!(
            changes(&dir.join("a.c")).unwrap(),
            [Change { kind: Kind::Changed, lines: 2..3 }, Change { kind: Kind::Added, lines: 4..5 }]
        );
        std::fs::write(dir.join("new.c"), "x\n").unwrap();
        assert_eq!(changes(&dir.join("new.c")), None, "not tracked: no marks");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_repository_says_what_is_changed_new_and_not_pushed() {
        use super::{FileState, repo_states};
        let root = std::env::temp_dir().join(format!("feather-test-repo-states-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (remote, dir) = (root.join("remote.git"), root.join("work"));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main"])
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        std::process::Command::new("git").args(["init", "-q", "--bare"]).arg(&remote).output().unwrap();
        git(&["init", "-q"]);
        git(&["remote", "add", "origin", remote.to_str().unwrap()]);
        std::fs::write(dir.join("pushed.c"), "a\n").unwrap();
        std::fs::write(dir.join("src/same.c"), "a\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "one"]);
        git(&["push", "-q", "origin", "HEAD:main"]);
        std::fs::write(dir.join("src/later.c"), "b\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "two"]);
        std::fs::write(dir.join("pushed.c"), "changed\n").unwrap();
        std::fs::write(dir.join("fresh.c"), "c\n").unwrap();
        std::fs::write(dir.join("staged.c"), "d\n").unwrap();
        git(&["add", "staged.c"]);

        let dir = dir.canonicalize().unwrap();
        let states = repo_states(&dir.join("src"));
        assert_eq!(states.get(&dir.join("pushed.c")), Some(&FileState::Modified));
        assert_eq!(states.get(&dir.join("fresh.c")), Some(&FileState::Untracked));
        assert_eq!(states.get(&dir.join("staged.c")), Some(&FileState::Added));
        assert_eq!(states.get(&dir.join("src/later.c")), Some(&FileState::Unpushed));
        assert_eq!(states.get(&dir.join("src")), Some(&FileState::Unpushed), "a folder: its files' state");
        assert_eq!(states.get(&dir.join("src/same.c")), None, "pushed and unchanged: nothing");
        assert_eq!(states.get(&dir), Some(&FileState::Modified), "the top: the most pressing");
        std::fs::remove_dir_all(root).unwrap();
    }
}
