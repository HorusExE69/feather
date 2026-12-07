//! The code editor panel: one file in a gpui-kit editor.
//!
//! ctrl-s saves. A change marks the tab with a dot and saves on its own one
//! second after the last keystroke (like VSCode's `files.autoSave:
//! afterDelay`); settings.toml will make that configurable.

use crate::i18n::{t, tf};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    component::{
        ActiveTheme as _, ElementExt as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelEvent},
        input::{Editor, EditorState, GoToDefinition, GutterStyle, InputEvent, RopeExt as _, ShowCompletions},
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{config::Settings, edit, perf, problems};

actions!(
    editor,
    [
        Save,
        ToggleComment,
        MoveLineUp,
        MoveLineDown,
        DuplicateLine,
        DeleteLine,
        SelectLine,
        SelectNextOccurrence,
        NextProblem,
        PreviousProblem,
        AcceptCompletion,
        EnterKey,
    ]
);

/// Python names by their role, before the query's own rules (see
/// [`python_word_operators_as_keywords`]).
const PYTHON_FIRST: &str = r#"
; A type written as a string ("Maze" in an annotation): a type.
(type (string) @type)
; Inherited classes, and the class's own name.
(class_definition superclasses: (argument_list (identifier) @type))
(class_definition superclasses: (argument_list (attribute attribute: (identifier) @type)))
(class_definition name: (identifier) @type)
((identifier) @variable.special (#match? @variable.special "^(self|cls)$"))
(call function: (attribute attribute: (identifier) @function.method))
((call function: (identifier) @function.builtin)
 (#match? @function.builtin "^(abs|all|any|ascii|bin|bool|breakpoint|bytearray|bytes|callable|chr|classmethod|compile|complex|delattr|dict|dir|divmod|enumerate|eval|exec|filter|float|format|frozenset|getattr|globals|hasattr|hash|help|hex|id|input|int|isinstance|issubclass|iter|len|list|locals|map|max|memoryview|min|next|object|oct|open|ord|pow|print|property|range|repr|reversed|round|set|setattr|slice|sorted|staticmethod|str|sum|super|tuple|type|vars|zip|__import__)$"))
(call function: (identifier) @function)
(function_definition name: (identifier) @function)
(decorator (identifier) @function)
((identifier) @constant (#match? @constant "^[A-Z][A-Z_0-9]*$"))
((identifier) @constructor (#match? @constructor "^[A-Z]"))
; What follows a dot: an attribute, everywhere.
(attribute attribute: (identifier) @property)
"#;

/// Python's `and`, `or`, `not`, `in`, `is` are operators for tree-sitter,
/// like `+`, and no theme colors operators: they stayed plain. As keywords
/// (VSCode colors them so), they take the keywords' color in every theme.
fn python_word_operators_as_keywords() {
    use gpui_kit::component::highlighter::LanguageRegistry;
    let registry = LanguageRegistry::singleton();
    let Some(mut config) = registry.language("python") else { return };
    let words = ["\"and\"", "\"in\"", "\"is\"", "\"not\"", "\"or\"", "\"is not\"", "\"not in\""];
    let mut query = config.highlights.to_string();
    for word in words {
        // Out of the operators' list...
        query = query.replace(&format!("  {word}\n"), "");
    }
    // ...and in a list of their own.
    query.push_str(&format!("\n[\n  {}\n] @keyword\n", words.join("\n  ")));
    // The highlighter keeps the first capture of a node: the query's
    // `(identifier) @variable` took every name, so attributes, calls, bases
    // and self lost their colors depending on where they were. Feather's
    // rules come first.
    config.highlights = format!("{PYTHON_FIRST}\n{query}").into();
    registry.register("python", &config);
}

pub fn init(cx: &mut App) {
    python_word_operators_as_keywords();
    let editor = Some("EditorPanel");
    cx.bind_keys([
        KeyBinding::new("ctrl-s", Save, None),
        // VSCode's editing shortcuts. shift-alt-up/down (add a cursor) come
        // with gpui-kit's editor. Duplicating is ctrl-shift-d: VSCode Linux's
        // ctrl-shift-alt-up/down moves windows between GNOME workspaces.
        KeyBinding::new("ctrl-/", ToggleComment, editor),
        KeyBinding::new("alt-up", MoveLineUp, editor),
        KeyBinding::new("alt-down", MoveLineDown, editor),
        KeyBinding::new("ctrl-shift-d", DuplicateLine, editor),
        KeyBinding::new("ctrl-shift-k", DeleteLine, editor),
        KeyBinding::new("ctrl-l", SelectLine, editor),
        KeyBinding::new("ctrl-d", SelectNextOccurrence, editor),
        // Language server, like VSCode (gpui-kit binds neither; ctrl-click
        // on a name also goes to its definition).
        KeyBinding::new("ctrl-space", ShowCompletions, editor),
        KeyBinding::new("f12", GoToDefinition, editor),
        // Completion: Tab takes the proposal ([editor] accept_completion).
        // At the input's own depth, so as to come before its Tab (indent)
        // and Enter, which they fall back to.
        KeyBinding::new("tab", AcceptCompletion, Some("EditorPanel > Input")),
        KeyBinding::new("enter", EnterKey, Some("EditorPanel > Input")),
        KeyBinding::new("f8", NextProblem, editor),
        KeyBinding::new("shift-f8", PreviousProblem, editor),
    ]);
}

/// Space between the fold arrows and the code. No line between the gutter and the code, like VSCode and Zed: a line a
/// few pixels before the text hid where the line really starts.
const GUTTER_GAP: Pixels = px(6.);

pub struct EditorPanel {
    pub state: Entity<EditorState>,
    path: Option<PathBuf>,
    name: SharedString,
    language: &'static str,
    /// An italic preview tab, replaced by the next preview (preview mode).
    preview: bool,
    dirty: bool,
    autosave: Option<Task<()>>,
    /// Left edge of this panel on screen, from the last frame: the editor's
    /// text area is placed relative to it (see the separator in render).
    left_edge: Rc<Cell<Option<Pixels>>>,
    _changes: Subscription,
    _redraw: Subscription,
    /// The gutter's marks of what changed since the last commit.
    git_marks: Option<gpui_kit::component::input::GutterDecorationCollection>,
    /// The breadcrumb bar's scopes, for (cursor line, text length).
    scopes_for: ((usize, usize), Vec<(usize, String, ScopeKind)>),
    /// The other places of the selected name, lightly highlighted.
    occurrences: Option<gpui_kit::component::input::RangeDecorationCollection>,
    /// The selection and text length they were found for.
    occurrences_for: (std::ops::Range<usize>, usize),
    _selection: Subscription,
    /// The last changes shown, to redraw them only when they change.
    git_changes: Vec<crate::git_marks::Change>,
    /// The untitled editor shown when nothing is open: the welcome screen
    /// over it while it stays empty (`project`: ctrl-p has a folder to
    /// search; the recent projects).
    welcome: Option<(bool, Vec<PathBuf>)>,
    /// A snippet being filled: Tab goes to its next field.
    snippet: Option<crate::snippets::Session>,
    /// Small texts rising above the cursor (an extension's ctx:float).
    floaters: Vec<Floater>,
    /// Counts the floaters, for their small sideways drift.
    floated: u32,
}

/// A text rising from where the cursor was, fading as it goes.
struct Floater {
    text: SharedString,
    /// The cursor's top left in the window when it started.
    origin: Point<Pixels>,
    born: Instant,
    life: Duration,
    size: f32,
    color: Hsla,
    rise: f32,
    /// Sideways, in pixels, by the time it is gone.
    drift: f32,
}

/// The text typed by a key press: a printable character without ctrl, alt
/// or the platform key.
fn typed_text(event: &KeyDownEvent) -> Option<String> {
    let m = &event.keystroke.modifiers;
    if m.control || m.alt || m.platform || m.function {
        return None;
    }
    let typed = event.keystroke.key_char.as_deref()?;
    (!typed.is_empty() && !typed.chars().any(char::is_control)).then(|| typed.to_string())
}

/// Where a floater is at `t` (0 when it starts, 1 when it is gone): risen
/// fast then slowing, drifting a little sideways; its opacity.
fn floater_place(t: f32, rise: f32, drift: f32) -> (f32, f32, f32) {
    let t = t.clamp(0., 1.);
    let eased = 1. - (1. - t) * (1. - t);
    (drift * eased, -rise * eased, 1. - t * t)
}

/// Python's string prefixes (`f` of f"…", `r`, `b`, `rb`…): tree-sitter
/// reads `f"` as one token, colored as the string. The letters take the
/// keywords' color, like VSCode's storage type; the quote stays a string.
fn python_string_prefixes(
    text: &gpui_kit::component::input::Rope,
    runs: Vec<(std::ops::Range<usize>, HighlightStyle)>,
    styles: &dyn gpui_kit::component::input::HighlightStyleResolver,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let (Some(string), Some(keyword)) = (styles.style("string"), styles.style("keyword")) else { return runs };
    let mut out = Vec::with_capacity(runs.len());
    for (range, style) in runs {
        let head = if style.color.is_some() && style.color == string.color { string_prefix_len(text, &range) } else { 0 };
        if head == 0 {
            out.push((range, style));
            continue;
        }
        out.push((range.start..range.start + head, HighlightStyle { color: keyword.color, ..style }));
        out.push((range.start + head..range.end, style));
    }
    out
}

/// How many prefix letters start this string run (0 when none).
fn string_prefix_len(text: &gpui_kit::component::input::Rope, range: &std::ops::Range<usize>) -> usize {
    // Three bytes at most, cut at a character's start (an emoji is four).
    let end = (range.start + 3).min(range.end).min(text.len());
    let end = text.floor_char_boundary(end).max(range.start);
    if !text.is_char_boundary(range.start) {
        return 0;
    }
    let head = text.slice(range.start..end).to_string();
    let letters = head.chars().take_while(|c| matches!(c, 'f' | 'F' | 'r' | 'R' | 'b' | 'B' | 'u' | 'U' | 't' | 'T')).count();
    let quote = head[letters..].starts_with('"') || head[letters..].starts_with('\'');
    if (1..=2).contains(&letters) && quote { letters } else { 0 }
}

/// C's printf placeholders (`%d`, `%-5s`, `%lu`, `%%`…) and escapes (`\n`)
/// inside strings: tree-sitter leaves them in the string's color. They take
/// the color of escapes (or of constants, keywords, numbers: the first one
/// the theme sets clearly apart from strings), like VSCode.
fn c_string_placeholders(
    text: &gpui_kit::component::input::Rope,
    runs: Vec<(std::ops::Range<usize>, HighlightStyle)>,
    styles: &dyn gpui_kit::component::input::HighlightStyleResolver,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let Some(string) = styles.style("string") else { return runs };
    let Some(mark) = ["string.escape", "constant", "keyword", "number"]
        .iter()
        .filter_map(|name| styles.style(name))
        .find(|s| s.color.zip(string.color).is_some_and(|(c, s)| clearly_different(c, s)))
    else {
        return runs;
    };
    let mut out = Vec::with_capacity(runs.len());
    for (range, style) in runs {
        let cut = range.end > text.len() || !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end);
        if style.color.is_none() || style.color != string.color || cut {
            out.push((range, style));
            continue;
        }
        let piece = text.slice(range.clone()).to_string();
        let mut at = range.start;
        for found in placeholders(&piece) {
            let found = range.start + found.start..range.start + found.end;
            if found.start > at {
                out.push((at..found.start, style));
            }
            out.push((found.clone(), HighlightStyle { color: mark.color, ..style }));
            at = found.end;
        }
        if at < range.end {
            out.push((at..range.end, style));
        }
    }
    out
}

/// Two colors told apart at a glance: another hue, or much lighter or
/// darker (a theme's escapes can be its strings' color, barely shifted).
fn clearly_different(a: Hsla, b: Hsla) -> bool {
    let hue = (a.h - b.h).abs();
    let hue = hue.min(1. - hue);
    (hue > 0.08 && a.s.min(b.s) > 0.15) || (a.l - b.l).abs() > 0.2
}

/// The byte ranges of printf placeholders and backslash escapes in `text`.
fn placeholders(text: &str) -> Vec<std::ops::Range<usize>> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => {
                // \n, \t, \\, \", \0, \x41, \033…
                let mut end = i + 2;
                match bytes[i + 1] {
                    b'x' => end += bytes[end..].iter().take_while(|b| b.is_ascii_hexdigit()).count(),
                    b'0'..=b'7' => end += bytes[end..].iter().take(2).take_while(|b| (b'0'..=b'7').contains(b)).count(),
                    _ => {}
                }
                let end = end.min(bytes.len());
                if text.is_char_boundary(end) {
                    found.push(start..end);
                    i = end;
                    continue;
                }
            }
            b'%' => {
                let mut j = i + 1;
                let skip = |j: &mut usize, ok: &dyn Fn(u8) -> bool| {
                    while *j < bytes.len() && ok(bytes[*j]) {
                        *j += 1;
                    }
                };
                skip(&mut j, &|b| matches!(b, b'-' | b'+' | b' ' | b'#' | b'0'));
                skip(&mut j, &|b| b.is_ascii_digit() || b == b'*');
                if j < bytes.len() && bytes[j] == b'.' {
                    j += 1;
                    skip(&mut j, &|b| b.is_ascii_digit() || b == b'*');
                }
                skip(&mut j, &|b| matches!(b, b'h' | b'l' | b'L' | b'j' | b'z' | b't' | b'q'));
                if j < bytes.len() && b"diouxXeEfFgGaAcspn%".contains(&bytes[j]) {
                    found.push(start..j + 1);
                    i = j + 1;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// What turns `old` into `new`: the byte range of `old` to replace and its
/// replacement (between the common start and the common end, cut at
/// characters). `None` when they are the same.
fn changed_part<'a>(old: &str, new: &'a str) -> Option<(std::ops::Range<usize>, &'a str)> {
    if old == new {
        return None;
    }
    let mut start = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let room = old.len().min(new.len()) - start;
    let mut end = old.bytes().rev().zip(new.bytes().rev()).take(room).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
        end -= 1;
    }
    Some((start..old.len() - end, &new[start..new.len() - end]))
}

/// settings.toml's editor.rounded_selection: the corners' radius.
fn selection_rounding(cx: &App) -> Pixels {
    if cx.global::<Settings>().editor.rounded_selection { px(4.) } else { px(0.) }
}

/// settings.toml's editor.whitespace: (marks shown, only in the selection).
fn whitespace_marks(cx: &App) -> (bool, bool) {
    match cx.global::<Settings>().editor.whitespace {
        crate::config::Whitespace::Selection => (true, true),
        crate::config::Whitespace::Always => (true, false),
        crate::config::Whitespace::Never => (false, false),
    }
}

/// The other whole-word places of the name `selected` covers in `text`
/// (nothing when the selection is not exactly a name); 1000 at most.
fn other_places(text: &str, selected: std::ops::Range<usize>) -> Vec<std::ops::Range<usize>> {
    let is_name = |c: char| c.is_alphanumeric() || c == '_';
    let Some(word) = text.get(selected.clone()) else { return Vec::new() };
    let whole = !word.is_empty()
        && word.chars().count() <= 64
        && word.chars().all(is_name)
        && !text[..selected.start].chars().next_back().is_some_and(is_name)
        && !text[selected.end..].chars().next().is_some_and(is_name);
    if !whole {
        return Vec::new();
    }
    text.match_indices(word)
        .filter(|(at, _)| *at != selected.start)
        .filter(|(at, _)| {
            !text[..*at].chars().next_back().is_some_and(is_name) && !text[at + word.len()..].chars().next().is_some_and(is_name)
        })
        .map(|(at, _)| at..at + word.len())
        .take(1000)
        .collect()
}

/// What a scope of the breadcrumb bar is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    Class,
    Function,
}

/// The classes and functions around `line` (from 0), outermost first:
/// (their line, name, kind). Python by indentation; C in the 42 style (the
/// body's `{` at the start of a line, after its signature) or with the `{`
/// ending a signature at the start of a line.
fn scopes(lines: &[&str], line: usize, language: &str) -> Vec<(usize, String, ScopeKind)> {
    let indent = |l: &str| l.len() - l.trim_start().len();
    let name_before_paren = |l: &str| {
        let head = l.split('(').next().unwrap_or("");
        head.trim_end().rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("").to_string()
    };
    let line = line.min(lines.len().saturating_sub(1));
    let mut found = Vec::new();
    match language {
        "python" => {
            let mut limit = usize::MAX;
            for at in (0..=line).rev() {
                let text = lines[at];
                let code = text.trim_start();
                if code.is_empty() || code.starts_with('#') {
                    continue;
                }
                let depth = indent(text);
                // The line itself counts when it opens a scope; above, only
                // what encloses it (less indented).
                if at != line && depth >= limit {
                    continue;
                }
                let header = code.strip_prefix("async ").unwrap_or(code);
                if let Some(rest) = header.strip_prefix("class ") {
                    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    found.push((at, name, ScopeKind::Class));
                } else if let Some(rest) = header.strip_prefix("def ") {
                    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    found.push((at, name, ScopeKind::Function));
                }
                if at != line || header.starts_with("class ") || header.starts_with("def ") {
                    limit = limit.min(depth);
                } else {
                    limit = depth;
                }
                if limit == 0 {
                    break;
                }
            }
        }
        "c" | "cpp" => {
            for at in (0..=line).rev() {
                let text = lines[at];
                if text.starts_with('}') && at != line {
                    break;
                }
                let opens_alone = text.trim_end() == "{";
                let opens_after = !text.starts_with(char::is_whitespace) && text.trim_end().ends_with('{') && text.contains('(');
                if opens_alone || opens_after {
                    let signature = if opens_alone { (0..at).rev().map(|i| lines[i]).find(|l| !l.trim().is_empty()) } else { Some(text) };
                    if let Some(signature) = signature.filter(|s| s.contains('(')) {
                        let name = name_before_paren(signature);
                        if !name.is_empty() {
                            found.push((at, name, ScopeKind::Function));
                        }
                    }
                    break;
                }
            }
        }
        _ => {}
    }
    found.reverse();
    found
}

/// How many spaces Backspace takes after `before` (the line up to the
/// cursor): back to the previous multiple of `step`, when it is all spaces.
fn indent_backspace(before: &str, step: usize) -> Option<usize> {
    if before.is_empty() || !before.bytes().all(|b| b == b' ') {
        return None;
    }
    Some(match before.len() % step {
        0 => step,
        rest => rest,
    })
}

/// Tree-sitter language for a file.
fn language_for(path: &Path) -> &'static str {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name == "Makefile" || name == "makefile" || name.ends_with(".mk") {
        return "make";
    }
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => "cpp",
        "py" => "python",
        "rs" => "rust",
        "sh" | "bash" | "zsh" => "bash",
        "toml" => "toml",
        "md" => "markdown",
        _ => "text",
    }
}

impl EditorPanel {
    pub fn new(path: Option<PathBuf>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let started = Instant::now();
            let text = path
                .as_ref()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .unwrap_or_default();
            let lines = text.lines().count();
            let language = path.as_deref().map(language_for).unwrap_or("text");
            // settings.toml's [indent]: 4 spaces in Python, a tab elsewhere by default.
            let indent = cx.global::<Settings>().indent(language);
            let state = cx.new(|cx| {
                EditorState::new(window, cx)
                    .language(language)
                    .tab_size(indent)
                    // Like VSCode: no soft wrap by default. Wrapping measures
                    // every line, which costs seconds on very large files.
                    .soft_wrap(false)
                    .default_value(text)
            });
            let (show, in_selection) = whitespace_marks(cx);
            let rounding = selection_rounding(cx);
            state.update(cx, |s, cx| {
                s.set_whitespace_marks(show, in_selection, cx);
                s.set_selection_rounding(rounding, cx);
            });
            // Snippets in the completion menu (a language server joins them
            // later); taking one unfolds it here.
            let this: WeakEntity<Self> = cx.weak_entity();
            state.update(cx, |s, _| {
                s.lsp_mut().completion_provider =
                    Some(Rc::new(crate::snippets::SnippetProvider { inner: None, language: language.to_string() }));
                s.on_completion_inserted(move |item, range, window, cx| {
                    let Some(prefix) = crate::snippets::snippet_of_item(item) else { return };
                    let this = this.clone();
                    window.defer(cx, move |window, cx| {
                        this.update(cx, |e, cx| e.unfold_snippet(&prefix, range, window, cx)).ok();
                    });
                });
            });
            if language == "python" {
                state.update(cx, |s, cx| s.set_style_filter(Some(Rc::new(python_string_prefixes)), cx));
            } else if matches!(language, "c" | "cpp") {
                state.update(cx, |s, cx| s.set_style_filter(Some(Rc::new(c_string_placeholders)), cx));
            }
            if path.is_some() {
                perf::file_opened(started.elapsed(), lines);
            }
            let name = path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| t("sans titre").into());
            // Any change of the editor (a selection among them): the
            // selected name's other places.
            let selection = cx.observe(&state, |this: &mut Self, _, cx| this.update_occurrences(cx));
            let changes = cx.subscribe(&state, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.changed(cx);
                }
            });
            // Scrolling and new errors move the arrows of errors out of sight.
            let redraw = cx.observe(&state, |_, _, cx| cx.notify());
            Self {
                state,
                path,
                name: name.into(),
                language,
                preview: false,
                dirty: false,
                autosave: None,
                left_edge: Rc::default(),
                _changes: changes,
                _redraw: redraw,
                git_marks: None,
                occurrences: None,
                scopes_for: ((usize::MAX, 0), Vec::new()),
                occurrences_for: (0..0, 0),
                _selection: selection,
                git_changes: Vec::new(),
                welcome: None,
                snippet: None,
                floaters: Vec::new(),
                floated: 0,
            }
        })
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Feather's name for the file's language ("c", "python"...).
    pub fn language(&self) -> &'static str {
        self.language
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn is_preview(&self) -> bool {
        self.preview
    }

    /// Preview or for good; editing a preview makes it permanent.
    pub fn set_preview(&mut self, preview: bool, cx: &mut Context<Self>) {
        if self.preview != preview {
            self.preview = preview;
            cx.notify();
        }
    }

    /// Tab: the next field of the snippet being filled, or the snippet whose
    /// prefix is the word before the cursor. False: Tab does what it does.
    fn tab_snippet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let state = self.state.read(cx);
        let range = state.selected_range();
        let text = state.value().to_string();
        if let Some(session) = &mut self.snippet {
            match session.next(text.len(), range.end) {
                Some(stop) => {
                    if session.is_last() {
                        self.snippet = None;
                    }
                    self.state.update(cx, |s, cx| s.set_selected_range(stop, cx));
                    return true;
                }
                None => self.snippet = None,
            }
        }
        if !range.is_empty() {
            return false;
        }
        let word = crate::snippets::word_before(&text, range.end);
        if word.is_empty() {
            return false;
        }
        let dir = crate::config::loaded_dir(cx);
        let (snippets, _) = crate::snippets::for_language(dir.as_deref(), self.language);
        let Some(snippet) = snippets.into_iter().find(|s| s.prefix == text[word.clone()]) else { return false };
        self.insert_snippet(word, &snippet.body, window, cx);
        true
    }

    /// Puts a snippet in place of `replace` (a prefix, or the cursor) and
    /// selects its first field.
    pub fn insert_snippet(&mut self, replace: std::ops::Range<usize>, body: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.state.read(cx).value().to_string();
        let line_start = text[..replace.start].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = text[line_start..replace.start].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let step = cx.global::<Settings>().indent(self.language);
        let unit = if step.hard_tabs { "\t".to_string() } else { " ".repeat(step.tab_size) };
        let expanded = crate::snippets::expand(
            body,
            &crate::snippets::Context { indent: &indent, unit: &unit, file: self.path.as_deref() },
        );
        let length = text.len() - replace.len() + expanded.text.len();
        let stops: Vec<_> = expanded.stops.iter().map(|r| r.start + replace.start..r.end + replace.start).collect();
        self.state.update(cx, |s, cx| {
            s.set_selected_range(replace.clone(), cx);
            s.replace(expanded.text.clone(), window, cx);
            s.dismiss_completion_overlay(cx);
            s.set_selected_range(stops[0].clone(), cx);
        });
        self.snippet = (stops.len() > 1).then(|| crate::snippets::Session { stops, current: 0, length });
    }

    /// The snippet `prefix`, unfolded over `range` (its prefix, just taken
    /// from the completion menu).
    fn unfold_snippet(&mut self, prefix: &str, range: std::ops::Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let (snippets, _) = crate::snippets::for_language(crate::config::loaded_dir(cx).as_deref(), self.language);
        let Some(snippet) = snippets.into_iter().find(|s| s.prefix == prefix) else { return };
        let text = self.state.read(cx).value();
        if text.get(range.clone()) != Some(prefix) {
            return;
        }
        self.insert_snippet(range, &snippet.body, window, cx);
    }

    /// Edits from a language server (a rename, a formatting): byte ranges of
    /// the current text, applied as one change (one undo).
    pub fn apply_edits(&mut self, edits: Vec<(std::ops::Range<usize>, String)>, window: &mut Window, cx: &mut Context<Self>) {
        if edits.is_empty() {
            return;
        }
        self.state.update(cx, |s, cx| s.replace_text_in_ranges(&edits, window, cx));
    }

    /// Backspace with only spaces before the cursor on its line, in a file
    /// that indents with spaces: back to the previous indentation step (4
    /// spaces at once in Python), like a tab. True when it did.
    fn backspace_indent(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let step = cx.global::<Settings>().indent(self.language);
        if step.hard_tabs || step.tab_size < 2 {
            return false;
        }
        let state = self.state.read(cx);
        let range = state.selected_range();
        if !range.is_empty() {
            return false;
        }
        let text = state.value();
        let at = range.start.min(text.len());
        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let before = &text[line_start..at];
        let Some(remove) = indent_backspace(before, step.tab_size) else { return false };
        self.state.update(cx, |s, cx| {
            s.set_selected_range(at - remove..at, cx);
            s.replace(String::new(), window, cx);
        });
        true
    }

    /// The bar above the code: the file, then the classes and functions
    /// around the cursor; a click on one goes to it.
    fn render_breadcrumbs(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !cx.global::<Settings>().editor.breadcrumbs {
            return None;
        }
        let name = self.path.as_ref()?.file_name()?.to_string_lossy().into_owned();
        let state = self.state.read(cx);
        let line = state.cursor_position().line as usize;
        let key = (line, state.text().len());
        if self.scopes_for.0 != key {
            let found = if state.text().len() <= 2_000_000 {
                let upto = state.text().line_end_offset(line.min(state.text().lines_len().saturating_sub(1)));
                let head = state.text().slice(0..upto).to_string();
                let lines: Vec<&str> = head.split('\n').collect();
                scopes(&lines, line, self.language)
            } else {
                Vec::new()
            };
            self.scopes_for = (key, found);
        }
        let theme = cx.theme();
        let syntax = &theme.highlight_theme.style.syntax;
        let (muted, border, fg) = (theme.muted_foreground, theme.border, theme.foreground);
        let class_color = syntax.style("type").and_then(|s| s.color).unwrap_or(fg);
        let function_color = syntax.style("function").and_then(|s| s.color).unwrap_or(fg);
        let mut bar = div()
            .flex_none()
            .h(px(22.))
            .px_3()
            .flex()
            .items_center()
            .gap_1()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_xs()
            .text_color(muted)
            .border_b_1()
            .border_color(border.opacity(0.5))
            .child(name);
        for (ix, (at, scope, kind)) in self.scopes_for.1.clone().into_iter().enumerate() {
            let (color, label) = match kind {
                ScopeKind::Class => (class_color, scope),
                ScopeKind::Function => (function_color, format!("{scope}()")),
            };
            bar = bar.child("›").child(
                div()
                    .id(("scope", ix))
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_color(color)
                    .hover(|s| s.bg(theme.list_hover))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.select_at(at + 1, 0..0, window, cx);
                        this.state.read(cx).focus_handle(cx).focus(window, cx);
                    })),
            );
        }
        Some(bar.into_any_element())
    }

    /// A whole name selected: its other places in the file get a light
    /// version of the selection's color (like VSCode).
    fn update_occurrences(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let (selected, length) = (state.selected_range(), state.text().len());
        if (selected.clone(), length) == self.occurrences_for {
            return;
        }
        self.occurrences_for = (selected.clone(), length);
        let text = state.value();
        let places = if length <= 2_000_000 { other_places(&text, selected) } else { Vec::new() };
        let color = cx.theme().selection;
        let color = Hsla { a: color.a * 0.45, ..color };
        let marks: Vec<_> = places
            .into_iter()
            .map(|range| {
                gpui_kit::component::input::RangeDecoration::new(range)
                    .with_style(gpui_kit::component::input::RangeDecorationStyle::Fill)
                    .with_color(color)
            })
            .collect();
        match &self.occurrences {
            Some(collection) => collection.set(marks, cx),
            None if !marks.is_empty() => {
                let collection = self.state.update(cx, |s, cx| s.create_range_decorations_collection(marks, cx));
                self.occurrences = Some(collection);
            }
            None => {}
        }
    }

    /// The name under the cursor (letters, digits, `_`) and where it starts.
    pub fn name_at_cursor(&self, cx: &App) -> (String, usize) {
        let state = self.state.read(cx);
        let text = state.value().to_string();
        let at = state.selected_range().start.min(text.len());
        let is_name = |c: char| c.is_alphanumeric() || c == '_';
        let start = text[..at].char_indices().rev().take_while(|(_, c)| is_name(*c)).last().map_or(at, |(i, _)| i);
        let end = text[at..].char_indices().find(|(_, c)| !is_name(*c)).map_or(text.len(), |(i, _)| at + i);
        (text[start..end].to_string(), start)
    }

    /// The selected text (a snippet to create from it).
    pub fn selected_text(&self, cx: &App) -> String {
        let state = self.state.read(cx);
        state.value().get(state.selected_range()).unwrap_or_default().to_string()
    }

    /// The cursor, as a byte offset (where the palette's snippet goes).
    pub fn cursor_offset(&self, cx: &App) -> std::ops::Range<usize> {
        self.state.read(cx).selected_range()
    }

    /// Shows the welcome screen over this untitled editor while it is empty.
    pub fn set_welcome(&mut self, project: bool, recent: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.welcome = Some((project, recent));
        cx.notify();
    }

    /// The welcome page, nobody typed in it yet.
    pub fn is_welcome(&self, cx: &App) -> bool {
        self.welcome.is_some() && self.is_blank(cx)
    }

    /// True for an untitled editor nobody typed in: opening a file replaces it.
    pub fn is_blank(&self, cx: &App) -> bool {
        self.path.is_none() && self.state.read(cx).value().is_empty()
    }

    /// The indentation as shown in the status bar.
    pub fn indent_label(&self, cx: &App) -> String {
        let indent = cx.global::<Settings>().indent(self.language);
        if indent.hard_tabs {
            tf("Tabulations : {}", &[&indent.tab_size.to_string()])
        } else {
            tf("Espaces : {}", &[&indent.tab_size.to_string()])
        }
    }

    /// The language as shown in the status bar.
    pub fn language_label(&self) -> &'static str {
        match self.language {
            "c" => "C",
            "cpp" => "C++",
            "python" => "Python",
            "rust" => "Rust",
            "bash" => "Shell",
            "make" => "Makefile",
            "markdown" => "Markdown",
            "toml" => "TOML",
            _ => t("Texte"),
        }
    }

    /// ctrl-g: puts the cursor at the start of `line` (from 1).
    pub fn go_to_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let position = gpui_kit::base::input::Position { line: line.saturating_sub(1) as u32, character: 0 };
        self.state.update(cx, |s, cx| s.set_cursor_position(position, window, cx));
    }

    /// What an extension's command or hook gets to know.
    pub fn context(&self, cx: &App) -> crate::extensions::Context {
        let (line, column) = self.cursor(cx);
        crate::extensions::Context {
            path: self.path.clone(),
            language: self.language.to_string(),
            text: self.state.read(cx).text().to_string(),
            line,
            column,
            typed: String::new(),
        }
    }

    /// The context of a "type" hook: what was typed, without the whole
    /// text (built on every keystroke).
    pub fn typing_context(&self, typed: String, cx: &App) -> crate::extensions::Context {
        let (line, column) = self.cursor(cx);
        crate::extensions::Context { path: self.path.clone(), language: self.language.to_string(), text: String::new(), line, column, typed }
    }

    /// Replaces the whole text (one undo step), keeping the cursor about
    /// where it was. Nothing happens when the text is the same.
    pub fn replace_all(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let old = state.text().to_string();
        let Some((range, middle)) = changed_part(&old, text) else { return };
        // Any edit closes the completion menu: an extension's change (the 42
        // header's "Updated") waits for the next save rather than take the
        // menu away while you choose.
        if state.completion_menu_state().open {
            return;
        }
        // Only the part that changed: the rest keeps its colors (rewriting
        // everything made the code flash uncolored), the selection stays.
        let selection = state.selected_range();
        let delta = middle.len() as isize - range.len() as isize;
        let shift = |at: usize| {
            if at >= range.end {
                (at as isize + delta) as usize
            } else if at > range.start {
                range.start + middle.len().min(at - range.start)
            } else {
                at
            }
        };
        let kept = shift(selection.start)..shift(selection.end);
        self.state.update(cx, |s, cx| {
            s.set_selected_range(range.clone(), cx);
            s.replace(middle.to_string(), window, cx);
            let clip = |mut at: usize| {
                at = at.min(text.len());
                while !text.is_char_boundary(at) {
                    at -= 1;
                }
                at
            };
            s.set_selected_range(clip(kept.start)..clip(kept.end), cx);
        });
    }

    /// `(`, `[`, `{`, `"`, `'` or a backtick typed over a selection wraps
    /// it (like VSCode) instead of replacing it; the selection stays on the
    /// text. True when it did.
    /// Shows `float` above the cursor, rising and fading (ctx:float).
    pub fn float(&mut self, float: &crate::extensions::Float, cx: &mut Context<Self>) {
        // The caret from the last prepaint, already scrolled: cursor_layout()
        // takes the scroll off a second time, so once the file is scrolled
        // the letters would start far lower, down on the terminal.
        let Some(geometry) = self.state.read(cx).prepaint_caret_geometry() else { return };
        let caret = geometry.cursor_bounds();
        let area = geometry.input_bounds();
        // A caret outside the code area (line just left the view) never
        // makes letters rise over another panel.
        if !area.contains(&caret.origin) {
            return;
        }
        let theme = cx.theme();
        let color = match float.color.as_str() {
            c if c.starts_with('#') => crate::theme_creator::parse_hex(c),
            "primary" | "accent" => Some(theme.primary),
            "foreground" => Some(theme.foreground),
            "muted" => Some(theme.muted_foreground),
            name => theme.highlight_theme.style.syntax.style(name).and_then(|s| s.color),
        }
        .unwrap_or(theme.primary);
        // Left, right, a little more left…: a cascade, not a column.
        self.floated = self.floated.wrapping_add(1);
        let drift = [-6., 5., -3., 7., -5., 3.][self.floated as usize % 6];
        // Not too many at once: a long paste stays light.
        if self.floaters.len() >= 200 {
            self.floaters.remove(0);
        }
        self.floaters.push(Floater {
            text: float.text.clone().into(),
            origin: caret.origin,
            born: Instant::now(),
            life: Duration::from_secs_f32(float.seconds),
            size: float.size,
            color,
            rise: float.rise,
            drift,
        });
        cx.notify();
    }

    #[cfg(test)]
    pub fn floating(&self) -> Vec<String> {
        self.floaters.iter().map(|f| f.text.to_string()).collect()
    }

    /// Where the floaters start, and the code area they must start in.
    #[cfg(test)]
    pub fn floating_at(&self, cx: &App) -> (Vec<Point<Pixels>>, Bounds<Pixels>) {
        let area = self.state.read(cx).input_bounds();
        (self.floaters.iter().map(|f| f.origin).collect(), area)
    }

    /// The floaters still alive, placed for this frame.
    fn render_floaters(&mut self, window: &mut Window, cx: &App) -> Vec<AnyElement> {
        let now = Instant::now();
        self.floaters.retain(|f| now < f.born + f.life);
        if self.floaters.is_empty() {
            return Vec::new();
        }
        window.request_animation_frame();
        let font = cx.global::<Settings>().editor.font_family.clone();
        self.floaters
            .iter()
            .map(|f| {
                let t = (now - f.born).as_secs_f32() / f.life.as_secs_f32();
                let (dx, dy, opacity) = floater_place(t, f.rise, f.drift);
                // Starts just above the cursor's line.
                let at = point(f.origin.x + px(dx), f.origin.y - px(f.size * 1.3) + px(dy));
                deferred(
                    anchored().position(at).child(
                        div()
                            .font_family(font.clone())
                            .text_size(px(f.size))
                            .line_height(px(f.size * 1.2))
                            .whitespace_nowrap()
                            .text_color(f.color.opacity(opacity))
                            .child(f.text.clone()),
                    ),
                )
                .with_priority(3)
                .into_any_element()
            })
            .collect()
    }

    fn surround(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let m = &event.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return false;
        }
        let typed = event.keystroke.key_char.as_deref().unwrap_or(event.keystroke.key.as_str());
        let close = match typed {
            "(" => ")",
            "[" => "]",
            "{" => "}",
            "\"" => "\"",
            "'" => "'",
            "`" => "`",
            _ => return false,
        };
        let state = self.state.read(cx);
        let range = state.selected_range();
        if range.is_empty() {
            return false;
        }
        let inner = state.text().slice(range.clone()).to_string();
        let wrapped = format!("{typed}{inner}{close}");
        let (start, len) = (range.start, inner.len());
        self.state.update(cx, |s, cx| {
            s.replace(wrapped, window, cx);
            s.set_selected_range(start + typed.len()..start + typed.len() + len, cx);
        });
        true
    }

    /// Shows what changed since the last commit in the gutter: green added,
    /// blue changed, red where lines were removed.
    pub fn set_git_changes(&mut self, changes: Vec<crate::git_marks::Change>, cx: &mut Context<Self>) {
        use crate::git_marks::Kind;
        use gpui_kit::component::input::GutterDecoration;
        if changes == self.git_changes && self.git_marks.is_some() {
            return;
        }
        let theme = cx.theme();
        let (added, changed, removed) = (theme.success, theme.info, theme.danger);
        let text = self.state.read(cx).text().clone();
        let lines = text.lines_len();
        let marks: Vec<GutterDecoration> = changes
            .iter()
            .filter(|c| c.lines.start >= 1 && c.lines.start <= lines)
            .map(|c| {
                let first = c.lines.start - 1;
                let last = (c.lines.end - 1).clamp(c.lines.start, lines) - 1;
                let range = text.line_start_offset(first)..text.line_end_offset(last);
                let color = match c.kind {
                    Kind::Added => added,
                    Kind::Changed => changed,
                    Kind::Removed => removed,
                };
                GutterDecoration::new(range).with_color(color)
            })
            .collect();
        match &self.git_marks {
            Some(collection) => collection.set(marks, cx),
            None => {
                let collection = self.state.update(cx, |s, cx| s.create_gutter_decorations_collection(marks, cx));
                self.git_marks = Some(collection);
            }
        }
        self.git_changes = changes;
    }

    /// Selects columns (in characters) of a line (from 1) and scrolls there.
    pub fn select_at(&mut self, line: usize, columns: std::ops::Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let at = |character: usize| gpui_kit::base::input::Position { line: line.saturating_sub(1) as u32, character: character as u32 };
        self.state.update(cx, |s, cx| {
            s.set_cursor_position(at(columns.start), window, cx);
            let start = s.text().position_to_offset(&at(columns.start));
            let end = s.text().position_to_offset(&at(columns.end));
            s.set_selected_range(start..end, cx);
        });
    }

    /// The selected text, when it is on one line (to search for it).
    pub fn selected_word(&self, cx: &App) -> Option<String> {
        let state = self.state.read(cx);
        let range = state.selected_range();
        let text = state.text().slice(range).to_string();
        (!text.is_empty() && !text.contains('\n')).then_some(text)
    }

    /// Types `text` at the cursor (over the selection).
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.replace(text.to_string(), window, cx));
    }

    /// The errors and warnings the language server reported.
    pub fn problems(&self, cx: &App) -> Vec<problems::Problem> {
        use gpui_kit::component::highlighter::DiagnosticSeverity;
        let Some(diagnostics) = self.state.read(cx).diagnostics() else { return Vec::new() };
        diagnostics
            .iter()
            .filter_map(|entry| {
                let severity = match entry.severity {
                    DiagnosticSeverity::Error => problems::Severity::Error,
                    DiagnosticSeverity::Warning => problems::Severity::Warning,
                    _ => return None,
                };
                let start = entry.range.start;
                let position = self.state.read(cx).text().offset_to_position(start);
                Some(problems::Problem {
                    line: position.line as usize,
                    column: position.character as usize,
                    severity,
                    message: entry.message.clone(),
                })
            })
            .collect()
    }

    /// Puts the cursor on a problem and the focus in the editor.
    fn go_to_problem(&mut self, line: usize, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        let position = gpui_kit::base::input::Position { line: line as u32, character: column as u32 };
        self.state.update(cx, |s, cx| s.set_cursor_position(position, window, cx));
        self.state.read(cx).focus_handle(cx).focus(window, cx);
    }

    /// F8 / shift-F8: the next or previous problem, wrapping around.
    fn jump_to_problem(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (line, column) = self.cursor(cx);
        let problems = self.problems(cx);
        if let Some(problem) = problems::next(&problems, (line - 1, column - 1), forward) {
            let (line, column) = (problem.line, problem.column);
            self.go_to_problem(line, column, window, cx);
        }
    }

    /// The arrows of errors out of sight, along the top or the bottom of the
    /// code (from `left`, the gutter's separator).
    fn render_arrows(&self, left: Pixels, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !cx.global::<Settings>().editor.error_arrows {
            return Vec::new();
        }
        let problems = self.problems(cx);
        let state = self.state.read(cx);
        let Some(visible) = state.visible_row_range() else { return Vec::new() };
        if problems.is_empty() {
            return Vec::new();
        }
        let text = state.text().clone();
        let (above, below) = problems::arrows(&problems, visible, text.lines_len());
        let theme = cx.theme();
        let (danger, warning, background) = (theme.danger, theme.warning, theme.background);
        let mut bars = Vec::new();
        for (up, arrows) in [(true, above), (false, below)] {
            if arrows.is_empty() {
                continue;
            }
            let bar = div()
                .absolute()
                .left(left + px(4.))
                .right(px(18.))
                .h(px(12.))
                .when(up, |d| d.top_0())
                .when(!up, |d| d.bottom(px(2.)));
            let marks = arrows.into_iter().enumerate().map(|(ix, arrow)| {
                let first = arrow.problems[0].clone();
                let color = if first.severity == problems::Severity::Error { danger } else { warning };
                let code: SharedString = text.slice_line(first.line).to_string().trim().to_string().into();
                let messages: Vec<SharedString> = arrow.problems.iter().map(|p| p.message.clone()).collect();
                let (line, column) = (first.line, first.column);
                div()
                    .id((if up { "problem-up" } else { "problem-down" }, ix))
                    .absolute()
                    .top_0()
                    .left(relative(arrow.place * 0.97))
                    .w(px(12.))
                    .h(px(12.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .bg(background)
                    .text_size(px(9.))
                    .text_color(color)
                    .cursor_pointer()
                    .child(if up { "▲" } else { "▼" })
                    .tooltip(move |_, cx| {
                        let tip = problems::ArrowTip { line, code: code.clone(), messages: messages.clone() };
                        cx.new(|_| tip).into()
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.go_to_problem(line, column, window, cx)
                    }))
            });
            bars.push(bar.children(marks).into_any_element());
        }
        bars
    }

    /// Cursor line and column, from 1.
    pub fn cursor(&self, cx: &App) -> (usize, usize) {
        let position = self.state.read(cx).cursor_position();
        (position.line as usize + 1, position.character as usize + 1)
    }

    /// Follows settings.toml: the indentation of this file's language.
    pub fn apply_settings(&mut self, cx: &mut Context<Self>) {
        let indent = cx.global::<Settings>().indent(self.language);
        let (show, in_selection) = whitespace_marks(cx);
        let rounding = selection_rounding(cx);
        self.state.update(cx, |s, cx| {
            s.set_tab_size(indent, cx);
            s.set_whitespace_marks(show, in_selection, cx);
            s.set_selection_rounding(rounding, cx);
        });
        // The error arrows may have been turned on or off.
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.preview = false;
        self.dirty = true;
        cx.notify();
        // settings.toml's editor.autosave_delay_ms; 0 means no autosave.
        let delay = cx.global::<Settings>().editor.autosave_delay_ms;
        if self.path.is_some() && delay > 0 {
            self.autosave = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(delay)).await;
                this.update(cx, |this: &mut Self, cx| this.save(cx)).ok();
            }));
        }
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.autosave = None;
        let Some(path) = &self.path else { return };
        if !self.dirty {
            return;
        }
        let text = self.state.read(cx).value();
        match std::fs::write(path, text.as_bytes()) {
            Ok(()) => {
                self.dirty = false;
                cx.emit(EditorEvent::Saved);
                cx.notify();
            }
            Err(err) => eprintln!("feather: could not save {}: {err}", path.display()),
        }
    }

    /// The line comment of the language, for ctrl-/.
    fn comment_prefix(&self) -> Option<&'static str> {
        match self.language {
            "c" | "cpp" | "rust" => Some("//"),
            "python" | "bash" | "make" | "toml" => Some("#"),
            _ => None,
        }
    }

    /// Runs a line command on the text and selection: one replace (a single
    /// undo step), then the new selection.
    fn run(
        &mut self,
        command: impl FnOnce(&gpui_kit::base::input::Rope, std::ops::Range<usize>) -> Option<edit::Edit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.read(cx);
        let Some(edit) = command(state.text(), state.selected_range()) else { return };
        self.state.update(cx, |s, cx| {
            s.set_selected_range(edit.range, cx);
            s.replace(edit.text, window, cx);
            s.set_selected_range(edit.selection, cx);
        });
    }

    fn select(
        &mut self,
        command: impl FnOnce(&gpui_kit::base::input::Rope, std::ops::Range<usize>) -> Option<std::ops::Range<usize>>,
        add: bool,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.read(cx);
        let Some(range) = command(state.text(), state.selected_range()) else { return };
        let extend = add && !state.selected_range().is_empty();
        self.state.update(cx, |s, cx| {
            if extend {
                s.add_selection(range, cx)
            } else {
                s.set_selected_range(range, cx)
            }
        });
    }

    fn tab_label(&self, cx: &App) -> SharedString {
        // The welcome screen is a page, not an untitled file.
        if self.welcome.is_some() && self.is_blank(cx) {
            return t("Accueil").into();
        }
        if self.is_dirty() { format!("{} ●", self.name).into() } else { self.name.clone() }
    }
}

