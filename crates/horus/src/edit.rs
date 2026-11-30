//! Line editing commands, VSCode style: toggle comment, move, duplicate and
//! delete lines, select a line, select the next occurrence.
//!
//! Each command is a pure function from the text and the selection to one
//! [`Edit`]: replace a byte range with new text, then select a range. That
//! keeps them testable without a window, and makes every command a single
//! undo step in the editor.

use std::ops::Range;

use gpui_kit::base::input::{Rope, RopeExt};

/// Replace `range` with `text`, then select `selection` (in the new text).
#[derive(Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

/// The whole lines a selection touches. A selection ending at the start of a
/// line does not include that line, like in VSCode.
struct Block {
    first: usize,
    last: usize,
    /// Start of the first line.
    start: usize,
    /// End of the last line, before its newline.
    end: usize,
    /// After the last line's newline (the text's end if there is none).
    end_with_newline: usize,
    /// Whether the last line ends with a newline.
    has_newline: bool,
}

fn block(text: &Rope, selection: &Range<usize>) -> Block {
    let first = text.offset_to_point(selection.start).row;
    let end_point = text.offset_to_point(selection.end);
    let mut last = end_point.row;
    if selection.end > selection.start && end_point.column == 0 && last > first {
        last -= 1;
    }
    let has_newline = last + 1 < text.lines_len();
    Block {
        first,
        last,
        start: text.line_start_offset(first),
        end: text.line_end_offset(last),
        end_with_newline: if has_newline { text.line_start_offset(last + 1) } else { text.len() },
        has_newline,
    }
}

fn slice(text: &Rope, range: Range<usize>) -> String {
    text.slice(range).to_string()
}

