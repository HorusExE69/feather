//! The code editor panel: one file in a gpui-kit editor.

use std::{path::PathBuf, time::Instant};

use gpui_kit::{
    component::{
        dock::{BasePanel, Panel, PanelEvent},
        input::{Editor, EditorState, TabSize},
    },
    *,
};

use crate::perf;

pub struct EditorPanel {
    pub state: Entity<EditorState>,
    name: SharedString,
}

/// Tree-sitter language for a file extension.
fn language_for(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => "cpp",
        "py" => "python",
        "rs" => "rust",
        "sh" | "bash" | "zsh" => "bash",
        "toml" => "toml",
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
            let state = cx.new(|cx| {
                EditorState::new(window, cx)
                    .language(language)
                    .tab_size(TabSize { tab_size: 4, hard_tabs: true })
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
            Self { state, name: name.into() }
        })
    }
}

impl BasePanel for EditorPanel {
    fn panel_name(&self) -> &'static str {
        "Editor"
    }
}

impl Panel for EditorPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.name.clone())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.name.clone()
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
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Editor::new(&self.state).bordered(false).h(relative(1.)))
    }
}
