//! The main window: a dock with the file list, the editor and the terminal.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        Theme, ThemeMode,
        dock::{BasePanel, DockArea, DockLayout, DockPlacement, DockSkin},
    },
    *,
};

use crate::{editor_panel::EditorPanel, explorer::ExplorerPanel, perf, terminal::TerminalPanel};

actions!(
    horus,
    [ToggleTerminal, ToggleExplorer, Quit, MovePanelLeft, MovePanelRight, MovePanelDown, MovePanelCenter]
);

pub fn init(cx: &mut App) {
    // Dark until settings.toml lets you choose (step 2).
    Theme::change(ThemeMode::Dark, None, cx);
    let theme = Theme::global_mut(cx);
    theme.mono_font_family = "JetBrainsMono Nerd Font".into();
    theme.mono_font_size = px(13.);

    cx.bind_keys([
        KeyBinding::new("ctrl-`", ToggleTerminal, None),
        KeyBinding::new("ctrl-b", ToggleExplorer, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
    // Send the focused panel to an edge with ctrl-shift-arrow. Scoped to the
    // movable panels, so the editor keeps ctrl-shift-arrow for selecting
    // words. Not ctrl-alt-arrows: GNOME uses them to switch workspaces.
    for context in ["Terminal", "Explorer"] {
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-left", MovePanelLeft, Some(context)),
            KeyBinding::new("ctrl-shift-right", MovePanelRight, Some(context)),
            KeyBinding::new("ctrl-shift-down", MovePanelDown, Some(context)),
            KeyBinding::new("ctrl-shift-up", MovePanelCenter, Some(context)),
        ]);
    }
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
    terminal: Entity<TerminalPanel>,
    explorer: Entity<ExplorerPanel>,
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
            area.set_dock(DockPlacement::Left, DockLayout::tabs().panel(explorer.clone()), window, cx);
            area.set_dock(DockPlacement::Bottom, DockLayout::tabs().panel(terminal.clone()), window, cx);
            area.set_dock_size(DockPlacement::Left, px(220.), window, cx);
            area.set_dock_size(DockPlacement::Bottom, px(240.), window, cx);
        });

        let editor_focus = editor.read(cx).state.focus_handle(cx);
        editor_focus.focus(window, cx);

        Self {
            dock,
            editor,
            terminal,
            explorer,
            bench: if bench { Bench::Warmup(30) } else { Bench::Off },
        }
    }

    /// Moves the focused panel (terminal or file list) to another region.
    /// The editor stays in the center.
    fn move_focused_panel(&mut self, to: DockPlacement, window: &mut Window, cx: &mut Context<Self>) {
        let size = match to {
            DockPlacement::Center => None,
            DockPlacement::Bottom => Some(px(240.)),
            _ => Some(px(320.)),
        };
        if self.terminal.focus_handle(cx).contains_focused(window, cx) {
            let panel = self.terminal.clone();
            self.dock.update(cx, |d, cx| rehome(d, panel, to, size, window, cx));
            self.terminal.focus_handle(cx).focus(window, cx);
        } else if self.explorer.focus_handle(cx).contains_focused(window, cx) {
            let panel = self.explorer.clone();
            self.dock.update(cx, |d, cx| rehome(d, panel, to, size, window, cx));
            self.explorer.focus_handle(cx).focus(window, cx);
        }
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
            .on_action(cx.listener(|this, _: &MovePanelLeft, window, cx| {
                this.move_focused_panel(DockPlacement::Left, window, cx)
            }))
            .on_action(cx.listener(|this, _: &MovePanelRight, window, cx| {
                this.move_focused_panel(DockPlacement::Right, window, cx)
            }))
            .on_action(cx.listener(|this, _: &MovePanelDown, window, cx| {
                this.move_focused_panel(DockPlacement::Bottom, window, cx)
            }))
            .on_action(cx.listener(|this, _: &MovePanelCenter, window, cx| {
                this.move_focused_panel(DockPlacement::Center, window, cx)
            }))
            .child(self.dock.clone())
            // Painted last: marks the end of each frame for the measurements.
            .child(canvas(|_, _, _| {}, |_, _, _, _| perf::frame_painted()).absolute().size_0())
    }
}

/// Takes a panel out of its region and adds it to another one, opening that
/// region if it was collapsed.
fn rehome<P: BasePanel>(
    dock: &mut DockArea,
    panel: Entity<P>,
    to: DockPlacement,
    size: Option<Pixels>,
    window: &mut Window,
    cx: &mut Context<DockArea>,
) {
    dock.remove_panel(panel.clone(), window, cx);
    dock.add_panel(panel, to, size, window, cx);
    if to != DockPlacement::Center && !dock.is_dock_open(to) {
        dock.toggle_dock(to, window, cx);
    }
    // A region left empty by the move would keep its space: close it.
    for side in [DockPlacement::Left, DockPlacement::Right, DockPlacement::Bottom] {
        if dock.has_dock(side) && dock.is_dock_open(side) && dock.is_empty(side, cx) {
            dock.toggle_dock(side, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    // No glob import here: with test-support, `gpui_kit::*` also exports
    // GPUI's `test` macro, which would shadow Rust's own #[test].
    use gpui_kit::{
        Entity, Focusable as _, TestAppContext, VisualTestContext, component::dock::DockPlacement,
    };

    use super::{Workspace, init};

    fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
        });
        let (workspace, cx) =
            cx.add_window_view(|window, cx| Workspace::new(None, false, window, cx));
        cx.run_until_parked();
        (workspace, cx)
    }

    fn region_is_empty(workspace: &Entity<Workspace>, placement: DockPlacement, cx: &mut VisualTestContext) -> bool {
        cx.update(|_, cx| {
            let dock = workspace.read(cx).dock.clone();
            dock.read(cx).is_empty(placement, cx)
        })
    }

    #[gpui_kit::test]
    fn ctrl_shift_arrow_moves_the_focused_terminal(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        assert!(!region_is_empty(&workspace, DockPlacement::Bottom, cx));
        assert!(region_is_empty(&workspace, DockPlacement::Right, cx));

        cx.update(|window, cx| {
            let terminal = workspace.read(cx).terminal.clone();
            terminal.focus_handle(cx).focus(window, cx);
        });
        cx.simulate_keystrokes("ctrl-shift-right");
        cx.run_until_parked();

        assert!(!region_is_empty(&workspace, DockPlacement::Right, cx), "the terminal should be on the right");
        assert!(region_is_empty(&workspace, DockPlacement::Bottom, cx), "the bottom region should be empty");
    }

    #[gpui_kit::test]
    fn ctrl_shift_arrow_in_the_editor_moves_nothing(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-shift-right");
        cx.run_until_parked();
        assert!(region_is_empty(&workspace, DockPlacement::Right, cx));
        assert!(!region_is_empty(&workspace, DockPlacement::Bottom, cx));
    }
}
