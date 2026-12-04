//! Integrated terminal: alacritty_terminal emulates, Feather draws the grid.
//!
//! The PTY and the parser run on alacritty's own thread. It wakes the UI
//! through a channel, and each frame draws the visible grid as one styled
//! text line per row, merging cells that share a style into a single run.

use crate::i18n::t;
use std::{borrow::Cow, path::PathBuf, sync::Arc};

use alacritty_terminal::{
    event::{Event as TermEvent, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    sync::FairMutex,
    term::{Config, Term, TermMode, cell::Flags, color::Colors},
    tty,
    vte::ansi::{Color as AnsiColor, CursorShape, NamedColor, Rgb},
};
use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::{
    component::{
        ActiveTheme as _, ElementExt as _, Theme,
        dock::{BasePanel, Panel, PanelEvent},
    },
    *,
};

use crate::{config::Settings, perf};

const LINE_HEIGHT: f32 = 1.35;
const PADDING_X: f32 = 8.;

/// Forwards terminal events from alacritty's thread to the UI.
#[derive(Clone)]
struct Proxy(mpsc::UnboundedSender<TermEvent>);

impl EventListener for Proxy {
    fn send_event(&self, event: TermEvent) {
        let _ = self.0.unbounded_send(event);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct GridSize {
    cols: usize,
    rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

fn window_size(size: GridSize, cell: Size<Pixels>) -> WindowSize {
    WindowSize {
        num_lines: size.rows as u16,
        num_cols: size.cols as u16,
        cell_width: f32::from(cell.width) as u16,
        cell_height: f32::from(cell.height) as u16,
    }
}

fn measure_cell(family: &SharedString, font_size: f32, window: &mut Window) -> Size<Pixels> {
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font(family.clone()));
    let width = text_system
        .advance(font_id, px(font_size), 'm')
        .map(|a| a.width)
        .unwrap_or(px(font_size * 0.6));
    size(width, px((font_size * LINE_HEIGHT).round()))
}

/// The shell's process id and the terminal's master side: the terminal
/// tells which process group has it (the shell at its prompt, or a program
/// the shell started).
#[cfg(unix)]
struct ShellProcess {
    master: std::fs::File,
    pid: i32,
}

pub struct TerminalPanel {
    focus_handle: FocusHandle,
    term: Arc<FairMutex<Term<Proxy>>>,
    /// The shell's terminal thread; `None` in tests (see `spawn_shell`).
    pty: Option<EventLoopSender>,
    /// The shell runs in WSL (Windows paths must be converted for `cd`).
    wsl: bool,
    /// The shell's process, to tell it from a program it runs.
    #[cfg(unix)]
    shell: Option<ShellProcess>,
    /// What was sent to the shell, for the tests (which have none).
    #[cfg(test)]
    pub(crate) written: std::cell::RefCell<Vec<u8>>,
    size: GridSize,
    cell: Size<Pixels>,
    font_family: SharedString,
    font_size: f32,
    scroll_remainder: f32,
    title: SharedString,
    /// Forwards the terminal thread's events to the UI, owned by the panel.
    _events: Option<Task<()>>,
}

impl TerminalPanel {
    pub fn new(cwd: PathBuf, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let font_size = cx.global::<Settings>().terminal_font_size();
        let font_family: SharedString = cx.global::<Settings>().terminal.font_family.clone().into();
        let cell = measure_cell(&font_family, font_size, window);
        cx.new(|cx| {
            let size = GridSize { cols: 80, rows: 24 };
            let (tx, mut rx) = mpsc::unbounded();
            let proxy = Proxy(tx);
            let config = Config { scrolling_history: 10_000, ..Config::default() };
            let term = Arc::new(FairMutex::new(Term::new(config, &size, proxy.clone())));

            // Tests run without a shell. A real one writes whenever it likes,
            // so its thread could wake the UI task after a test has ended; the
            // test scheduler then drops that task off the UI thread and gpui
            // aborts (seen in CI, randomly).
            let spawn_shell = !cfg!(test);
            #[allow(unused_mut)]
            let mut wsl = false;
            #[cfg(unix)]
            let mut shell = None;
            let (sender, events) = if spawn_shell {
                let mut options = tty::Options::default();
                // On Windows, WSL rather than PowerShell when it is installed.
                #[cfg(windows)]
                if let Some(shell) = wsl_shell(&cwd) {
                    options.shell = Some(shell);
                    wsl = true;
                }
                options.working_directory = Some(cwd);
                // The shell without the Mesa settings Feather started with:
                // a program run from it (a MiniLibX window) logs as usual.
                #[cfg(unix)]
                if crate::DRIVERS_QUIETED.load(std::sync::atomic::Ordering::Relaxed) {
                    let user_shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
                    let mut args: Vec<String> = Vec::new();
                    for var in crate::QUIETED_DRIVER_VARS {
                        args.extend(["-u".to_string(), var.to_string()]);
                    }
                    args.push(user_shell);
                    options.shell = Some(tty::Shell::new("/usr/bin/env".into(), args));
                }
                options.env.insert("TERM".into(), "xterm-256color".into());
                options.env.insert("COLORTERM".into(), "truecolor".into());
                let pty = tty::new(&options, window_size(size, cell), 0)
                    .expect("failed to open a pseudo-terminal");
                #[cfg(unix)]
                {
                    shell = pty
                        .file()
                        .try_clone()
                        .ok()
                        .map(|master| ShellProcess { master, pid: pty.child().id() as i32 });
                }
                let event_loop = EventLoop::new(term.clone(), proxy, pty, false, false)
                    .expect("failed to start the terminal");
                let sender = event_loop.channel();
                event_loop.spawn();
                let events = cx.spawn(async move |this, cx| {
                    while let Some(event) = rx.next().await {
                        if this.update(cx, |t: &mut TerminalPanel, cx| t.on_term_event(event, cx)).is_err() {
                            break;
                        }
                    }
                });
                (Some(sender), Some(events))
            } else {
                let _ = (cwd, proxy);
                (None, None)
            };

            Self {
                focus_handle: cx.focus_handle(),
                term,
                pty: sender,
                wsl,
                #[cfg(unix)]
                shell,
                #[cfg(test)]
                written: Default::default(),
                size,
                cell,
                font_family,
                font_size,
                scroll_remainder: 0.,
                title: "Terminal".into(),
                _events: events,
            }
        })
    }

    /// Follows settings.toml's [terminal] font; the grid is resized on the
    /// next frame.
    pub fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = cx.global::<Settings>().terminal_font_size();
        let family: SharedString = cx.global::<Settings>().terminal.font_family.clone().into();
        if family != self.font_family || size != self.font_size {
            self.cell = measure_cell(&family, size, window);
            self.font_family = family;
            self.font_size = size;
            // Force a resize to the new cell size.
            self.size = GridSize { cols: 0, rows: 0 };
            cx.notify();
        }
    }

    /// Moves the shell to `dir`: clears the line being typed, then `cd`.
    /// Only when the shell is at its prompt: typed into vim, make or a
    /// Python prompt, the command would do something else entirely. Returns
    /// whether it was typed.
    pub fn cd(&mut self, dir: &std::path::Path, cx: &mut Context<Self>) -> bool {
        if !self.shell_at_prompt() {
            return false;
        }
        self.term.lock().scroll_display(Scroll::Bottom);
        self.write(cd_command(dir, self.wsl).into_bytes());
        cx.notify();
        true
    }

    /// Runs `bytes` through the terminal as if the shell had printed them.
    #[cfg(test)]
    pub(crate) fn feed(&self, bytes: &[u8]) {
        let mut parser: alacritty_terminal::vte::ansi::Processor = Default::default();
        parser.advance(&mut *self.term.lock(), bytes);
    }

    /// Whether what is typed reaches the shell itself rather than a program
    /// it runs (full screen like vim or less, or not like make or python).
    fn shell_at_prompt(&self) -> bool {
        if self.term.lock().mode().contains(TermMode::ALT_SCREEN) {
            return false;
        }
        #[cfg(unix)]
        if let Some(shell) = &self.shell {
            use std::os::fd::AsRawFd as _;
            // SAFETY: tcgetpgrp only reads which process group has the
            // terminal; the descriptor is ours (a duplicate) and open.
            let front = unsafe { libc::tcgetpgrp(shell.master.as_raw_fd()) };
            // -1: this system cannot say; better a cd than none at all.
            return front < 0 || front == shell.pid;
        }
        true
    }

    fn send(&self, message: Msg) {
        if let Some(pty) = &self.pty {
            let _ = pty.send(message);
        }
    }

    fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        #[cfg(test)]
        self.written.borrow_mut().extend_from_slice(&bytes);
        self.send(Msg::Input(bytes));
    }

    fn on_term_event(&mut self, event: TermEvent, cx: &mut Context<Self>) {
        match event {
            TermEvent::Wakeup => cx.notify(),
            TermEvent::PtyWrite(text) => self.write(text.into_bytes()),
            // The shell's own title (user@host:path | size | tty) is too long
            // for a tab: the tab stays "Terminal".
            TermEvent::Title(_) | TermEvent::ResetTitle => {}
            TermEvent::TextAreaSizeRequest(reply) => {
                let answer = reply(window_size(self.size, self.cell));
                self.write(answer.into_bytes());
            }
            TermEvent::ClipboardStore(_, text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            TermEvent::ClipboardLoad(_, reply) => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.write(reply(&text).into_bytes());
                }
            }
            TermEvent::ChildExit(_) | TermEvent::Exit => {
                self.title = t("Terminal (terminé)").into();
                cx.notify();
            }
            _ => {}
        }
    }

    fn resize_to(&mut self, area: Size<Pixels>, cx: &mut Context<Self>) {
        let width = f32::from(area.width) - 2. * PADDING_X;
        let cols = (width / f32::from(self.cell.width)).floor().max(2.) as usize;
        let rows = (f32::from(area.height) / f32::from(self.cell.height)).floor().max(1.) as usize;
        let size = GridSize { cols, rows };
        if size != self.size {
            self.size = size;
            self.term.lock().resize(size);
            self.send(Msg::Resize(window_size(size, self.cell)));
            cx.notify();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let m = &keystroke.modifiers;
        if m.control && m.shift && keystroke.key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                self.write(text.into_bytes());
            }
            cx.stop_propagation();
            return;
        }
        let mode = *self.term.lock().mode();
        if let Some(bytes) = key_to_bytes(keystroke, mode) {
            self.term.lock().scroll_display(Scroll::Bottom);
            self.write(bytes);
            perf::edit_started();
            cx.stop_propagation();
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let dy = f32::from(event.delta.pixel_delta(self.cell.height).y);
        self.scroll_remainder += dy / f32::from(self.cell.height);
        let lines = self.scroll_remainder.trunc() as i32;
        if lines != 0 {
            self.scroll_remainder -= lines as f32;
            self.term.lock().scroll_display(Scroll::Delta(lines));
            cx.notify();
        }
    }

    /// One styled line per visible row.
    fn build_lines(&self, ansi: &AnsiColors, focused: bool) -> Vec<(SharedString, Vec<TextRun>)> {
        let term = self.term.lock();
        let content = term.renderable_content();
        let rows = self.size.rows;
        let offset = content.display_offset as i32;
        let cursor = content.cursor;
        let colors = content.colors;
        let base_font = font(self.font_family.clone());
        let mut lines: Vec<(String, Vec<TextRun>)> = vec![(String::new(), Vec::new()); rows];

        for indexed in content.display_iter {
            let row = indexed.point.line.0 + offset;
            if row < 0 || row as usize >= rows {
                continue;
            }
            let cell = indexed.cell;
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }

            let mut fg = ansi.color(cell.fg, colors);
            let mut bg = match cell.bg {
                AnsiColor::Named(NamedColor::Background) => None,
                color => Some(ansi.color(color, colors)),
            };
            if cell.flags.contains(Flags::INVERSE) {
                let old_bg = bg.unwrap_or(ansi.bg);
                bg = Some(fg);
                fg = old_bg;
            }
            if cell.flags.contains(Flags::DIM) {
                fg = fg.opacity(0.7);
            }
            if cursor.shape != CursorShape::Hidden && indexed.point == cursor.point {
                bg = Some(if focused { ansi.cursor } else { ansi.cursor.opacity(0.35) });
                if focused {
                    fg = ansi.bg;
                }
            }

            let (text, runs) = &mut lines[row as usize];
            let start = text.len();
            text.push(if cell.flags.contains(Flags::HIDDEN) { ' ' } else { cell.c });
            if let Some(extra) = cell.zerowidth() {
                text.extend(extra.iter());
            }
            let len = text.len() - start;

            let weight = if cell.flags.contains(Flags::BOLD) { FontWeight::BOLD } else { FontWeight::NORMAL };
            let style = if cell.flags.contains(Flags::ITALIC) { FontStyle::Italic } else { FontStyle::Normal };
            let underline = cell.flags.intersects(Flags::ALL_UNDERLINES).then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(fg),
                wavy: false,
            });

            if let Some(last) = runs.last_mut() {
                if last.color == fg
                    && last.background_color == bg
                    && last.font.weight == weight
                    && last.font.style == style
                    && last.underline == underline
                {
                    last.len += len;
                    continue;
                }
            }
            runs.push(TextRun {
                len,
                font: Font { weight, style, ..base_font.clone() },
                color: fg,
                background_color: bg,
                underline,
                strikethrough: None,
            });
        }

        lines.into_iter().map(|(t, r)| (t.into(), r)).collect()
    }
}

