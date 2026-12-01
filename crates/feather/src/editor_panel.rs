//! The code editor panel: one file in a gpui-kit editor.
//!
//! ctrl-s saves. A change marks the tab with a dot and saves on its own one
//! second after the last keystroke (like VSCode's `files.autoSave:
//! afterDelay`); settings.toml will make that configurable.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    component::{
        ActiveTheme as _, ElementExt as _,
        dock::{BasePanel, Panel, PanelEvent},
        input::{Editor, EditorState, GoToDefinition, GutterStyle, InputEvent, ShowCompletions},
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{config::Settings, edit, perf};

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
    ]
);

pub fn init(cx: &mut App) {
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
    ]);
}

/// Space between the fold arrows and the code; the separator starts it.
const GUTTER_GAP: Pixels = px(8.);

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
            if path.is_some() {
                perf::file_opened(started.elapsed(), lines);
            }
            let name = path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "sans titre".into());
            let changes = cx.subscribe(&state, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.changed(cx);
                }
            });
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

    /// True for an untitled editor nobody typed in: opening a file replaces it.
    pub fn is_blank(&self, cx: &App) -> bool {
        self.path.is_none() && self.state.read(cx).value().is_empty()
    }

    /// The indentation as shown in the status bar.
    pub fn indent_label(&self, cx: &App) -> String {
        let indent = cx.global::<Settings>().indent(self.language);
        if indent.hard_tabs {
            format!("Tabulations : {}", indent.tab_size)
        } else {
            format!("Espaces : {}", indent.tab_size)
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
            _ => "Texte",
        }
    }

    /// ctrl-g: puts the cursor at the start of `line` (from 1).
    pub fn go_to_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let position = gpui_kit::base::input::Position { line: line.saturating_sub(1) as u32, character: 0 };
        self.state.update(cx, |s, cx| s.set_cursor_position(position, window, cx));
    }

    /// Cursor line and column, from 1.
    pub fn cursor(&self, cx: &App) -> (usize, usize) {
        let position = self.state.read(cx).cursor_position();
        (position.line as usize + 1, position.character as usize + 1)
    }

    /// Follows settings.toml: the indentation of this file's language.
    pub fn apply_settings(&mut self, cx: &mut Context<Self>) {
        let indent = cx.global::<Settings>().indent(self.language);
        self.state.update(cx, |s, cx| s.set_tab_size(indent, cx));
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

    fn tab_label(&self) -> SharedString {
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
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.tab_label())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // A preview tab is in italics, like in VSCode.
        div().when(self.preview, |d| d.italic()).child(self.tab_label())
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for EditorPanel {}

impl Focusable for EditorPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Render for EditorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The separator: a 1 px line drawn over the editor, right after the
        // fold arrows. From this panel's left edge the gutter is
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
        let border = cx.theme().border;
        let left_edge = self.left_edge.clone();
        div()
            .relative()
            .size_full()
            .key_context("EditorPanel")
            .on_prepaint(move |bounds, _, _| left_edge.set(Some(bounds.origin.x)))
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
            .child(
                Editor::new(&self.state)
                    .bordered(false)
                    .h(relative(1.))
                    .gutter_style(GutterStyle::default().with_gap(GUTTER_GAP)),
            )
            .children(separator_x.map(|x| {
                div().absolute().top_0().bottom_0().left(x).w(px(1.)).bg(border)
            }))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::language_for;

    #[test]
    fn languages_follow_the_file_name() {
        assert_eq!(language_for(Path::new("src/main.c")), "c");
        assert_eq!(language_for(Path::new("libft.h")), "c");
        assert_eq!(language_for(Path::new("Makefile")), "make");
        assert_eq!(language_for(Path::new("a.py")), "python");
        assert_eq!(language_for(Path::new("notes")), "text");
    }
}
