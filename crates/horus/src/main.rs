//! Horus: a fast, minimalist and fully customizable code editor.
//!
//! Step 1 prototype: an editor, a terminal and a file list in movable panels,
//! plus `--bench` to measure the performance targets of docs/DESIGN.md.

mod editor_panel;
mod explorer;
mod perf;
mod terminal;
mod workspace;

use std::path::PathBuf;

use gpui_kit::*;

fn main() {
    perf::mark_process_start();

    let mut path = None;
    let mut bench = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            // Lets CI check that the binary starts without a display.
            "--version" | "-V" => {
                println!("horus {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--bench" => bench = true,
            _ => path = Some(PathBuf::from(arg)),
        }
    }

    // Without the asset source every icon (dock arrows, menus) is invisible.
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        workspace::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("Horus".into()), ..Default::default() }),
            // Lets the desktop match the window with horus.desktop and its icon.
            app_id: Some("horus".into()),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| workspace::Workspace::new(path, bench, window, cx))
        })
        .expect("failed to open window");
    });
}