/// WSL's default distribution, started in `cwd` (WSL maps Windows paths),
/// or `None` when WSL is not installed.
#[cfg(windows)]
fn wsl_shell(cwd: &std::path::Path) -> Option<tty::Shell> {
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let wsl = std::path::Path::new(&system).join("System32").join("wsl.exe");
    wsl.exists().then(|| {
        tty::Shell::new(wsl.to_string_lossy().into_owned(), vec!["--cd".into(), cwd.display().to_string()])
    })
}

/// The keystrokes that move a shell to `dir`: ctrl-e then ctrl-u clear the
/// line being typed (ctrl-u alone keeps what is after the cursor in bash),
/// then a quoted `cd`, after a space so that shells set to (oh-my-zsh, bash
/// on Ubuntu) leave it out of the history. Under WSL, the Windows path goes
/// through `wslpath`.
fn cd_command(dir: &std::path::Path, wsl: bool) -> String {
    let quoted = format!("'{}'", dir.display().to_string().replace('\'', "'\\''"));
    if wsl {
        format!("\x05\x15 cd \"$(wslpath -u {quoted})\"\r")
    } else {
        format!("\x05\x15 cd {quoted}\r")
    }
}

impl Drop for TerminalPanel {
    /// Stops the terminal thread (and the shell) with the panel.
    fn drop(&mut self) {
        self.send(Msg::Shutdown);
    }
}

