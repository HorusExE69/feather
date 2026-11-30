//! The main window: a dock with the file list, the editor and the terminal.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        Theme, ThemeMode,
        dock::{BasePanel, DockArea, DockLayout, DockPlacement, DockSkin, PanelId},
    },
    *,
};

use crate::{editor_panel::EditorPanel, explorer::ExplorerPanel, perf, terminal::TerminalPanel};

actions!(
    horus,
    [
        ToggleTerminal,
        ToggleExplorer,
        FocusEditor,
        FocusExplorer,
        Quit,
        MovePanelLeft,
        MovePanelRight,
        MovePanelDown,
        MovePanelCenter,
    ]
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
        KeyBinding::new("ctrl-1", FocusEditor, None),
        KeyBinding::new("ctrl-shift-e", FocusExplorer, None),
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
    /// Where the movable panels currently live.
    terminal_at: DockPlacement,
    explorer_at: DockPlacement,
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
            terminal_at: DockPlacement::Bottom,
            explorer_at: DockPlacement::Left,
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
            self.terminal_at = to;
            self.terminal.focus_handle(cx).focus(window, cx);
        } else if self.explorer.focus_handle(cx).contains_focused(window, cx) {
            let panel = self.explorer.clone();
            self.dock.update(cx, |d, cx| rehome(d, panel, to, size, window, cx));
            self.explorer_at = to;
            self.explorer.focus_handle(cx).focus(window, cx);
        }
    }

    /// Shows a panel (opening its region, selecting its tab) and focuses it.
    fn reveal<P: BasePanel>(&mut self, panel: Entity<P>, at: DockPlacement, window: &mut Window, cx: &mut Context<Self>) {
        self.dock.update(cx, |d, cx| {
            if at != DockPlacement::Center && !d.is_dock_open(at) {
                d.toggle_dock(at, window, cx);
            }
            d.select_panel(PanelId::from(panel.entity_id()), window, cx);
        });
        panel.focus_handle(cx).focus(window, cx);
    }

    /// ctrl-1, like VSCode.
    fn focus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        self.reveal(editor, DockPlacement::Center, window, cx);
    }

    /// ctrl-`, like VSCode: focus the terminal (showing it if needed); when it
    /// already has focus, hide it and go back to the code.
    fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.terminal_at;
        if self.terminal.focus_handle(cx).contains_focused(window, cx) {
            if at != DockPlacement::Center {
                self.dock.update(cx, |d, cx| {
                    if d.is_dock_open(at) {
                        d.toggle_dock(at, window, cx);
                    }
                });
            }
            self.focus_editor(window, cx);
        } else {
            let terminal = self.terminal.clone();
            self.reveal(terminal, at, window, cx);
        }
    }

    /// ctrl-shift-e: focus the file list, or go back to the code.
    fn focus_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.explorer.focus_handle(cx).contains_focused(window, cx) {
            self.focus_editor(window, cx);
        } else {
            let explorer = self.explorer.clone();
            self.reveal(explorer, self.explorer_at, window, cx);
        }
    }

    /// ctrl-b: show or hide the file list wherever it lives.
    fn toggle_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.explorer_at;
        if at == DockPlacement::Center {
            return self.focus_explorer(window, cx);
        }
        let had_focus = self.explorer.focus_handle(cx).contains_focused(window, cx);
        self.dock.update(cx, |d, cx| d.toggle_dock(at, window, cx));
        if had_focus {
            self.focus_editor(window, cx);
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
                this.toggle_terminal(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleExplorer, window, cx| {
                this.toggle_explorer(window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusEditor, window, cx| this.focus_editor(window, cx)))
            .on_action(cx.listener(|this, _: &FocusExplorer, window, cx| {
                this.focus_explorer(window, cx)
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

    fn focused(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> &'static str {
        cx.update(|window, cx| {
            let w = workspace.read(cx);
            if w.terminal.focus_handle(cx).contains_focused(window, cx) {
                "terminal"
            } else if w.explorer.focus_handle(cx).contains_focused(window, cx) {
                "explorer"
            } else if w.editor.focus_handle(cx).contains_focused(window, cx) {
                "editor"
            } else {
                "nothing"
            }
        })
    }

    fn region_is_open(workspace: &Entity<Workspace>, placement: DockPlacement, cx: &mut VisualTestContext) -> bool {
        cx.update(|_, cx| workspace.read(cx).dock.read(cx).is_dock_open(placement))
    }

    #[gpui_kit::test]
    fn backtick_focuses_the_terminal_then_hides_it(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        assert_eq!(focused(&workspace, cx), "editor");

        cx.simulate_keystrokes("ctrl-`");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "terminal");
        assert!(region_is_open(&workspace, DockPlacement::Bottom, cx));

        cx.simulate_keystrokes("ctrl-`");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "editor");
        assert!(!region_is_open(&workspace, DockPlacement::Bottom, cx));

        cx.simulate_keystrokes("ctrl-`");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "terminal", "a hidden terminal comes back focused");
        assert!(region_is_open(&workspace, DockPlacement::Bottom, cx));
    }

    #[gpui_kit::test]
    fn ctrl_1_and_ctrl_shift_e_move_the_focus(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-shift-e");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "explorer");

        cx.simulate_keystrokes("ctrl-1");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "editor");

        cx.simulate_keystrokes("ctrl-`");
        cx.simulate_keystrokes("ctrl-1");
        cx.run_until_parked();
        assert_eq!(focused(&workspace, cx), "editor");
    }

    #[gpui_kit::test]
    fn the_terminal_shortcut_follows_a_moved_terminal(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-`");
        cx.simulate_keystrokes("ctrl-shift-right");
        cx.run_until_parked();
        assert!(region_is_open(&workspace, DockPlacement::Right, cx));

        cx.simulate_keystrokes("ctrl-`");
        cx.run_until_parked();
        assert!(!region_is_open(&workspace, DockPlacement::Right, cx), "ctrl-` hides it on the right");
        assert_eq!(focused(&workspace, cx), "editor");
    }
}
