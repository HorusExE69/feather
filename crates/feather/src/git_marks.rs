//! What changed since the last commit, line by line, for the marks in the
//! editor's gutter (green: added, blue: changed, red: removed here). From
//! `git diff` on the saved file: the autosave keeps it close to live.

use std::{ops::Range, path::Path, process::Command};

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
}
