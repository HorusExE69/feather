//! Feather: a fast, minimalist and fully customizable code editor.
//!
//! An editor, a terminal and a file list in movable panels. The command
//! line (see cli.rs) takes a path, a preset (`--speed`) and `--bench`, which
//! measures the performance targets of docs/DESIGN.md.

// On Windows, a window program: no console window opens beside Feather from
// the Start menu. From a terminal, main() attaches to that terminal's
// console, so --help and --version still print there.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod assets;
mod cli;
mod config;
mod edit;
mod editor_panel;
mod explorer;
mod extensions;
mod extensions_page;
mod fuzzy;
mod geometry;
mod git_marks;
mod git_panel;
mod instance;
mod lsp;
mod markdown_view;
mod palette;
mod pdf_text;
mod pdf_view;
mod perf;
mod problems;
mod search;
mod search_panel;
mod i18n;
mod session;
mod sync;
mod theme_creator;
mod welcome;
mod settings_page;
mod skin;
mod snippets;
mod terminal;
mod workspace;

use std::path::PathBuf;

use futures::StreamExt as _;
use gpui_kit::*;

/// Prints into the terminal Feather was started from, if any (see the
/// windows_subsystem line at the top).
#[cfg(windows)]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: no pointer is passed; it fails harmlessly without a parent
    // console (started from the Start menu).
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Mesa's logs, set to nothing at startup (see `quiet_gpu_drivers`): the
/// terminal's shell starts without them.
pub const QUIETED_DRIVER_VARS: [&str; 2] = ["MESA_LOG_FILE", "EGL_LOG_LEVEL"];
pub static DRIVERS_QUIETED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// On a machine with two GPUs, Mesa warns about the one it cannot drive
/// while the window looks for a GPU ("Driver does not support the 0x7d67
/// PCI ID", "failed to create dri2 screen"), and Feather then draws on the
/// other one: noise at every launch. Silenced unless the user set them.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn quiet_gpu_drivers() {
    if QUIETED_DRIVER_VARS.iter().any(|v| std::env::var_os(v).is_some()) {
        return;
    }
    // SAFETY: first thing in main, before any other thread exists.
    unsafe {
        std::env::set_var("MESA_LOG_FILE", "/dev/null");
        std::env::set_var("EGL_LOG_LEVEL", "fatal");
    }
    DRIVERS_QUIETED.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn main() {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    quiet_gpu_drivers();
    perf::mark_process_start();
    #[cfg(windows)]
    attach_parent_console();

    let config_dir = config::config_dir();
    let presets = config::list_presets(&config_dir);
    let cli::Args { path, bench, preset, new_window, add, install, check, dump_api } = match cli::parse(std::env::args().skip(1), &presets) {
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

    // feather --dump-api / --check PATH: in the terminal, then done.
    if dump_api {
        print!("{}", extensions::API_DEFINITIONS);
        return;
    }
    if let Some(path) = check {
        std::process::exit(check_from_terminal(&path));
    }

    // feather --install NAME: in the terminal, then done.
    if let Some(name) = install {
        std::process::exit(install_from_terminal(&name));
    }

    // Feather already runs with this config and preset: it opens the path
    // (its window comes to the front) and this launch is done.
    let socket = if bench { None } else { instance::socket_path(&config_dir, preset.as_deref()) };
    if let Some(socket) = &socket {
        let target = path.clone().unwrap_or_else(|| PathBuf::from("."));
        let request = instance::Request {
            path: std::path::absolute(&target).unwrap_or(target),
            new_window,
            add,
            build: instance::build_id(),
        };
        match instance::forward(socket, &request) {
            instance::Forwarded::Yes => return,
            instance::Forwarded::No => {}
            instance::Forwarded::OtherBuild => eprintln!(
                "feather : un Feather d'un autre exécutable (plus ancien ?) est ouvert ; celui-ci démarre à part. \
                 Ferme l'ancien pour que les prochains lancements le rejoignent."
            ),
        }
    }
    // Otherwise this one takes the next launches' requests.
    let (requests, mut incoming) = futures::channel::mpsc::unbounded::<instance::Request>();
    let _listening = socket.as_ref().and_then(|socket| {
        instance::listen(socket, instance::build_id(), move |request| {
            let _ = requests.unbounded_send(request);
        })
    });

    // Without an asset source every icon (dock arrows, menus) is invisible.
    gpui_kit::application().with_assets(assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        // Before the settings load: they are read with the preset on top.
        cx.set_global(config::ActivePreset(preset));
        workspace::init(cx);
        cx.set_global(OpenWindows(Vec::new()));
        // The welcome screen's folders: their own window, like `feather DIR`.
        cx.set_global(workspace::ProjectOpener(std::rc::Rc::new(|path, cx| {
            open_request(
                instance::Request { path, new_window: false, add: false, build: String::new() },
                cx,
            )
        })));
        // Config sync ([sync] repo): its messages go to every window.
        sync::start(
            |text, cx| {
                for (_, workspace) in cx.global::<OpenWindows>().0.clone() {
                    workspace.update(cx, |w, cx| w.show_notice(text.clone(), cx));
                }
            },
            cx,
        );
        cx.on_window_closed(|cx, closed| {
            cx.global_mut::<OpenWindows>().0.retain(|(window, _)| window.window_id() != closed);
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        // On quit, the socket goes (a crash leaves it: the next Feather
        // finds nobody answering on it and takes it over).
        let socket_file = socket.clone();
        cx.on_app_quit(move |_| {
            if let Some(socket) = &socket_file {
                let _ = std::fs::remove_file(socket);
            }
            async {}
        })
        .detach();

        open_project_window(path, bench, cx);
        cx.spawn(async move |cx| {
            while let Some(request) = incoming.next().await {
                cx.update(|cx| open_request(request, cx));
            }
        })
        .detach();
    });
}

/// Checks an extension (.lua, or its folder) or a theme (.toml).
fn check_from_terminal(path: &std::path::Path) -> i32 {
    let result = if path.extension().is_some_and(|x| x == "toml") {
        std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|text| config::parse_theme(&text))
            .map(|theme| format!("thème « {} » : OK", theme.name))
    } else {
        extensions::check_extension(path)
    };
    match result {
        Ok(report) => {
            println!("{report}");
            0
        }
        Err(e) => {
            eprintln!("{} : {e}", path.display());
            1
        }
    }
}

/// Installs a language server or tool where Feather looks for them.
fn install_from_terminal(name: &str) -> i32 {
    let names: Vec<&str> = lsp::servers::SERVERS.iter().map(|s| s.name).collect();
    let Some(spec) = lsp::servers::spec_by_name(name) else {
        eprintln!("feather : « {name} » inconnu ; au choix : {}", names.join(", "));
        return 2;
    };
    let Some(dir) = lsp::servers::servers_dir() else {
        eprintln!("feather : pas de dossier de données");
        return 1;
    };
    println!("Installation de {name} ({}) dans {}…", spec.size, dir.display());
    match lsp::install::install(&dir, spec) {
        Ok(installed) => {
            println!("{name} {} installé : {}", installed.version, installed.command.display());
            0
        }
        Err(e) => {
            eprintln!("feather : installation de {name} impossible : {e}");
            1
        }
    }
}

/// The open windows and their workspaces.
struct OpenWindows(Vec<(AnyWindowHandle, Entity<workspace::Workspace>)>);

impl Global for OpenWindows {}

/// Opens a window on a folder (with its last session) or a file.
fn open_project_window(path: Option<PathBuf>, bench: bool, cx: &mut App) {
    open_window_on(path, bench, true, cx)
}

/// Opens a window; `with_session`: restores the folder's session and keeps
/// it saved.
fn open_window_on(path: Option<PathBuf>, bench: bool, with_session: bool, cx: &mut App) {
    // A folder's last session (not for a file opened alone, nor --bench).
    let (file, dir) = workspace::project_of(path.clone());
    let saved = if file.is_none() && !bench && with_session {
        dir.canonicalize().ok().and_then(|d| session::load(&d))
    } else {
        None
    };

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
    // The green feather (tools/gen-icon.py), raw 64x64 RGBA.
    options.icon = image::RgbaImage::from_raw(64, 64, include_bytes!("../assets/icon/feather-64.rgba").to_vec())
        .map(std::sync::Arc::new);
    // [ui] opacity: a see-through window has to be made so (on X11, it
    // cannot become one later).
    if cx.global::<config::Settings>().ui.opacity.is_some_and(|o| o < 1.) {
        options.window_background = WindowBackgroundAppearance::Transparent;
    }
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        let workspace = cx.new(|cx| workspace::Workspace::new(path, bench, window, cx));
        if !with_session {
            workspace.update(cx, |w, _| w.forget_session());
        }
        if let Some(saved) = saved {
            workspace.update(cx, |w, cx| w.restore(saved, window, cx));
        }
        workspace
    });
    match opened {
        Ok(opened) => cx.global_mut::<OpenWindows>().0.push(opened),
        Err(e) => eprintln!("feather: could not open a window: {e}"),
    }
}

