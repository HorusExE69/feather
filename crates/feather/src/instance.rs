//! One Feather per config: `feather .` while Feather runs hands the folder
//! to the running one (its window for that folder comes to the front, or a
//! new window opens) and exits.
//!
//! They talk through a Unix socket in a private folder (the runtime folder,
//! else a temporary folder only the user can open). Its name comes from the
//! config folder and the preset: `feather --speed` and a Feather started
//! with another config each have their own. Not on Windows yet: there,
//! every launch opens its own Feather.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// What a launch asks the running Feather to open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Absolute: the running Feather has another current folder.
    pub path: PathBuf,
    /// `-n`: a new window, even when the folder already has one.
    #[serde(default)]
    pub new_window: bool,
    /// `--add`: into the last window, as one more folder.
    #[serde(default)]
    pub add: bool,
    /// Which executable sent it (see [`build_id`]).
    #[serde(default)]
    pub build: String,
}

/// This executable, as size and modification time: a new build copied over
/// (to /sgoinfre, say) is told from the Feather still running the old one.
pub fn build_id() -> String {
    std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .and_then(|exe| std::fs::metadata(exe))
        .map(|m| {
            let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            format!("{}-{time}", m.len())
        })
        .unwrap_or_default()
}

/// What became of a request.
#[derive(Debug, PartialEq)]
pub enum Forwarded {
    /// The running Feather took it.
    Yes,
    /// Nobody listens.
    No,
    /// A Feather runs, but another executable (an older build): this one
    /// starts by itself, so that the new code is what runs.
    OtherBuild,
}

/// The socket of this config and preset, in a folder only the user can
/// open; `None` where there is none (Windows).
pub fn socket_path(config_dir: &Path, preset: Option<&str>) -> Option<PathBuf> {
    if !cfg!(unix) {
        return None;
    }
    let base = match dirs::runtime_dir() {
        Some(dir) => dir.join("feather"),
        None => std::env::temp_dir().join(format!("feather-{}", user_id())),
    };
    let key = format!("{}\n{}", config_dir.display(), preset.unwrap_or(""));
    let name = format!("{:016x}.sock", crate::config::fingerprint(key.as_bytes()));
    Some(base.join(name))
}

#[cfg(unix)]
fn user_id() -> u32 {
    // SAFETY: getuid cannot fail and reads nothing of ours.
    unsafe { libc::getuid() }
}

#[cfg(not(unix))]
fn user_id() -> u32 {
    0
}

/// Hands `request` to the Feather listening on `socket`. True when it took
/// it: this launch then has nothing more to do.
#[cfg(unix)]
pub fn forward(socket: &Path, request: &Request) -> Forwarded {
    use std::{
        io::{BufRead as _, BufReader, Write as _},
        os::unix::net::UnixStream,
        time::Duration,
    };
    let Ok(mut stream) = UnixStream::connect(socket) else { return Forwarded::No };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let Ok(line) = serde_json::to_string(request) else { return Forwarded::No };
    if writeln!(stream, "{line}").is_err() {
        return Forwarded::No;
    }
    let mut reply = String::new();
    if BufReader::new(stream).read_line(&mut reply).is_err() {
        return Forwarded::No;
    }
    match reply.trim() {
        "ok" => Forwarded::Yes,
        "other-build" => Forwarded::OtherBuild,
        _ => Forwarded::No,
    }
}

#[cfg(not(unix))]
pub fn forward(_: &Path, _: &Request) -> Forwarded {
    Forwarded::No
}

/// Removes the socket when Feather exits.
pub struct Listening(PathBuf);

impl Drop for Listening {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Listens on `socket` and calls `on_request` (from a thread of its own)
/// for each request. `None` when another Feather got there first, or the
/// socket cannot be made: this one then simply runs alone.
/// `build`: this executable's id; a request from another build is turned
/// away (it starts by itself).
#[cfg(unix)]
pub fn listen(socket: &Path, build: String, on_request: impl Fn(Request) + Send + 'static) -> Option<Listening> {
    use std::{
        io::{BufRead as _, BufReader, Write as _},
        os::unix::{fs::PermissionsExt as _, net::UnixListener},
    };
    let dir = socket.parent()?;
    std::fs::create_dir_all(dir).ok()?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).ok()?;
    // Left by a Feather that crashed: nobody answers on it any more.
    if socket.exists() && std::os::unix::net::UnixStream::connect(socket).is_err() {
        let _ = std::fs::remove_file(socket);
    }
    let listener = UnixListener::bind(socket).ok()?;
    std::thread::Builder::new()
        .name("feather-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let Ok(request) = serde_json::from_str::<Request>(line.trim()) else { continue };
                if !request.build.is_empty() && !build.is_empty() && request.build != build {
                    let _ = writeln!(&stream, "other-build");
                    continue;
                }
                let _ = writeln!(&stream, "ok");
                on_request(request);
            }
        })
        .ok()?;
    Some(Listening(socket.to_path_buf()))
}

