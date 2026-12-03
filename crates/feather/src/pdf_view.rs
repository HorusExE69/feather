//! The PDF viewer: a `.pdf` opens in a tab of its own, its pages drawn in
//! the background (hayro, pure Rust: the same on every system) and shown as
//! they come. `+` / `−` zoom. The text can be selected with the mouse
//! (across pages), copied with ctrl-c or the Copy button; ctrl-a selects all.

use crate::i18n::{t, tf};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

use futures::StreamExt as _;
use gpui_kit::{
    component::{
        ActiveTheme as _, ElementExt as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelEvent},
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::pdf_text::PageText;

actions!(pdf_view, [CopySelection, SelectAllText]);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-c", CopySelection, Some("PdfView")),
        KeyBinding::new("ctrl-a", SelectAllText, Some("PdfView")),
    ]);
}

/// Pixels per PDF point when drawing: sharp up to about 200 % zoom.
const RENDER_SCALE: f32 = 2.0;

struct Page {
    /// Size in PDF points (1/72 inch).
    width: f32,
    height: f32,
    image: Arc<Image>,
    text: PageText,
}

/// A place in the document's text: (page, character index).
type Spot = (usize, usize);

pub struct PdfView {
    focus_handle: FocusHandle,
    path: PathBuf,
    name: SharedString,
    pages: Vec<Page>,
    /// Pages in the file, once known.
    total: Option<usize>,
    error: Option<String>,
    /// 1.0: a PDF point is a screen pixel.
    zoom: f32,
    /// Where the selection started and where it ends now.
    selection: Option<(Spot, Spot)>,
    dragging: bool,
    /// Each page's place on screen, from the last frame.
    page_bounds: Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>,
    _rendering: Task<()>,
}

/// What the background renderer sends: the page count, then each page.
enum Rendered {
    Count(usize),
    Page { width: f32, height: f32, png: Vec<u8>, text: PageText },
    Error(String),
}

impl PdfView {
    pub fn new(path: PathBuf, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().into();
            let (sender, mut received) = futures::channel::mpsc::unbounded::<Rendered>();
            let file = path.clone();
            cx.background_spawn(async move { render_all(&file, &sender) }).detach();
            let rendering = cx.spawn(async move |this, cx| {
                while let Some(message) = received.next().await {
                    let alive = this.update(cx, |this: &mut Self, cx| {
                        match message {
                            Rendered::Count(n) => this.total = Some(n),
                            Rendered::Page { width, height, png, text } => this.pages.push(Page {
                                width,
                                height,
                                image: Arc::new(Image::from_bytes(ImageFormat::Png, png)),
                                text,
                            }),
                            Rendered::Error(e) => this.error = Some(e),
                        }
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            });
            Self {
                focus_handle: cx.focus_handle(),
                path,
                name,
                pages: Vec::new(),
                total: None,
                error: None,
                zoom: 1.25,
                selection: None,
                dragging: false,
                page_bounds: Rc::new(RefCell::new(Vec::new())),
                _rendering: rendering,
            }
        })
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    #[cfg(test)]
    pub fn pages_shown(&self) -> usize {
        self.pages.len()
    }

    /// The selection, first spot first.
    fn ordered(&self) -> Option<(Spot, Spot)> {
        let (a, b) = self.selection?;
        Some(if a <= b { (a, b) } else { (b, a) })
    }

    /// The selected text, pages separated by a blank line.
    pub fn selected_text(&self) -> String {
        let Some(((p0, i0), (p1, i1))) = self.ordered() else { return String::new() };
        let mut parts = Vec::new();
        for (ix, page) in self.pages.iter().enumerate().take(p1 + 1).skip(p0) {
            let start = if ix == p0 { i0 } else { 0 };
            let end = if ix == p1 { i1 } else { page.text.chars.len() };
            let text = page.text.text(start..end);
            if !text.is_empty() {
                parts.push(text);
            }
        }
        parts.join("\n\n")
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        if let Some(last) = self.pages.len().checked_sub(1) {
            self.selection = Some(((0, 0), (last, self.pages[last].text.chars.len())));
            cx.notify();
        }
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        let text = self.selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// The spot under a window position: the page it is on (or the nearest
    /// one), then the character there.
    fn spot_at(&self, position: Point<Pixels>) -> Option<Spot> {
        let bounds = self.page_bounds.borrow();
        let (ix, page_bounds) = bounds
            .iter()
            .enumerate()
            .filter_map(|(ix, b)| b.map(|b| (ix, b)))
            .min_by(|(_, a), (_, b)| {
                let distance = |b: &Bounds<Pixels>| {
                    let y = f32::from(position.y);
                    let (top, bottom) = (f32::from(b.top()), f32::from(b.bottom()));
                    if y < top { top - y } else if y > bottom { y - bottom } else { 0. }
                };
                distance(a).total_cmp(&distance(b))
            })?;
        let page = self.pages.get(ix)?;
        let x = f32::from(position.x - page_bounds.origin.x) / self.zoom;
        let y = f32::from(position.y - page_bounds.origin.y) / self.zoom;
        Some((ix, page.text.hit(x, y)))
    }
}

/// Parses the file and draws each page to PNG, with its text, one by one.
fn render_all(path: &std::path::Path, out: &futures::channel::mpsc::UnboundedSender<Rendered>) {
    use hayro::{
        PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings, hayro_syntax::Pdf,
        vello_cpu::color::palette::css::WHITE,
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            let _ = out.unbounded_send(Rendered::Error(e.to_string()));
            return;
        }
    };
    let pdf = match Pdf::new(bytes) {
        Ok(pdf) => pdf,
        Err(e) => {
            let _ = out.unbounded_send(Rendered::Error(tf("PDF illisible ({})", &[&format!("{e:?}")])));
            return;
        }
    };
    let pages = pdf.pages();
    let _ = out.unbounded_send(Rendered::Count(pages.len()));
    let cache = RenderCache::new();
    let interpreter = InterpreterSettings::default();
    let settings = RenderSettings::default();
    let pixmap_settings = PixmapSettings { x_scale: RENDER_SCALE, y_scale: RENDER_SCALE, bg_color: WHITE };
    for page in pages.iter() {
        let (width, height) = page.render_dimensions();
        let pixmap = hayro::render(page, &cache, &interpreter, &settings, &pixmap_settings);
        let Ok(png) = pixmap.into_png() else { continue };
        let text = crate::pdf_text::extract(page);
        // The tab was closed: nobody listens any more.
        if out.unbounded_send(Rendered::Page { width, height, png, text }).is_err() {
            return;
        }
    }
}

impl BasePanel for PdfView {
    fn panel_name(&self) -> &'static str {
        "PdfView"
    }
}

impl Panel for PdfView {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.name.clone())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.name.clone()
    }
}

