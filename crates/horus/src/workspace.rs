//! The main window: a dock with the file list, the editor and the terminal.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        Theme,
        dock::{DockArea, DockLayout, DockPlacement, DockSkin},
    },
    *,
};

use crate::{editor_panel::EditorPanel, explorer::ExplorerPanel, perf, terminal::TerminalPanel};

actions!(horus, [ToggleTerminal, ToggleExplorer, Quit]);

pub fn init(cx: &mut App) {
    let theme = Theme::global_mut(cx);
    theme.mono_font_family = "JetBrainsMono Nerd Font".into();
    theme.mono_font_size = px(13.);

    cx.bind_keys([
        KeyBinding::new("ctrl-`", ToggleTerminal, None),
        KeyBinding::new("ctrl-b", ToggleExplorer, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
}

/// The scripted benchmark, one step per frame (see `--bench`).
#[derive(Clone, Copy)]
enum Bench {
    Off,
    Warmup(u32),
    Scroll(u32),
    Type(u32),
    Done,
}

const SCROLL_FRAMES: u32 = 300;
const SCROLL_STEP: f32 = 24.;
const TYPED_KEYS: u32 = 60;

pub struct Workspace {
    dock: Entity<DockArea>,
    editor: Entity<EditorPanel>,
    bench: Bench,
}

impl Workspace {
    pub fn new(path: Option<PathBuf>, bench: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cwd = std::env::current_dir().unwrap_or_default();
        let (file, dir) = match path {
            Some(p) if p.is_dir() => (None, p),
            Some(p) => {
                let dir = p
                    .parent()
                    .filter(|d| !d.as_os_str().is_empty())
                    .map(Path::to_path_buf)
                    .unwrap_or(cwd);
                (Some(p), dir)
            }
            None => (None, cwd),
        };

        let editor = EditorPanel::new(file, window, cx);
        let terminal = TerminalPanel::new(dir.clone(), window, cx);
        let explorer = ExplorerPanel::new(dir, cx);

        let dock = cx.new(|cx| {
            DockArea::new("horus", Some(1), window, cx).with_renderer(DockSkin::new(cx))
        });
        dock.update(cx, |area, cx| {
            area.set_center(DockLayout::tabs().panel(editor.clone()), window, cx);
            area.set_dock(DockPlacement::Left, DockLayout::tabs().panel(explorer), window, cx);
            area.set_dock(DockPlacement::Bottom, DockLayout::tabs().panel(terminal), window, cx);
            area.set_dock_size(DockPlacement::Left, px(220.), window, cx);
            area.set_dock_size(DockPlacement::Bottom, px(240.), window, cx);
        });

        let editor_focus = editor.read(cx).state.focus_handle(cx);
        editor_focus.focus(window, cx);

        Self { dock, editor, bench: if bench { Bench::Warmup(30) } else { Bench::Off } }
    }

    /// Advances the benchmark by one frame: warm up, scroll the editor one
    /// step per frame, then type a key every other frame, then report.
    fn bench_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.editor.read(cx).state.clone();
        self.bench = match self.bench {
            Bench::Off | Bench::Done => return,
            Bench::Warmup(0) => {
                perf::record_frames(true);
                Bench::Scroll(0)
            }
            Bench::Warmup(n) => Bench::Warmup(n - 1),
            Bench::Scroll(n) if n < SCROLL_FRAMES => {
                let y = px(-(n as f32) * SCROLL_STEP);
                state.update(cx, |s, cx| s.set_scroll_offset(point(px(0.), y), cx));
                Bench::Scroll(n + 1)
            }
            Bench::Scroll(_) => {
                perf::record_frames(false);
                state.update(cx, |s, cx| s.set_scroll_offset(point(px(0.), px(0.)), cx));
                Bench::Type(0)
            }
            Bench::Type(n) if n < TYPED_KEYS * 2 => {
                if n % 2 == 0 {
                    perf::edit_started();
                    state.update(cx, |s, cx| s.insert("x", window, cx));
                }
                Bench::Type(n + 1)
            }
            Bench::Type(_) => {
                println!("{}", perf::report(perf::resident_memory_mb()));
                cx.quit();
                Bench::Done
            }
        };
        window.request_animation_frame();
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if perf::first_paint_done() {
            self.bench_step(window, cx);
        } else if !matches!(self.bench, Bench::Off) {
            window.request_animation_frame();
        }

        div()
            .size_full()
            .on_action(cx.listener(|this, _: &ToggleTerminal, window, cx| {
                this.dock.update(cx, |d, cx| d.toggle_dock(DockPlacement::Bottom, window, cx));
            }))
            .on_action(cx.listener(|this, _: &ToggleExplorer, window, cx| {
                this.dock.update(cx, |d, cx| d.toggle_dock(DockPlacement::Left, window, cx));
            }))
            .child(self.dock.clone())
            // Painted last: marks the end of each frame for the measurements.
            .child(canvas(|_, _, _| {}, |_, _, _, _| perf::frame_painted()).absolute().size_0())
    }
}
