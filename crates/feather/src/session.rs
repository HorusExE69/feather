//! A project's session: the open files, how the code areas are split, where
//! the terminal and the file list sit, the window's size. Saved by itself
//! while Feather runs, and restored when the same folder is opened again.
//!
//! It lives in the state folder (`~/.local/state/feather/sessions/` on
//! Linux), one file per project, not in the config: it is not a setting.

use std::path::{Path, PathBuf};

use gpui_kit::component::dock::DockPlacement;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Session {
    /// The project folder, canonical: checked on load.
    pub project: PathBuf,
    pub window: Option<WindowState>,
    /// The code areas, or nothing when no file was open.
    pub code: Option<Area>,
    /// The file that had the focus.
    pub active: Option<PathBuf>,
    pub terminal: Option<PanelPlace>,
    pub explorer: Option<PanelPlace>,
    /// Folders added to the window (feather --add).
    pub folders: Vec<PathBuf>,
}

/// The code areas: tabs, or areas side by side (`vertical`: one above the
/// other). `sizes` are the areas' widths or heights, when known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Area {
    Split {
        vertical: bool,
        children: Vec<Area>,
        #[serde(default)]
        sizes: Vec<f32>,
    },
    Tabs {
        files: Vec<OpenFile>,
        /// The tab shown.
        #[serde(default)]
        active: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenFile {
    pub path: PathBuf,
    /// The cursor's line, from 1.
    #[serde(default = "first_line")]
    pub line: usize,
}

fn first_line() -> usize {
    1
}

/// Where a panel (terminal, file list) is, whether its region is open, and
/// the region's size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelPlace {
    pub at: DockPlacement,
    pub open: bool,
    pub size: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl Area {
    /// The first file, left to right then top to bottom.
    pub fn first_file(&self) -> Option<&OpenFile> {
        match self {
            Area::Tabs { files, .. } => files.first(),
            Area::Split { children, .. } => children.first().and_then(Area::first_file),
        }
    }

    pub fn files(&self) -> Vec<&OpenFile> {
        match self {
            Area::Tabs { files, .. } => files.iter().collect(),
            Area::Split { children, .. } => children.iter().flat_map(Area::files).collect(),
        }
    }

    /// Without the files that are gone since: an area left empty goes, a
    /// split left with one area becomes that area.
    pub fn prune(self, exists: &impl Fn(&Path) -> bool) -> Option<Area> {
        match self {
            Area::Tabs { files, active } => {
                let shown = files.get(active).map(|f| f.path.clone());
                let files: Vec<OpenFile> = files.into_iter().filter(|f| exists(&f.path)).collect();
                let active = shown.and_then(|s| files.iter().position(|f| f.path == s)).unwrap_or(0);
                (!files.is_empty()).then_some(Area::Tabs { files, active })
            }
            Area::Split { vertical, children, sizes } => {
                let sized = sizes.len() == children.len();
                let mut kept = Vec::new();
                let mut kept_sizes = Vec::new();
                for (ix, child) in children.into_iter().enumerate() {
                    if let Some(child) = child.prune(exists) {
                        kept.push(child);
                        if sized {
                            kept_sizes.push(sizes[ix]);
                        }
                    }
                }
                match kept.len() {
                    0 => None,
                    1 => kept.pop(),
                    _ => Some(Area::Split { vertical, children: kept, sizes: kept_sizes }),
                }
            }
        }
    }

    /// The sizes of every split, in the order a walk of the tree meets them.
    pub fn split_sizes(&self) -> Vec<Vec<f32>> {
        let mut all = Vec::new();
        fn walk(area: &Area, all: &mut Vec<Vec<f32>>) {
            if let Area::Split { children, sizes, .. } = area {
                all.push(sizes.clone());
                for child in children {
                    walk(child, all);
                }
            }
        }
        walk(self, &mut all);
        all
    }
}

/// The state folder: `FEATHER_STATE_DIR`, else the system's (where it has
/// one), else the local data folder.
pub fn state_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FEATHER_STATE_DIR") {
        return Some(PathBuf::from(dir));
    }
    dirs::state_dir().or_else(dirs::data_local_dir).map(|d| d.join("feather"))
}

