//! Horus: a fast, minimalist and fully customizable code editor.
//!
//! Step 0: an empty window, enough to check that Horus builds and starts
//! on Linux, macOS and Windows.

use gpui_kit::{component::label::Label, *};

struct Horus;

impl Render for Horus {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(Label::new("Horus"))
    }
}

fn main() {
    // `horus --version` lets CI check that the binary starts without a display.
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("horus {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Horus))
            .expect("failed to open window");
    });
}
