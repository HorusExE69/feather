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

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        // Feather draws its own thin title bar (window buttons included) in place
        // of the system one.
        let mut options = gpui_kit::component::TitleBar::window_options();
        options.window_bounds = Some(WindowBounds::Windowed(bounds));
        if let Some(titlebar) = options.titlebar.as_mut() {
            titlebar.title = Some("Feather".into());
        }
        // Lets the desktop match the window with feather.desktop and its icon.
        options.app_id = Some("feather".into());
        // Without this, the desktop keeps drawing its own title bar above ours.
        options.window_decorations = Some(WindowDecorations::Client);
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| workspace::Workspace::new(path, bench, window, cx))
        })
        .expect("failed to open window");
    });
}