/// A later launch's path: shown in the window of its project, brought to
/// the front, or in a new window.
fn open_request(request: instance::Request, cx: &mut App) {
    let (file, dir) = workspace::project_of(Some(request.path.clone()));
    let dir = dir.canonicalize().unwrap_or(dir);
    let file = file.map(|f| f.canonicalize().unwrap_or(f));
    let windows = cx.global::<OpenWindows>().0.clone();
    let projects: Vec<(usize, PathBuf)> =
        windows.iter().enumerate().map(|(ix, (_, workspace))| (ix, workspace.read(cx).project_root())).collect();
    if request.add && request.path.exists() {
        // The window last in front gets the folder or the file.
        let last = windows.iter().max_by_key(|(_, workspace)| workspace.read(cx).last_active).cloned();
        if let Some((window, workspace)) = last {
            let _ = window.update(cx, |_, window, cx| {
                window.activate_window();
                workspace.update(cx, |w, cx| w.add_path(request.path.clone(), window, cx));
            });
            return;
        }
    }
    if request.new_window {
        // A second window on a folder already open starts empty and saves
        // no session: the first window's stays as it is.
        let taken = projects.iter().any(|(_, project)| *project == dir);
        open_window_on(Some(request.path), false, !taken, cx);
        return;
    }
    match instance::pick_window(&projects, file.as_deref(), &dir) {
        Some(ix) => {
            let (window, workspace) = windows[ix].clone();
            let _ = window.update(cx, |_, window, cx| {
                window.activate_window();
                if let Some(file) = file {
                    workspace.update(cx, |w, cx| w.open_file(file, window, cx));
                }
            });
        }
        None => open_project_window(Some(request.path), false, cx),
    }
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
