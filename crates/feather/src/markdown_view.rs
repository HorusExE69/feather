//! The Markdown preview (ctrl-shift-v in a Markdown file): the file as it
//! reads, beside its editor, following what you type. Images are found next
//! to the file.

use crate::i18n::tf;
use std::path::PathBuf;

use gpui_kit::{
    component::{
        ActiveTheme as _, ElementExt as _,
        dock::{BasePanel, Panel, PanelEvent},
        input::InputEvent,
        text::TextView,
    },
    *,
};

use crate::editor_panel::EditorPanel;

pub struct MarkdownView {
    focus_handle: FocusHandle,
    editor: Entity<EditorPanel>,
    name: SharedString,
    _changes: Subscription,
}

impl MarkdownView {
    pub fn new(editor: Entity<EditorPanel>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let state = editor.read(cx).state.clone();
            let changes = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            let file = editor.read(cx).path().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
            Self {
                focus_handle: cx.focus_handle(),
                name: tf("Aperçu {}", &[&file.unwrap_or_default()]).into(),
                editor,
                _changes: changes,
            }
        })
    }

    pub fn editor(&self) -> &Entity<EditorPanel> {
        &self.editor
    }

    #[cfg(test)]
    pub fn text(&self, cx: &App) -> String {
        self.editor.read(cx).state.read(cx).value().to_string()
    }
}

impl BasePanel for MarkdownView {
    fn panel_name(&self) -> &'static str {
        "MarkdownView"
    }
}

impl Panel for MarkdownView {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.name.clone())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.name.clone()
    }
}

impl EventEmitter<PanelEvent> for MarkdownView {}

impl Focusable for MarkdownView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for MarkdownView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let text = editor.state.read(cx).value().to_string();
        let folder: Option<PathBuf> = editor.path().and_then(|p| p.parent()).map(|p| p.to_path_buf());
        let view = TextView::markdown(("markdown-preview", self.editor.entity_id().as_u64() as usize), text)
            // Select with the mouse, copy with ctrl-c.
            .selectable(true)
            .image_source(move |uri| {
                let link = uri.to_string();
                let remote = link.contains("://") || link.starts_with("data:");
                match &folder {
                    Some(folder) if !remote => ImageSource::from(folder.join(link.trim_start_matches("./"))),
                    _ => ImageSource::from(uri.clone()),
                }
            });
        div()
            .id("markdown-view")
            .debug_selector(|| "markdown-view".into())
            .size_full()
            .overflow_y_scroll()
            .track_focus(&self.focus_handle)
            .on_prepaint({
                let (id, focus) = (cx.entity_id(), self.focus_handle.clone());
                move |bounds, _, cx| crate::geometry::record(id, focus.clone(), bounds, cx)
            })
            .bg(cx.theme().background)
            .child(div().max_w(px(820.)).mx_auto().px_8().py_6().child(view))
    }
}