impl BasePanel for EditorPanel {
    fn panel_name(&self) -> &'static str {
        "Editor"
    }

    /// Closing a tab never loses work: pending changes are saved first.
    fn on_removed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
    }
}

impl Panel for EditorPanel {
    fn tab_name(&self, cx: &App) -> Option<SharedString> {
        Some(self.tab_label(cx))
    }

    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A preview tab is in italics, like in VSCode.
        div().when(self.preview, |d| d.italic()).child(self.tab_label(cx))
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for EditorPanel {}

/// What an editor tells the workspace.
pub enum EditorEvent {
    /// Written to its file (extensions' "save" hooks run).
    Saved,
    /// Text typed on the keyboard (extensions' "type" hooks run).
    Typed(String),
}

impl EventEmitter<EditorEvent> for EditorPanel {}

impl Focusable for EditorPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Render for EditorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Where the gutter ends (the error arrows sit against it; no line is
        // drawn there any more). From this panel's left edge the gutter is
        // [inset][numbers][fold arrows][gap][code], where the inset is how far
        // the editor's text area sits from the panel. All of it is only known
        // after a first layout.
        let state = self.state.read(cx);
        let separator_x = match (state.text_origin_offset(), state.text_bounds(), self.left_edge.get()) {
            (Some(code_offset), Some(text), Some(left)) => {
                Some(text.origin.x - left + code_offset - GUTTER_GAP)
            }
            _ => None,
        };
        if separator_x.is_none() {
            window.request_animation_frame();
        }
        let left_edge = self.left_edge.clone();
        let arrows = separator_x.map(|x| self.render_arrows(x, cx)).unwrap_or_default();
        let breadcrumbs = self.render_breadcrumbs(cx);
        let floaters = self.render_floaters(window, cx);
        div()
            .children(floaters)
            .relative()
            .size_full()
            .key_context("EditorPanel")
            // Before the editor types the key: a bracket or a quote over a
            // selection wraps it.
            // Backspace in an indentation of spaces: one whole step back.
            .capture_action(cx.listener(|this, _: &gpui_kit::component::input::Backspace, window, cx| {
                if this.backspace_indent(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if let Some(typed) = typed_text(event) {
                    cx.emit(EditorEvent::Typed(typed));
                }
                if this.surround(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_prepaint({
                let (id, focus) = (cx.entity_id(), self.state.focus_handle(cx));
                move |bounds, _, cx| {
                    left_edge.set(Some(bounds.origin.x));
                    crate::geometry::record(id, focus.clone(), bounds, cx);
                }
            })
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save(cx)))
            .on_action(cx.listener(|this, _: &ToggleComment, window, cx| {
                if let Some(prefix) = this.comment_prefix() {
                    this.run(|t, sel| edit::toggle_comment(t, sel, prefix), window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &MoveLineUp, window, cx| {
                this.run(|t, sel| edit::move_lines(t, sel, true), window, cx)
            }))
            .on_action(cx.listener(|this, _: &MoveLineDown, window, cx| {
                this.run(|t, sel| edit::move_lines(t, sel, false), window, cx)
            }))
            .on_action(cx.listener(|this, _: &DuplicateLine, window, cx| {
                this.run(|t, sel| Some(edit::duplicate_lines(t, sel)), window, cx)
            }))
            .on_action(cx.listener(|this, _: &DeleteLine, window, cx| {
                this.run(|t, sel| Some(edit::delete_lines(t, sel)), window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectLine, _, cx| {
                this.select(|t, sel| Some(edit::select_line(t, sel)), false, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectNextOccurrence, _, cx| {
                this.select(edit::next_occurrence, true, cx)
            }))
            .on_action(cx.listener(|this, _: &AcceptCompletion, window, cx| {
                use crate::config::AcceptCompletion as Key;
                // A snippet's prefix, or its next field, before anything else.
                if this.tab_snippet(window, cx) {
                    cx.stop_propagation();
                    return;
                }
                let open = this.state.read(cx).completion_menu_state().open;
                if open && cx.global::<Settings>().editor.accept_completion != Key::Enter {
                    let enter = gpui_kit::component::input::Enter { secondary: false, shift: false };
                    this.state.update(cx, |s, cx| s.route_overlay_action(Box::new(enter), window, cx));
                    // Taken: not indented as well.
                    cx.stop_propagation();
                } else {
                    // Tab as usual: indent.
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &EnterKey, _, cx| {
                use crate::config::AcceptCompletion as Key;
                if cx.global::<Settings>().editor.accept_completion == Key::Tab {
                    // Enter goes to the next line, the menu closes.
                    this.state.update(cx, |s, cx| s.dismiss_completion_overlay(cx));
                }
                cx.propagate();
            }))
            .on_action(cx.listener(|this, _: &NextProblem, window, cx| this.jump_to_problem(true, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousProblem, window, cx| this.jump_to_problem(false, window, cx)))
            .flex()
            .flex_col()
            .children(breadcrumbs)
            // The code, with its error arrows over its top and bottom.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        Editor::new(&self.state)
                            .bordered(false)
                            .h(relative(1.))
                            .gutter_style(GutterStyle::default().with_gap(GUTTER_GAP)),
                    )
                    .children(arrows),
            )
            // A Markdown file: its preview a click away (ctrl-shift-v).
            .when(self.language() == "markdown", |this| {
                this.child(
                    div().absolute().top_1().right_4().child(
                        Button::new("markdown-preview")
                            .label(t("Aperçu"))
                            .small()
                            .ghost()
                            .tooltip(t("Aperçu du Markdown, à côté (ctrl-shift-v)"))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::workspace::MarkdownPreview), cx)),
                    ),
                )
            })
            .when_some(self.welcome.as_ref().filter(|_| self.is_blank(cx)), |this, (project, recent)| {
                this.child(crate::welcome::render(*project, recent, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::language_for;

    #[test]
    fn scopes_are_found_around_the_cursor() {
        use super::{ScopeKind::*, scopes};
        let python = ["class Maze(Base):", "    SIZE = 3", "", "    def draw(self, x):", "        if x:", "            pass", "", "def main():", "    run()"];
        let names = |line, lang, text: &[&str]| scopes(text, line, lang).into_iter().map(|(_, n, k)| (n, k)).collect::<Vec<_>>();
        assert_eq!(names(5, "python", &python), [("Maze".to_string(), Class), ("draw".to_string(), Function)]);
        assert_eq!(names(1, "python", &python), [("Maze".to_string(), Class)]);
        assert_eq!(names(3, "python", &python), [("Maze".to_string(), Class), ("draw".to_string(), Function)], "on its own line");
        assert_eq!(names(8, "python", &python), [("main".to_string(), Function)]);
        let c = ["#include <unistd.h>", "", "int\tft_strlen(char *s)", "{", "\tint\ti;", "", "\treturn (i);", "}", "", "int main(void) {", "  return 0;", "}"];
        assert_eq!(names(5, "c", &c), [("ft_strlen".to_string(), Function)]);
        assert!(names(8, "c", &c).is_empty(), "between functions");
        assert_eq!(names(10, "c", &c), [("main".to_string(), Function)]);
    }

    #[test]
    fn a_selected_name_finds_its_other_whole_places() {
        use super::other_places;
        let text = "count = 1\nrecount(count)\ncount_two = count";
        let first = 0..5;
        let found: Vec<_> = other_places(text, first).into_iter().map(|r| r.start).collect();
        assert_eq!(found, [18, 37], "not inside recount nor count_two");
        assert!(other_places(text, 0..3).is_empty(), "part of a name");
        assert!(other_places(text, 0..7).is_empty(), "not only a name");
    }

    #[test]
    fn backspace_in_spaces_goes_back_one_step() {
        use super::indent_backspace;
        assert_eq!(indent_backspace("        ", 4), Some(4));
        assert_eq!(indent_backspace("      ", 4), Some(2), "to the previous step");
        assert_eq!(indent_backspace("    x", 4), None, "not in the indentation");
        assert_eq!(indent_backspace("", 4), None);
        assert_eq!(indent_backspace("\t", 4), None);
    }

    #[test]
    fn only_the_changed_part_is_replaced() {
        use super::changed_part;
        assert_eq!(changed_part("abc", "abc"), None);
        let old = "/* Updated: 10:00 */\nint x;\n";
        let new = "/* Updated: 10:05 */\nint x;\n";
        let (range, middle) = changed_part(old, new).unwrap();
        assert_eq!((&old[range.clone()], middle), ("0", "5"), "one digit, not the whole text");
        assert_eq!(changed_part("aéb", "aèb"), Some((1..3, "è")), "cut at characters");
        assert_eq!(changed_part("aaa", "aaaa"), Some((3..3, "a")));
        assert_eq!(changed_part("abcd", "ad"), Some((1..3, "")));
    }

    #[test]
    fn c_placeholders_and_escapes_are_found() {
        let found = |text: &str| super::placeholders(text).into_iter().map(|r| text[r].to_string()).collect::<Vec<_>>();
        assert_eq!(found(r#""%d %-5s %lu %.2f %% %*d\n""#), ["%d", "%-5s", "%lu", "%.2f", "%%", "%*d", "\\n"]);
        assert_eq!(found(r#""\x1b[0m \033 \t""#), ["\\x1b", "\\033", "\\t"]);
        assert!(found(r#""100%.""#).is_empty(), "a lone percent sign is text");
        assert!(found(r#""é%""#).is_empty());
    }

    #[test]
    fn python_string_prefixes_are_found() {
        use gpui_kit::component::input::Rope;
        let text = Rope::from("f\"x\" rb'y' \"z\" fr");
        assert_eq!(super::string_prefix_len(&text, &(0..4)), 1);
        assert_eq!(super::string_prefix_len(&text, &(5..10)), 2);
        assert_eq!(super::string_prefix_len(&text, &(11..14)), 0, "no prefix");
        assert_eq!(super::string_prefix_len(&text, &(15..17)), 0, "letters without a quote");
        let emoji = gpui_kit::component::input::Rope::from("\"😀\" f\"🎉\"");
        assert_eq!(super::string_prefix_len(&emoji, &(0..6)), 0, "an emoji right after the quote");
        assert_eq!(super::string_prefix_len(&emoji, &(1..5)), 0, "a run starting on the emoji");
        assert_eq!(super::string_prefix_len(&emoji, &(7..14)), 1);
    }

    #[test]
    fn languages_follow_the_file_name() {
        assert_eq!(language_for(Path::new("src/main.c")), "c");
        assert_eq!(language_for(Path::new("libft.h")), "c");
        assert_eq!(language_for(Path::new("Makefile")), "make");
        assert_eq!(language_for(Path::new("a.py")), "python");
        assert_eq!(language_for(Path::new("notes")), "text");
    }
}