fn file_for(dir: &Path, project: &Path) -> PathBuf {
    let key = crate::config::fingerprint(project.as_os_str().as_encoded_bytes());
    dir.join("sessions").join(format!("{key:016x}.json"))
}

/// The saved session of `project` (a canonical path), if any.
pub fn load(project: &Path) -> Option<Session> {
    load_from(&state_dir()?, project)
}

pub fn load_from(dir: &Path, project: &Path) -> Option<Session> {
    let text = std::fs::read_to_string(file_for(dir, project)).ok()?;
    let session: Session = serde_json::from_str(&text).ok()?;
    (session.project == project).then_some(session)
}

/// Writes the session; false when the text is the same as `last`, which is
/// then left alone.
pub fn save(session: &Session, last: &mut String) -> std::io::Result<bool> {
    let Some(dir) = state_dir() else { return Ok(false) };
    save_to(&dir, session, last)
}

pub fn save_to(dir: &Path, session: &Session, last: &mut String) -> std::io::Result<bool> {
    let text = serde_json::to_string_pretty(session).map_err(std::io::Error::other)?;
    if text == *last {
        return Ok(false);
    }
    let file = file_for(dir, &session.project);
    std::fs::create_dir_all(file.parent().unwrap_or(dir))?;
    // Written next to it, then renamed: a crash never leaves half a file.
    let partial = file.with_extension("json.part");
    std::fs::write(&partial, &text)?;
    std::fs::rename(&partial, &file)?;
    *last = text;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, line: usize) -> OpenFile {
        OpenFile { path: path.into(), line }
    }

    fn tabs(files: &[&str], active: usize) -> Area {
        Area::Tabs { files: files.iter().map(|f| file(f, 1)).collect(), active }
    }

    #[test]
    fn files_gone_since_are_left_out() {
        let area = Area::Split {
            vertical: false,
            children: vec![tabs(&["a.c", "gone.c"], 1), Area::Split {
                vertical: true,
                children: vec![tabs(&["gone.h"], 0), tabs(&["b.c"], 0)],
                sizes: vec![100., 200.],
            }],
            sizes: vec![300., 400.],
        };
        let exists = |p: &Path| !p.to_string_lossy().starts_with("gone");
        let pruned = area.prune(&exists).unwrap();
        // The emptied area went, its split became the one area left, and the
        // shown tab fell back to the first.
        assert_eq!(
            pruned,
            Area::Split { vertical: false, children: vec![tabs(&["a.c"], 0), tabs(&["b.c"], 0)], sizes: vec![300., 400.] }
        );
        assert_eq!(pruned.first_file().unwrap().path, Path::new("a.c"));
        assert_eq!(pruned.split_sizes(), vec![vec![300., 400.]]);
        assert_eq!(tabs(&["gone.c"], 0).prune(&exists), None);
    }

    #[test]
    fn a_session_is_saved_once_per_change_and_read_back() {
        let dir = std::env::temp_dir().join(format!("feather-test-session-{}", std::process::id()));
        let session = Session {
            project: "/home/me/libft".into(),
            window: Some(WindowState { x: 10., y: 20., width: 1200., height: 700., maximized: false }),
            code: Some(Area::Tabs { files: vec![file("/home/me/libft/ft_strlen.c", 12)], active: 0 }),
            active: Some("/home/me/libft/ft_strlen.c".into()),
            terminal: Some(PanelPlace { at: DockPlacement::Bottom, open: true, size: Some(240.) }),
            explorer: None,
            folders: vec!["/home/me/libft-tests".into()],
        };
        let mut last = String::new();
        assert!(save_to(&dir, &session, &mut last).unwrap());
        assert!(!save_to(&dir, &session, &mut last).unwrap(), "unchanged: not written again");
        assert_eq!(load_from(&dir, Path::new("/home/me/libft")), Some(session));
        assert_eq!(load_from(&dir, Path::new("/home/me/other")), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
