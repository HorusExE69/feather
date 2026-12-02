//! Searching the project's files (ctrl-shift-f): the same files as ctrl-p
//! (no hidden folders, no target/, node_modules/…), text only. Case is
//! ignored unless the query has a capital letter ("smart case", like
//! VSCode).

use std::path::{Path, PathBuf};

/// One line that matches.
#[derive(Debug, Clone, PartialEq)]
pub struct LineMatch {
    /// From 1.
    pub line: usize,
    /// The match's columns in the line, in characters, from 0.
    pub columns: std::ops::Range<usize>,
    /// The line, its leading blanks removed (for display).
    pub text: String,
    /// How many characters were removed from the start of `text`.
    pub trimmed: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileMatches {
    pub path: PathBuf,
    /// As ctrl-p shows it.
    pub relative: String,
    pub lines: Vec<LineMatch>,
}

/// Files over this size are skipped (logs, data).
const MAX_FILE: u64 = 2 * 1024 * 1024;

/// Searches `files` for `query`; at most `limit` lines in all.
pub fn search(files: &[(PathBuf, String)], query: &str, limit: usize) -> Vec<FileMatches> {
    if query.is_empty() {
        return Vec::new();
    }
    let case_sensitive = query.chars().any(char::is_uppercase);
    let needle = if case_sensitive { query.to_string() } else { query.to_lowercase() };
    let mut found = Vec::new();
    let mut count = 0;
    for (path, relative) in files {
        if count >= limit {
            break;
        }
        let Some(text) = read_text(path) else { continue };
        let mut lines = Vec::new();
        for (ix, line) in text.lines().enumerate() {
            let haystack = if case_sensitive { line.to_string() } else { line.to_lowercase() };
            let Some(byte) = haystack.find(&needle) else { continue };
            // Lowercasing can change byte lengths: count characters instead.
            let start = haystack[..byte].chars().count();
            let end = start + needle.chars().count();
            let trimmed = line.chars().take_while(|c| c.is_whitespace()).count();
            let text: String = line.chars().skip(trimmed).take(300).collect();
            lines.push(LineMatch { line: ix + 1, columns: start..end, text, trimmed });
            count += 1;
            if count >= limit {
                break;
            }
        }
        if !lines.is_empty() {
            found.push(FileMatches { path: path.clone(), relative: relative.clone(), lines });
        }
    }
    found
}

/// A file's text, or `None` for a big or binary one.
fn read_text(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > MAX_FILE {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_lines_with_smart_case_and_skips_binaries() {
        let dir = std::env::temp_dir().join(format!("feather-test-search-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.c"), "int ft_strlen(char *s);\n\tsize_t len = ft_strlen(s);\nint Main;\n").unwrap();
        std::fs::write(dir.join("b.bin"), b"ft_strlen\0\0\0").unwrap();
        let files = vec![(dir.join("a.c"), "a.c".to_string()), (dir.join("b.bin"), "b.bin".to_string())];

        let found = search(&files, "ft_strlen", 100);
        assert_eq!(found.len(), 1, "the binary is skipped");
        let lines = &found[0].lines;
        assert_eq!(lines.iter().map(|l| l.line).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(lines[1].text, "size_t len = ft_strlen(s);", "leading blanks trimmed for display");
        assert_eq!((lines[1].columns.clone(), lines[1].trimmed), (14..23, 1));

        assert_eq!(search(&files, "main", 100)[0].lines[0].line, 3, "lowercase: any case");
        assert!(search(&files, "MAIN", 100).is_empty(), "a capital: exact case");
        assert_eq!(search(&files, "ft_", 1)[0].lines.len(), 1, "the limit holds");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
