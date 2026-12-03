//! The project search tab (ctrl-shift-f): a field, then the matching lines
//! by file. A click opens the file on the match, selected. The search runs
//! off the interface's thread, 150 ms after the last keystroke.

use crate::i18n::{t, tf};
use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    component::{
        ActiveTheme as _,
        dock::{BasePanel, Panel, PanelEvent},
        input::{Input, InputEvent, InputState},
    },
    *,
};

use crate::{
    explorer::{ICON_FONT, file_icon},
    search::{self, FileMatches},
};

/// Lines shown at most (a search for "e" would list the whole project).
const LIMIT: usize = 2000;

pub enum SearchEvent {
    /// Open a file, the match selected (line from 1, columns in characters).
    Open { path: PathBuf, line: usize, columns: std::ops::Range<usize> },
}

pub struct SearchPanel {
    input: Entity<InputState>,
    roots: Vec<PathBuf>,
    pub(crate) results: Vec<FileMatches>,
    /// How long the last search took, and whether it hit the limit.
    took: Option<(Duration, bool)>,
    searching: Option<Task<()>>,
    _changes: Subscription,
}

impl EventEmitter<SearchEvent> for SearchPanel {}

impl SearchPanel {
    pub fn new(roots: Vec<PathBuf>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("Chercher dans le projet")));
            let changes = cx.subscribe(&input, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule(cx);
                }
            });
            Self { input, roots, results: Vec::new(), took: None, searching: None, _changes: changes }
        })
    }

    /// The folders searched (the file list's).
    pub fn set_roots(&mut self, roots: Vec<PathBuf>) {
        self.roots = roots;
    }

    /// Puts `query` in the field (the selected text, say) and searches.
    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.set_value(query.to_string(), window, cx));
        self.schedule(cx);
    }

    pub fn focus_field(&self, window: &mut Window, cx: &mut App) {
        self.input.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn schedule(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().to_string();
        let roots = self.roots.clone();
        self.searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let found = cx
                .background_spawn(async move {
                    let started = std::time::Instant::now();
                    let files: Vec<(PathBuf, String)> =
                        crate::palette::index_roots(&roots).into_iter().map(|f| (f.path, f.relative)).collect();
                    let results = search::search(&files, &query, LIMIT);
                    (results, started.elapsed())
                })
                .await;
            this.update(cx, |this, cx| {
                let (results, took) = found;
                let total: usize = results.iter().map(|f| f.lines.len()).sum();
                this.took = Some((took, total >= LIMIT));
                this.results = results;
                this.searching = None;
                cx.notify();
            })
            .ok();
        }));
    }
}

impl BasePanel for SearchPanel {
    fn panel_name(&self) -> &'static str {
        "Search"
    }
}

impl Panel for SearchPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(t("Recherche").into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        t("Recherche")
    }
}

impl EventEmitter<PanelEvent> for SearchPanel {}

impl Focusable for SearchPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        // The match: the selection's color (see-through in every theme).
        let (muted, hover, highlight) = (theme.muted_foreground, theme.list_hover, theme.selection);
        let total: usize = self.results.iter().map(|f| f.lines.len()).sum();
        let summary = match self.took {
            None => String::new(),
            Some(_) if self.results.is_empty() => t("Aucun résultat").to_string(),
            Some((took, capped)) => tf(
                "{}{} ligne(s) dans {} fichier(s) · {} ms",
                &[&total.to_string(), if capped { "+" } else { "" }, &self.results.len().to_string(), &took.as_millis().to_string()],
            ),
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        for (f, file) in self.results.iter().enumerate() {
            let name = file.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let (glyph, color) = file_icon(&name, false, false);
            let color = color.map(|c| Hsla::from(rgb(c))).unwrap_or(muted);
            rows.push(
                div()
                    .pt_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().font_family(ICON_FONT).text_color(color).child(glyph.to_string()))
                    .child(div().child(file.relative.clone()))
                    .child(div().text_xs().text_color(muted).child(file.lines.len().to_string()))
                    .into_any_element(),
            );
            for (l, line) in file.lines.iter().enumerate() {
                // The match, highlighted in the shown (trimmed) text.
                let start = line.columns.start.saturating_sub(line.trimmed);
                let end = line.columns.end.saturating_sub(line.trimmed);
                let byte = |chars: usize| line.text.char_indices().nth(chars).map_or(line.text.len(), |(b, _)| b);
                let range = byte(start)..byte(end);
                let styled = StyledText::new(line.text.clone())
                    .with_highlights([(range, HighlightStyle { background_color: Some(highlight), ..Default::default() })]);
                let (path, at, columns) = (file.path.clone(), line.line, line.columns.clone());
                rows.push(
                    div()
                        .id(("result", f * 100_000 + l))
                        .flex()
                        .gap_3()
                        .pl_6()
                        .py(px(2.))
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .child(div().w(px(44.)).flex_none().text_right().text_color(muted).child(line.line.to_string()))
                        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(styled))
                        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                            cx.emit(SearchEvent::Open { path: path.clone(), line: at, columns: columns.clone() });
                        }))
                        .into_any_element(),
                );
            }
        }
        div()
            .size_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().max_w(px(640.)).child(Input::new(&self.input)))
            .child(div().text_sm().text_color(muted).child(summary))
            .child(
                div()
                    .id("search-results")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .font_family(cx.global::<crate::config::Settings>().editor.font_family.clone())
                    .text_sm()
                    .children(rows),
            )
    }
}
