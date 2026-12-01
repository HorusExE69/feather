//! Feather: a fast, minimalist and fully customizable code editor.
//!
//! An editor, a terminal and a file list in movable panels. The command
//! line (see cli.rs) takes a path, a preset (`--speed`) and `--bench`, which
//! measures the performance targets of docs/DESIGN.md.

mod assets;
mod cli;
mod config;
mod edit;
mod editor_panel;
mod explorer;
mod fuzzy;
mod palette;
mod perf;
mod session;
mod settings_page;
mod skin;
mod terminal;
mod workspace;

use gpui_kit::*;

fn main() {
    perf::mark_process_start();

    let presets = config::list_presets(&config::config_dir());
    let cli::Args { path, bench, preset } = match cli::parse(std::env::args().skip(1), &presets) {
        cli::Cli::Run(args) => args,
        cli::Cli::Exit { text, code } => {
            if code == 0 {
                println!("{text}");
            } else {
                eprintln!("{text}");
            }
            std::process::exit(code);
        }
    };

    // A folder's last session (not for a file opened alone, nor --bench).
    let (file, dir) = workspace::project_of(path.clone());
    let saved = if file.is_none() && !bench { dir.canonicalize().ok().and_then(|d| session::load(&d)) } else { None };

    // Without an asset source every icon (dock arrows, menus) is invisible.
    gpui_kit::application().with_assets(assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        // Before the settings load: they are read with the preset on top.
        cx.set_global(config::ActivePreset(preset));
        workspace::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let default = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        // Feather draws its own thin title bar (window buttons included) in place
        // of the system one.
        let mut options = gpui_kit::component::TitleBar::window_options();
        options.window_bounds = Some(saved_bounds(saved.as_ref(), cx).unwrap_or(WindowBounds::Windowed(default)));
        if let Some(titlebar) = options.titlebar.as_mut() {
            titlebar.title = Some("Feather".into());
        }
        // Lets the desktop match the window with feather.desktop and its icon.
        options.app_id = Some("feather".into());
        // Without this, the desktop keeps drawing its own title bar above ours.
        options.window_decorations = Some(WindowDecorations::Client);
        gpui_kit::open_window(options, cx, move |window, cx| {
            let workspace = cx.new(|cx| workspace::Workspace::new(path, bench, window, cx));
            if let Some(saved) = saved {
                workspace.update(cx, |w, cx| w.restore(saved, window, cx));
            }
            workspace
        })
        .expect("failed to open window");
    });
}

/// The window's saved size (and whether it was maximized), centered: the
/// desktop places windows its own way on Linux, so a saved position would
/// drift from one launch to the next. Never larger than the screen.
fn saved_bounds(saved: Option<&session::Session>, cx: &App) -> Option<WindowBounds> {
    let state = saved?.window?;
    if state.width < 200. || state.height < 150. {
        return None;
    }
    let screen = cx.primary_display().map(|d| d.bounds().size);
    let width = screen.map_or(state.width, |s| state.width.min(f32::from(s.width)));
    let height = screen.map_or(state.height, |s| state.height.min(f32::from(s.height)));
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    Some(if state.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) })
}
