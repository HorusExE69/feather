//! A minimal file list. The real explorer (tree, opening files) is step 2.

use std::path::PathBuf;

use gpui_kit::{
    component::{
        ActiveTheme as _,
        dock::{BasePanel, Panel, PanelEvent},
    },
    prelude::FluentBuilder as _,
    *,
};

pub struct ExplorerPanel {
    focus_handle: FocusHandle,
    entries: Vec<(SharedString, bool)>,
}

impl ExplorerPanel {
    pub fn new(dir: PathBuf, cx: &mut App) -> Entity<Self> {
        let mut entries: Vec<(SharedString, bool)> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| {
                        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                        (e.file_name().to_string_lossy().to_string().into(), is_dir)
                    })
                    .filter(|(name, _): &(SharedString, bool)| !name.starts_with('.'))
                    .collect()
            })
            .unwrap_or_default();
        entries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        cx.new(|cx| Self { focus_handle: cx.focus_handle(), entries })
    }
}

impl BasePanel for ExplorerPanel {
    fn panel_name(&self) -> &'static str {
        "Explorer"
    }
}

impl Panel for ExplorerPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Fichiers".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Fichiers"
    }
}

impl EventEmitter<PanelEvent> for ExplorerPanel {}

impl Focusable for ExplorerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ExplorerPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        div()
            .id("explorer")
            .track_focus(&self.focus_handle)
            .key_context("Explorer")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus_handle.focus(window, cx)),
            )
            .size_full()
            .overflow_y_scroll()
            .py_1()
            .text_sm()
            .children(self.entries.iter().map(|(name, is_dir)| {
                let label = if *is_dir { format!("{name}/") } else { name.to_string() };
                div()
                    .px_3()
                    .py(px(2.))
                    .when(*is_dir, |d| d.text_color(muted))
                    .child(label)
            }))
    }
}