/// Bytes a key press sends to the shell, in xterm conventions.
fn key_to_bytes(k: &Keystroke, mode: TermMode) -> Option<Cow<'static, [u8]>> {
    let m = &k.modifiers;
    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    let seq: &'static [u8] = match k.key.as_str() {
        "enter" => b"\r",
        "backspace" if m.alt => b"\x1b\x7f",
        "backspace" if m.control => b"\x08",
        "backspace" => b"\x7f",
        "tab" if m.shift => b"\x1b[Z",
        "tab" => b"\t",
        "escape" => b"\x1b",
        "up" if app_cursor => b"\x1bOA",
        "up" => b"\x1b[A",
        "down" if app_cursor => b"\x1bOB",
        "down" => b"\x1b[B",
        "right" if m.control => b"\x1b[1;5C",
        "right" if app_cursor => b"\x1bOC",
        "right" => b"\x1b[C",
        "left" if m.control => b"\x1b[1;5D",
        "left" if app_cursor => b"\x1bOD",
        "left" => b"\x1b[D",
        "home" if app_cursor => b"\x1bOH",
        "home" => b"\x1b[H",
        "end" if app_cursor => b"\x1bOF",
        "end" => b"\x1b[F",
        "delete" => b"\x1b[3~",
        "insert" => b"\x1b[2~",
        "pageup" => b"\x1b[5~",
        "pagedown" => b"\x1b[6~",
        _ => {
            if m.control && !m.alt && !m.platform {
                let mut chars = k.key.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else { return None };
                let byte = match c {
                    'a'..='z' => c as u8 - b'a' + 1,
                    '@' | ' ' | '2' => 0,
                    '[' | '3' => 27,
                    '\\' | '4' => 28,
                    ']' | '5' => 29,
                    '^' | '6' => 30,
                    '_' | '7' | '/' => 31,
                    _ => return None,
                };
                return Some(Cow::Owned(vec![byte]));
            }
            let text = k.key_char.as_ref()?;
            let mut bytes = Vec::with_capacity(text.len() + 1);
            if m.alt {
                bytes.push(0x1b);
            }
            bytes.extend_from_slice(text.as_bytes());
            return Some(Cow::Owned(bytes));
        }
    };
    Some(Cow::Borrowed(seq))
}