fn leading_whitespace(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// Comments the touched lines with `prefix` (`//`, `#`), or uncomments them
/// when every non-blank one already is. The prefix goes at the smallest
/// indentation, followed by a space; blank lines are left alone.
pub fn toggle_comment(text: &Rope, selection: Range<usize>, prefix: &str) -> Option<Edit> {
    let b = block(text, &selection);
    let original = slice(text, b.start..b.end);
    let lines: Vec<&str> = original.split('\n').collect();
    let non_blank = || lines.iter().filter(|l| !l.trim().is_empty());
    if non_blank().count() == 0 {
        return None;
    }

    // (offset in the block where text is inserted or removed, bytes removed, text inserted)
    let mut changes: Vec<(usize, usize, String)> = Vec::new();
    let mut new_lines = Vec::with_capacity(lines.len());
    let uncomment = non_blank().all(|l| l.trim_start().starts_with(prefix));
    let indent = non_blank().map(|l| leading_whitespace(l)).min().unwrap_or(0);
    let mut line_offset = 0;
    for line in &lines {
        if line.trim().is_empty() {
            new_lines.push(line.to_string());
        } else if uncomment {
            let at = leading_whitespace(line);
            let mut removed = prefix.len();
            if line[at + removed..].starts_with(' ') {
                removed += 1;
            }
            new_lines.push(format!("{}{}", &line[..at], &line[at + removed..]));
            changes.push((line_offset + at, removed, String::new()));
        } else {
            let inserted = format!("{prefix} ");
            new_lines.push(format!("{}{}{}", &line[..indent], inserted, &line[indent..]));
            changes.push((line_offset + indent, 0, inserted));
        }
        line_offset += line.len() + 1;
    }

    // Keep the selection on the same text.
    let map = |offset: usize, after_insertions: bool| -> usize {
        let local = offset.saturating_sub(b.start);
        let mut shift: isize = 0;
        for (at, removed, inserted) in &changes {
            if *removed > 0 {
                if local >= at + removed {
                    shift -= *removed as isize;
                } else if local > *at {
                    shift -= (local - at) as isize;
                }
            } else if local > *at || (after_insertions && local == *at) {
                shift += inserted.len() as isize;
            }
        }
        (offset as isize + shift) as usize
    };
    let new_selection = if selection.is_empty() {
        let cursor = map(selection.start, true);
        cursor..cursor
    } else {
        map(selection.start, false)..map(selection.end, true)
    };
    Some(Edit { range: b.start..b.end, text: new_lines.join("\n"), selection: new_selection })
}

/// Swaps the touched lines with the line above (`up`) or below.
pub fn move_lines(text: &Rope, selection: Range<usize>, up: bool) -> Option<Edit> {
    let b = block(text, &selection);
    let (region, moved_start) = if up {
        if b.first == 0 {
            return None;
        }
        let other = text.line_start_offset(b.first - 1)..b.start;
        let region = other.start..b.end_with_newline;
        (region, other.start)
    } else {
        if !b.has_newline {
            return None;
        }
        let next = b.last + 1;
        let next_end = if next + 1 < text.lines_len() { text.line_start_offset(next + 1) } else { text.len() };
        let next_len = text.line_end_offset(next) - b.end_with_newline;
        (b.start..next_end, b.start + next_len + 1)
    };

    // Work on whole lines that all end with a newline, then restore the
    // missing one at the end of the text if needed.
    let mut chunk = slice(text, region.clone());
    let added_newline = !chunk.ends_with('\n');
    if added_newline {
        chunk.push('\n');
    }
    let block_len = b.end_with_newline - b.start + usize::from(!b.has_newline);
    let (first, second) = if up {
        let other_len = chunk.len() - block_len;
        (&chunk[other_len..], &chunk[..other_len])
    } else {
        (&chunk[block_len..], &chunk[..block_len])
    };
    let mut new_text = format!("{first}{second}");
    if added_newline {
        new_text.pop();
    }
    let shift = |offset: usize| moved_start + (offset - b.start);
    Some(Edit { range: region, text: new_text, selection: shift(selection.start)..shift(selection.end) })
}

/// Duplicates the touched lines below them; the selection moves to the copy.
pub fn duplicate_lines(text: &Rope, selection: Range<usize>) -> Edit {
    let b = block(text, &selection);
    let lines = slice(text, b.start..b.end);
    let (at, inserted) = if b.has_newline {
        (b.end_with_newline, format!("{lines}\n"))
    } else {
        (b.end, format!("\n{lines}"))
    };
    let shift = lines.len() + 1;
    Edit {
        range: at..at,
        text: inserted,
        selection: selection.start + shift..selection.end + shift,
    }
}

/// Deletes the touched lines; the cursor goes to the start of the line that
/// takes their place.
pub fn delete_lines(text: &Rope, selection: Range<usize>) -> Edit {
    let b = block(text, &selection);
    if b.has_newline || b.first == 0 {
        Edit { range: b.start..b.end_with_newline, text: String::new(), selection: b.start..b.start }
    } else {
        // The last line: also remove the newline before it.
        let previous = text.line_start_offset(b.first - 1);
        Edit { range: b.start - 1..b.end, text: String::new(), selection: previous..previous }
    }
}

/// Selects the touched lines with their newline; again extends one line down.
pub fn select_line(text: &Rope, selection: Range<usize>) -> Range<usize> {
    let b = block(text, &selection);
    let whole = b.start..b.end_with_newline;
    if selection == whole && b.has_newline {
        let next = b.last + 1;
        let end = if next + 1 < text.lines_len() { text.line_start_offset(next + 1) } else { text.len() };
        b.start..end
    } else {
        whole
    }
}

/// ctrl-d: with nothing selected, the word under the cursor; otherwise the
/// next occurrence of the selected text after it, wrapping around. `None`
/// when there is nothing (else) to select.
pub fn next_occurrence(text: &Rope, selection: Range<usize>) -> Option<Range<usize>> {
    if selection.is_empty() {
        return text.word_range(selection.start).filter(|r| !r.is_empty());
    }
    let needle = slice(text, selection.clone());
    let haystack = text.to_string();
    let found = haystack[selection.end..]
        .find(&needle)
        .map(|i| selection.end + i)
        .or_else(|| haystack[..selection.start].find(&needle))?;
    Some(found..found + needle.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, edit: &Edit) -> String {
        let mut s = text.to_string();
        s.replace_range(edit.range.clone(), &edit.text);
        s
    }

    fn rope(s: &str) -> Rope {
        Rope::from(s)
    }

    #[test]
    fn comment_and_uncomment_c() {
        let src = "int f(void)\n{\n\treturn (0);\n}\n";
        // Cursor on "return": comment that line, cursor follows the text.
        let cursor = src.find("return").unwrap();
        let e = toggle_comment(&rope(src), cursor..cursor, "//").unwrap();
        let out = apply(src, &e);
        assert_eq!(out, "int f(void)\n{\n\t// return (0);\n}\n");
        assert_eq!(&out[e.selection.start..e.selection.start + 6], "return");
        // Again: uncomment.
        let e2 = toggle_comment(&rope(&out), e.selection.clone(), "//").unwrap();
        assert_eq!(apply(&out, &e2), src);
    }

    #[test]
    fn comment_a_block_at_its_smallest_indent_skipping_blank_lines() {
        let src = "a\n\n\tb\n";
        let e = toggle_comment(&rope(src), 0..src.len() - 1, "#").unwrap();
        assert_eq!(apply(src, &e), "# a\n\n# \tb\n");
        // A selection ending at the start of a line leaves that line alone.
        let e = toggle_comment(&rope("x\ny\n"), 0..2, "//").unwrap();
        assert_eq!(apply("x\ny\n", &e), "// x\ny\n");
    }

    #[test]
    fn move_lines_up_and_down() {
        let src = "one\ntwo\nthree";
        let at = src.find("two").unwrap();
        let up = move_lines(&rope(src), at..at, true).unwrap();
        let out = apply(src, &up);
        assert_eq!(out, "two\none\nthree");
        assert_eq!(up.selection, 0..0);
        let down = move_lines(&rope(src), at..at, false).unwrap();
        let out = apply(src, &down);
        assert_eq!(out, "one\nthree\ntwo", "the last line keeps having no newline");
        assert_eq!(&out[down.selection.start..down.selection.start + 3], "two");
        assert!(move_lines(&rope(src), 0..0, true).is_none());
        assert!(move_lines(&rope(src), src.len()..src.len(), false).is_none());
    }

    #[test]
    fn duplicate_and_delete_lines() {
        let src = "a\nb\n";
        let d = duplicate_lines(&rope(src), 0..0);
        assert_eq!(apply(src, &d), "a\na\nb\n");
        assert_eq!(d.selection, 2..2, "the cursor moves to the copy");
        let last = duplicate_lines(&rope("a\nb"), 2..2);
        assert_eq!(apply("a\nb", &last), "a\nb\nb");

        let del = delete_lines(&rope(src), 2..2);
        assert_eq!(apply(src, &del), "a\n");
        let del_last = delete_lines(&rope("a\nb"), 2..2);
        assert_eq!(apply("a\nb", &del_last), "a");
        assert_eq!(del_last.selection, 0..0);
    }

    #[test]
    fn select_line_then_extend_and_next_occurrence() {
        let text = rope("ab\ncd\nef\n");
        assert_eq!(select_line(&text, 1..1), 0..3);
        assert_eq!(select_line(&text, 0..3), 0..6);

        let src = rope("foo bar foo");
        assert_eq!(next_occurrence(&src, 1..1), Some(0..3), "the word under the cursor");
        assert_eq!(next_occurrence(&src, 0..3), Some(8..11));
        assert_eq!(next_occurrence(&src, 8..11), Some(0..3), "wraps around");
    }
}