impl EventEmitter<PanelEvent> for PdfView {}

impl Focusable for PdfView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PdfView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, sidebar) = (theme.muted_foreground, theme.border, theme.sidebar);
        // Pages are paper-white: the theme's selection, unless it is too pale
        // to show there, then a reader's blue.
        let selection = theme.selection;
        let highlight = if selection.l < 0.75 { Hsla { a: 0.4, ..selection } } else { hsla(0.58, 0.9, 0.5, 0.35) };
        let status = match (&self.error, self.total) {
            (Some(e), _) => e.clone(),
            (None, None) => t("Lecture…").into(),
            (None, Some(n)) if self.pages.len() < n => tf("{} / {} pages…", &[&self.pages.len().to_string(), &n.to_string()]),
            (None, Some(n)) => tf("{} page(s)", &[&n.to_string()]),
        };
        let has_selection = self.ordered().is_some_and(|(a, b)| a != b);
        let toolbar = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(border)
            .child(div().text_sm().text_color(muted).child(status))
            .child(div().flex_1())
            .when(has_selection, |bar| {
                bar.child(Button::new("pdf-copy").label(t("Copier")).small().ghost().on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| this.copy(cx),
                )))
            })
            .child(Button::new("pdf-zoom-out").label("−").small().ghost().on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.zoom = (this.zoom / 1.2).max(0.3);
                cx.notify();
            })))
            .child(div().w(px(52.)).text_center().text_sm().child(format!("{:.0} %", self.zoom * 100.)))
            .child(Button::new("pdf-zoom-in").label("+").small().ghost().on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.zoom = (this.zoom * 1.2).min(5.);
                cx.notify();
            })));

        let zoom = self.zoom;
        let selection = self.ordered();
        self.page_bounds.borrow_mut().resize(self.pages.len(), None);
        let pages = self.pages.iter().enumerate().map(|(ix, page)| {
            // The part of the selection on this page, as boxes.
            let marks = selection
                .filter(|((p0, _), (p1, _))| *p0 <= ix && ix <= *p1)
                .map(|((p0, i0), (p1, i1))| {
                    let start = if ix == p0 { i0 } else { 0 };
                    let end = if ix == p1 { i1 } else { page.text.chars.len() };
                    page.text.boxes(start..end)
                })
                .unwrap_or_default();
            let bounds = self.page_bounds.clone();
            div()
                .on_prepaint(move |b, _, _| {
                    if let Some(slot) = bounds.borrow_mut().get_mut(ix) {
                        *slot = Some(b);
                    }
                })
                .id(("pdf-page", ix))
                .relative()
                .shadow_md()
                .cursor(CursorStyle::IBeam)
                .child(img(page.image.clone()).w(px(page.width * zoom)).h(px(page.height * zoom)))
                .children(marks.into_iter().map(move |(x, y, w, h)| {
                    div().absolute().left(px(x * zoom)).top(px(y * zoom)).w(px(w * zoom)).h(px(h * zoom)).bg(highlight)
                }))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("PdfView")
            .track_focus(&self.focus_handle)
            .on_prepaint({
                let (id, focus) = (cx.entity_id(), self.focus_handle.clone());
                move |bounds, _, cx| crate::geometry::record(id, focus.clone(), bounds, cx)
            })
            .on_action(cx.listener(|this, _: &CopySelection, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &SelectAllText, _, cx| this.select_all(cx)))
            .child(toolbar)
            .child(
                div()
                    .id("pdf-pages")
                    .flex_1()
                    .min_h_0()
                    .overflow_scroll()
                    .bg(sidebar)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .py_4()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.focus_handle.focus(window, cx);
                            let spot = this.spot_at(event.position);
                            this.selection = spot.map(|s| (s, s));
                            this.dragging = spot.is_some();
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if !this.dragging || !event.dragging() {
                            return;
                        }
                        if let (Some((start, _)), Some(spot)) = (this.selection, this.spot_at(event.position)) {
                            this.selection = Some((start, spot));
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, _| this.dragging = false),
                    )
                    .children(pages),
            )
    }
}