/// ANSI colors, taken from the theme.
struct AnsiColors {
    fg: Hsla,
    bg: Hsla,
    cursor: Hsla,
    ansi: [Hsla; 16],
}

fn hex(v: u32) -> Hsla {
    rgb(v).into()
}

fn rgb_to_hsla(c: Rgb) -> Hsla {
    hex(((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32)
}

impl AnsiColors {
    /// The 16 ANSI colors from the theme's base colors (normal, then
    /// bright), so the terminal follows the theme. "Black" is the theme's
    /// muted color, to stay readable on a dark background.
    fn from_theme(t: &Theme) -> Self {
        let ansi = [
            t.muted, t.red, t.green, t.yellow, t.blue, t.magenta, t.cyan, t.foreground.opacity(0.85),
            t.muted_foreground, t.red_light, t.green_light, t.yellow_light, t.blue_light, t.magenta_light,
            t.cyan_light, t.foreground,
        ];
        // A see-through window ([ui] opacity): the window's background shows
        // through; painting it again here would stack it.
        let bg = if t.background.a < 1. { gpui_kit::transparent_black() } else { t.background };
        Self { fg: t.foreground, bg, cursor: t.caret, ansi }
    }

    fn color(&self, color: AnsiColor, colors: &Colors) -> Hsla {
        match color {
            AnsiColor::Spec(c) => rgb_to_hsla(c),
            AnsiColor::Named(name) => self.named(name, colors),
            AnsiColor::Indexed(i) => self.indexed(i, colors),
        }
    }

    fn named(&self, name: NamedColor, colors: &Colors) -> Hsla {
        if let Some(c) = colors[name] {
            return rgb_to_hsla(c);
        }
        let n = name as usize;
        match name {
            NamedColor::Foreground | NamedColor::BrightForeground => self.fg,
            NamedColor::Background => self.bg,
            NamedColor::Cursor => self.cursor,
            NamedColor::DimForeground => self.fg.opacity(0.7),
            _ if n < 16 => self.ansi[n],
            _ => {
                let dim = n.saturating_sub(NamedColor::DimBlack as usize).min(7);
                self.ansi[dim].opacity(0.7)
            }
        }
    }

    fn indexed(&self, i: u8, colors: &Colors) -> Hsla {
        if let Some(c) = colors[i as usize] {
            return rgb_to_hsla(c);
        }
        match i {
            0..=15 => self.ansi[i as usize],
            16..=231 => {
                let i = i - 16;
                let level = |x: u8| if x == 0 { 0 } else { x as u32 * 40 + 55 };
                hex((level(i / 36) << 16) | (level((i / 6) % 6) << 8) | level(i % 6))
            }
            _ => {
                let v = 8 + (i as u32 - 232) * 10;
                hex((v << 16) | (v << 8) | v)
            }
        }
    }
}

impl BasePanel for TerminalPanel {
    fn panel_name(&self) -> &'static str {
        "Terminal"
    }

    /// Hidden with its shortcut rather than closed.
    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for TerminalPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.title.clone())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.title.clone()
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for TerminalPanel {}

impl Focusable for TerminalPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TerminalPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = AnsiColors::from_theme(cx.theme());
        let (fg, bg) = (colors.fg, colors.bg);
        let focused = self.focus_handle.is_focused(window);
        let lines = self.build_lines(&colors, focused);
        let line_height = self.cell.height;
        let this = cx.entity().downgrade();
        let focus = self.focus_handle.clone();

        div()
            .id("terminal")
            .track_focus(&self.focus_handle)
            .key_context("Terminal")
            .size_full()
            .overflow_hidden()
            .px(px(PADDING_X))
            .bg(bg)
            .text_color(fg)
            .font_family(self.font_family.clone())
            .text_size(px(self.font_size))
            .line_height(line_height)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus_handle.focus(window, cx)),
            )
            .on_scroll(cx.listener(Self::on_scroll))
            .on_prepaint(move |bounds, _, cx| {
                crate::geometry::record(this.entity_id(), focus.clone(), bounds, cx);
                let area = bounds.size;
                cx.defer(move |cx| {
                    this.update(cx, |t, cx| t.resize_to(area, cx)).ok();
                });
            })
            .children(lines.into_iter().map(move |(text, runs)| {
                div()
                    .h(line_height)
                    .whitespace_nowrap()
                    .child(StyledText::new(text).with_runs(runs))
            }))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::cd_command;

    #[test]
    fn cd_quotes_the_folder() {
        assert_eq!(cd_command(Path::new("/home/me/my libft"), false), "\x05\x15 cd '/home/me/my libft'\r");
        assert_eq!(cd_command(Path::new("/tmp/it's"), false), "\x05\x15 cd '/tmp/it'\\''s'\r");
        assert_eq!(
            cd_command(Path::new("C:\\Users\\me"), true),
            "\x05\x15 cd \"$(wslpath -u 'C:\\Users\\me')\"\r"
        );
    }
}