#[cfg(not(unix))]
pub fn listen(_: &Path, _: String, _: impl Fn(Request) + Send + 'static) -> Option<Listening> {
    None
}

/// The window to show a request in, among the open projects (canonical
/// folders): for a folder, its own window; for a file, the window of the
/// deepest project holding it. `None`: a new window.
pub fn pick_window<T: Copy>(windows: &[(T, PathBuf)], file: Option<&Path>, dir: &Path) -> Option<T> {
    match file {
        None => windows.iter().find(|(_, project)| project == dir).map(|(w, _)| *w),
        Some(file) => windows
            .iter()
            .filter(|(_, project)| file.starts_with(project))
            .max_by_key(|(_, project)| project.components().count())
            .map(|(w, _)| *w),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn a_second_launch_hands_its_path_to_the_first() {
        let dir = std::env::temp_dir().join(format!("feather-test-instance-{}", std::process::id()));
        let socket = dir.join("test.sock");
        let request = Request { path: "/home/me/libft".into(), new_window: false, add: false, build: "b1".into() };
        assert_eq!(forward(&socket, &request), Forwarded::No, "nobody listens yet");

        let (sent, received) = mpsc::channel();
        let listening = listen(&socket, "b1".into(), move |request| sent.send(request).unwrap()).unwrap();
        assert!(listen(&socket, "b1".into(), |_| {}).is_none(), "one listener per socket");
        assert_eq!(forward(&socket, &request), Forwarded::Yes);
        assert_eq!(received.recv_timeout(std::time::Duration::from_secs(2)).unwrap(), request);
        // A newer build is turned away: it runs its own code.
        let newer = Request { build: "b2".into(), ..request.clone() };
        assert_eq!(forward(&socket, &newer), Forwarded::OtherBuild);
        assert!(received.recv_timeout(std::time::Duration::from_millis(200)).is_err(), "not opened by the old one");

        // Gone with the first Feather; a socket left by a crash is replaced.
        drop(listening);
        assert!(!socket.exists());
        std::fs::write(&socket, "").unwrap();
        let again = listen(&socket, String::new(), |_| {});
        assert!(again.is_some(), "a dead socket is taken over");
        drop(again);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_request_from_an_older_feather_still_reads() {
        let request: Request = serde_json::from_str(r#"{"path":"/home/me/libft"}"#).unwrap();
        assert!(!request.new_window && !request.add && request.build.is_empty());
    }

    #[test]
    fn a_request_goes_to_its_project_window() {
        let windows = [(1, PathBuf::from("/home/me/libft")), (2, PathBuf::from("/home/me/libft/tests"))];
        assert_eq!(pick_window(&windows, None, Path::new("/home/me/libft")), Some(1));
        assert_eq!(pick_window(&windows, None, Path::new("/home/me/other")), None);
        assert_eq!(pick_window(&windows, Some(Path::new("/home/me/libft/ft_strlen.c")), Path::new("/home/me/libft")), Some(1));
        assert_eq!(pick_window(&windows, Some(Path::new("/home/me/libft/tests/t.c")), Path::new("/x")), Some(2), "deepest");
        assert_eq!(pick_window(&windows, Some(Path::new("/tmp/a.c")), Path::new("/tmp")), None);
    }

    #[test]
    fn each_config_and_preset_has_its_own_socket() {
        let a = socket_path(Path::new("/home/me/.config/feather"), None).unwrap();
        let b = socket_path(Path::new("/home/me/.config/feather"), Some("speed")).unwrap();
        let c = socket_path(Path::new("/tmp/test-config"), None).unwrap();
        assert!(a != b && a != c && b != c);
        assert_eq!(a, socket_path(Path::new("/home/me/.config/feather"), None).unwrap());
    }
}
