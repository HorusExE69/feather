//! The file explorer: a tree of the project, loaded as folders are expanded.
//!
//! Mouse: a click on a folder expands or collapses it, a click on a file
//! opens it. Keyboard (when the explorer has focus), like VSCode: up/down
//! move the selection, right expands, left collapses or goes to the parent,
//! enter opens.

use crate::i18n::t;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
};

use crate::git_marks::FileState;
use gpui_kit::{
    component::{
        ActiveTheme as _, ElementExt as _, Icon, IconName,
        dock::{BasePanel, Panel, PanelEvent},
    },
    prelude::FluentBuilder as _,
    *,
};

actions!(explorer, [SelectPrevious, SelectNext, Expand, Collapse, Open, RemoveFromWorkspace]);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", SelectPrevious, Some("Explorer")),
        KeyBinding::new("down", SelectNext, Some("Explorer")),
        KeyBinding::new("right", Expand, Some("Explorer")),
        KeyBinding::new("left", Collapse, Some("Explorer")),
        KeyBinding::new("enter", Open, Some("Explorer")),
        KeyBinding::new("delete", RemoveFromWorkspace, Some("Explorer")),
    ]);
}

/// Sent to the workspace when a file should open in the editor. `preview`:
/// a single click (in preview mode, a tab replaced by the next preview).
pub enum ExplorerEvent {
    OpenFile { path: PathBuf, preview: bool },
    /// A root left the list (the session keeps the list).
    RootsChanged,
}

struct Row {
    path: PathBuf,
    name: SharedString,
    depth: usize,
    is_dir: bool,
}

pub struct ExplorerPanel {
    focus_handle: FocusHandle,
    /// What it lists: one folder (its content), a file opened alone (just
    /// it), or several (feather --add): each one at the top, folders open.
    roots: Vec<PathBuf>,
    expanded: HashSet<PathBuf>,
    /// The order chosen by dragging rows.
    order: Order,
    rows: Vec<Row>,
    selected: usize,
    active_file: Option<PathBuf>,
    scroll: UniformListScrollHandle,
    /// Git: the files (and their folders) changed, new or not pushed.
    git: HashMap<PathBuf, FileState>,
}

const ROW_HEIGHT: f32 = 24.;
/// File type icons are Nerd Font glyphs (the same family as the code).
pub const ICON_FONT: &str = "JetBrainsMono Nerd Font";

/// The Nerd Font glyph and color for a file or folder; `None` means the
/// theme's muted color.
pub fn file_icon(name: &str, is_dir: bool, expanded: bool) -> (char, Option<u32>) {
    if is_dir {
        return (if expanded { '\u{e5fe}' } else { '\u{e5ff}' }, Some(0x6f9fd8));
    }
    if name == "Makefile" || name == "makefile" || name.ends_with(".mk") {
        return ('\u{e673}', Some(0x8a9aa8));
    }
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "c" => ('\u{e61e}', Some(0x599eff)),
        "h" => ('\u{f0fd}', Some(0xa074c4)),
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => ('\u{e61d}', Some(0xf34b7d)),
        "py" => ('\u{e73c}', Some(0xf5c542)),
        "rs" => ('\u{e7a8}', Some(0xdea584)),
        "md" => ('\u{e73e}', Some(0x519aba)),
        "sh" | "bash" | "zsh" => ('\u{e795}', Some(0x89e051)),
        "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" => ('\u{e615}', Some(0x9da5b4)),
        "json" => ('\u{e60b}', Some(0xcbcb41)),
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" => ('\u{f1c5}', Some(0xa074c4)),
        "lock" => ('\u{f023}', Some(0x9da5b4)),
        _ => ('\u{f15b}', None),
    }
}
const INDENT: f32 = 12.;

/// Entries of a folder: folders first, then files, case-insensitive,
/// hidden files left out.
/// The order chosen by dragging, per folder: names first in this order,
/// the others after them in the usual order. Kept in the state folder
/// (`order.json`), never in the project.
#[derive(Default)]
pub struct Order {
    folders: HashMap<PathBuf, Vec<String>>,
    file: Option<PathBuf>,
}

impl Order {
    /// The saved order; in tests (no state folder), an empty one in memory.
    fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        let file = crate::session::state_dir().map(|d| d.join("order.json"));
        let folders = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self { folders, file }
    }

    fn of(&self, dir: &Path) -> Option<&[String]> {
        self.folders.get(dir).map(Vec::as_slice)
    }

    fn set(&mut self, dir: PathBuf, names: Vec<String>) {
        self.folders.insert(dir, names);
        if let Some(file) = &self.file {
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(text) = serde_json::to_string_pretty(&self.folders) {
                let _ = std::fs::write(file, text);
            }
        }
    }
}

/// `names` with `moved` put just before `before`.
fn move_before(names: &[String], moved: &str, before: &str) -> Vec<String> {
    let mut list: Vec<String> = names.iter().filter(|n| *n != moved).cloned().collect();
    let at = list.iter().position(|n| n == before).unwrap_or(list.len());
    list.insert(at, moved.to_string());
    list
}

/// A row being dragged to another place in the list.
#[derive(Clone)]
pub struct DraggedEntry {
    path: PathBuf,
    name: SharedString,
}

impl Render for DraggedEntry {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_sm()
            .child(self.name.clone())
    }
}

#[cfg(test)]
fn read_folder(dir: &Path) -> Vec<(PathBuf, bool)> {
    read_folder_in(dir, None)
}

impl ExplorerPanel {
    /// The names listed, in order (for tests).
    #[cfg(test)]
    pub(crate) fn listed(&self) -> Vec<String> {
        self.rows.iter().map(|r| r.name.to_string()).collect()
    }
}

/// A folder's entries: those of `order` first in that order, then the
/// others, folders first, by name.
fn read_folder_in(dir: &Path, order: Option<&[String]>) -> Vec<(PathBuf, bool)> {
    let mut entries: Vec<(PathBuf, bool)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                .map(|e| {
                    let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    (e.path(), is_dir)
                })
                .collect()
        })
        .unwrap_or_default();
    entries.sort_by_cached_key(|(path, is_dir)| {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        (!is_dir, name)
    });
    if let Some(order) = order {
        // Stable: the chosen ones first in their order, the rest as sorted.
        entries.sort_by_key(|(path, _)| {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            order.iter().position(|n| *n == name).unwrap_or(usize::MAX)
        });
    }
    entries
}

impl ExplorerPanel {
    pub fn new(root: PathBuf, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let mut this = Self {
                focus_handle: cx.focus_handle(),
                roots: vec![root],
                expanded: HashSet::new(),
                order: Order::load(),
                rows: Vec::new(),
                selected: 0,
                active_file: None,
                scroll: UniformListScrollHandle::new(),
                git: HashMap::new(),
            };
            this.rebuild();
            this
        })
    }

    fn rebuild(&mut self) {
        let selected_path = self.rows.get(self.selected).map(|r| r.path.clone());
        self.rows.clear();
        let roots = self.roots.clone();
        match roots.as_slice() {
            [folder] if folder.is_dir() => self.push_children(folder, 0),
            _ => {
                for root in roots {
                    let name = root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let is_dir = root.is_dir();
                    self.rows.push(Row { path: root.clone(), name: name.into(), depth: 0, is_dir });
                    if is_dir && self.expanded.contains(&root) {
                        self.push_children(&root, 1);
                    }
                }
            }
        }
        if let Some(path) = selected_path {
            if let Some(ix) = self.rows.iter().position(|r| r.path == path) {
                self.selected = ix;
            }
        }
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
    }

    fn push_children(&mut self, dir: &Path, depth: usize) {
        let entries = read_folder_in(dir, self.order.of(dir));
        for (path, is_dir) in entries {
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let expanded = is_dir && self.expanded.contains(&path);
            self.rows.push(Row { path: path.clone(), name: name.into(), depth, is_dir });
            if expanded {
                self.push_children(&path, depth + 1);
            }
        }
    }

    /// Drag and drop: `moved` goes just before `before`, in their folder
    /// (only within one folder: nothing moves on disk).
    pub fn drop_before(&mut self, moved: &Path, before: &Path, cx: &mut Context<Self>) {
        let (Some(dir), Some(name), Some(target)) = (moved.parent(), moved.file_name(), before.file_name()) else {
            return;
        };
        if before.parent() != Some(dir) || moved == before {
            return;
        }
        let names: Vec<String> = read_folder_in(dir, self.order.of(dir))
            .into_iter()
            .filter_map(|(p, _)| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        let list = move_before(&names, &name.to_string_lossy(), &target.to_string_lossy());
        self.order.set(dir.to_path_buf(), list);
        self.rebuild();
        cx.notify();
    }

    /// What it lists.
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Lists only this one file (a file opened alone).
    pub fn show_only(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        self.roots = vec![file];
        self.rebuild();
        cx.notify();
    }

    /// One more folder, at the top level and open (feather --add).
    /// The roots that can leave the list: all but the first (the project).
    pub fn removable_roots(&self) -> Vec<PathBuf> {
        self.roots.iter().skip(1).cloned().collect()
    }

    /// Takes `path` out of the list (nothing changes on disk). The project,
    /// the first root, stays; alone again, it lists its content.
    pub fn remove_root(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.roots.iter().position(|r| r == path).filter(|ix| *ix > 0) else { return false };
        self.roots.remove(ix);
        self.rebuild();
        cx.emit(ExplorerEvent::RootsChanged);
        cx.notify();
        true
    }

    pub fn add_root(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.roots.contains(&path) {
            return;
        }
        // The folder listed so far becomes a top-level entry, open.
        if let [only] = self.roots.as_slice() {
            if only.is_dir() {
                self.expanded.insert(only.clone());
            }
        }
        self.expanded.insert(path.clone());
        self.roots.push(path);
        self.rebuild();
        cx.notify();
    }

    /// Highlights the file shown in the editor, expanding its folders.
    pub fn set_active_file(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some(path) = &path {
            let mut dir = path.parent();
            while let Some(d) = dir {
                let inside = self.roots.iter().any(|r| d.starts_with(r));
                let top = self.roots.len() == 1 && self.roots[0] == d;
                if !inside || top {
                    break;
                }
                self.expanded.insert(d.to_path_buf());
                dir = d.parent();
            }
            self.rebuild();
            if let Some(ix) = self.rows.iter().position(|r| &r.path == path) {
                self.selected = ix;
                self.scroll.scroll_to_item(ix, ScrollStrategy::Center);
            }
        }
        self.active_file = path;
        cx.notify();
    }

    /// The repository's states (see [`crate::git_marks::repo_states`]).
    pub fn set_git_states(&mut self, states: HashMap<PathBuf, FileState>, cx: &mut Context<Self>) {
        if states != self.git {
            self.git = states;
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn git_state(&self, path: &Path) -> Option<FileState> {
        self.git.get(path).copied()
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.rows.len() {
            self.selected = ix;
            self.scroll.scroll_to_item(ix, ScrollStrategy::Center);
            cx.notify();
        }
    }

    /// A folder toggles, a file opens (for good, unless `preview`).
    fn activate(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.activate_as(ix, false, cx)
    }

    fn activate_as(&mut self, ix: usize, preview: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else { return };
        self.selected = ix;
        if row.is_dir {
            let path = row.path.clone();
            if !self.expanded.remove(&path) {
                self.expanded.insert(path);
            }
            self.rebuild();
        } else {
            cx.emit(ExplorerEvent::OpenFile { path: row.path.clone(), preview });
        }
        cx.notify();
    }

    fn expand(&mut self, _: &Expand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(self.selected) else { return };
        if !row.is_dir {
            return;
        }
        if self.expanded.contains(&row.path) {
            self.select(self.selected + 1, cx);
        } else {
            self.activate(self.selected, cx);
        }
    }

    fn collapse(&mut self, _: &Collapse, _: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(self.selected) else { return };
        if row.is_dir && self.expanded.contains(&row.path) {
            self.activate(self.selected, cx);
        } else if let Some(parent) = row.path.parent().map(Path::to_path_buf) {
            if let Some(ix) = self.rows.iter().position(|r| r.path == parent) {
                self.select(ix, cx);
            }
        }
    }

    fn render_row(&self, ix: usize, focused: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let row = &self.rows[ix];
        let is_selected = ix == self.selected;
        let is_active = self.active_file.as_ref() == Some(&row.path);
        let expanded = row.is_dir && self.expanded.contains(&row.path);
        let removable = row.depth == 0 && self.roots.iter().skip(1).any(|r| *r == row.path);
        let (muted, hover, active_bg, drop_line, fg) =
            (theme.muted_foreground, theme.list_hover, theme.list_active, theme.primary, theme.foreground);
        // Git, like VSCode: the name in the state's color, its letter at the
        // right end (a dot for a folder). M: changed, not committed; U: new,
        // not added; A: new, added, not committed; ↑: committed, not pushed.
        let git = self.git.get(&row.path).map(|state| match state {
            FileState::Modified => ("M", theme.warning),
            FileState::Untracked => ("U", theme.success),
            FileState::Added => ("A", theme.success),
            FileState::Unpushed => ("↑", theme.info),
        });
        let target = row.path.clone();
        let (glyph, color) = file_icon(&row.name, row.is_dir, expanded);
        let color = color.map(|c| Hsla::from(rgb(c))).unwrap_or(muted);
        // Folders get a chevron; files keep its place so names line up.
        let chevron = div().w(px(14.)).flex_none().children(row.is_dir.then(|| {
            let chevron = if expanded { IconName::ChevronDown } else { IconName::ChevronRight };
            Icon::new(chevron).size(px(14.)).text_color(muted)
        }));
        let icon = div()
            .w(px(16.))
            .flex_none()
            .flex()
            .justify_center()
            .font_family(ICON_FONT)
            .text_color(color)
            .child(SharedString::from(glyph.to_string()));

        div()
            .id(ix)
            .group("explorer-row")
            .w_full()
            .h(px(ROW_HEIGHT))
            .pl(px(8. + row.depth as f32 * INDENT))
            .pr_2()
            .flex()
            .items_center()
            .gap(px(4.))
            .whitespace_nowrap()
            .overflow_hidden()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            // The file shown in the editor: a clear background outlined in
            // the theme's main color with a bar on its left, its name in full
            // text color. Drawn under the row's content, a little in from the
            // right (the panel's edge covers its last pixels): nothing moves.
            .relative()
            .when(is_active, move |d| {
                d.text_color(fg).child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .right(px(4.))
                        .rounded(px(3.))
                        .bg(active_bg)
                        .border_1()
                        .border_color(drop_line.opacity(0.85))
                        .child(div().absolute().left_0().top_0().bottom_0().w(px(3.)).rounded_l(px(3.)).bg(drop_line)),
                )
            })
            .when(is_selected && focused, move |d| d.bg(active_bg))
            .child(chevron)
            .child(icon)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .when_some(git, |d, (_, color)| d.text_color(color))
                    .child(row.name.clone()),
            )
            .when_some(git, |d, (letter, color)| {
                let mark = if row.is_dir { "•" } else { letter };
                d.child(div().flex_none().pl_1().text_xs().text_color(color.opacity(0.9)).child(mark))
            })
            // An added root (feather --add): a × on hover takes it out of
            // the list (Delete too). The file stays on disk.
            .when(removable, |d| {
                let path = row.path.clone();
                d.child(
                    div()
                        .id(("remove-root", ix))
                        .flex_none()
                        .px_1()
                        .rounded_sm()
                        .text_color(muted)
                        .opacity(0.)
                        .group_hover("explorer-row", |s| s.opacity(1.))
                        .hover(move |s| s.bg(hover))
                        .child("×")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.remove_root(&path, cx);
                        })),
                )
            })
            // Drag a row onto another of its folder: it goes just before.
            .on_drag(DraggedEntry { path: row.path.clone(), name: row.name.clone() }, |drag, _, _, cx| {
                cx.new(|_| drag.clone())
            })
            .drag_over::<DraggedEntry>(move |style, _, _, _| style.border_t_2().border_color(drop_line))
            .on_drop(cx.listener(move |this, dragged: &DraggedEntry, _, cx| {
                this.drop_before(&dragged.path, &target, cx)
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus_handle.focus(window, cx);
                // A double click opens a file for good, a single one previews it.
                let clicks = match event {
                    ClickEvent::Mouse(e) => e.up.click_count,
                    _ => 1,
                };
                let is_dir = this.rows.get(ix).is_some_and(|r| r.is_dir);
                if clicks >= 2 && is_dir {
                    return; // the first click already toggled the folder
                }
                this.activate_as(ix, clicks < 2, cx);
            }))
    }
}

impl EventEmitter<ExplorerEvent> for ExplorerPanel {}

impl BasePanel for ExplorerPanel {
    fn panel_name(&self) -> &'static str {
        "Explorer"
    }

    /// Hidden with its shortcut rather than closed.
    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for ExplorerPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(t("Fichiers").into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        t("Fichiers")
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for ExplorerPanel {}

impl Focusable for ExplorerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ExplorerPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        div()
            .id("explorer")
            .track_focus(&self.focus_handle)
            .on_prepaint({
                let (id, focus) = (cx.entity_id(), self.focus_handle.clone());
                move |bounds, _, cx| crate::geometry::record(id, focus.clone(), bounds, cx)
            })
            .key_context("Explorer")
            .size_full()
            .py_1()
            .text_sm()
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| {
                this.select(this.selected.saturating_sub(1), cx)
            }))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.select(this.selected + 1, cx)))
            .on_action(cx.listener(Self::expand))
            .on_action(cx.listener(Self::collapse))
            .on_action(cx.listener(|this, _: &Open, _, cx| this.activate(this.selected, cx)))
            .on_action(cx.listener(|this, _: &RemoveFromWorkspace, _, cx| {
                if let Some(path) = this.rows.get(this.selected).filter(|r| r.depth == 0).map(|r| r.path.clone()) {
                    this.remove_root(&path, cx);
                }
            }))
            .child(
                uniform_list(
                    "explorer-rows",
                    self.rows.len(),
                    cx.processor(move |this, range: Range<usize>, _window, cx| {
                        range.map(|ix| this.render_row(ix, focused, cx)).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{move_before, read_folder, read_folder_in};

    #[test]
    fn a_chosen_order_comes_first_then_the_usual_one() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(move_before(&names(&["a", "b", "c", "d"]), "d", "b"), names(&["a", "d", "b", "c"]));
        assert_eq!(move_before(&names(&["a", "b", "c"]), "a", "c"), names(&["b", "a", "c"]));

        let dir = std::env::temp_dir().join(format!("feather-test-order-{}", std::process::id()));
        fs::create_dir_all(dir.join("src")).unwrap();
        for f in ["Makefile", "a.c", "z.c", "new.c"] {
            fs::write(dir.join(f), "").unwrap();
        }
        let order = names(&["z.c", "Makefile", "src", "a.c"]);
        let listed: Vec<String> = read_folder_in(&dir, Some(&order))
            .into_iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(listed, ["z.c", "Makefile", "src", "a.c", "new.c"], "a file never moved comes after");
    }

    #[test]
    fn icons_follow_the_file_type() {
        use super::file_icon;
        assert_eq!(file_icon("main.c", false, false).0, '\u{e61e}');
        assert_eq!(file_icon("libft.h", false, false).0, '\u{f0fd}');
        assert_eq!(file_icon("Makefile", false, false).0, '\u{e673}');
        assert_eq!(file_icon("a.PY", false, false).0, '\u{e73c}', "extensions ignore case");
        assert_eq!(file_icon("notes", false, false), ('\u{f15b}', None));
        assert_ne!(file_icon("src", true, true).0, file_icon("src", true, false).0);
    }

    #[test]
    fn folders_come_first_and_hidden_files_are_left_out() {
        let dir = std::env::temp_dir().join(format!("feather-test-read-folder-{}", std::process::id()));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("Makefile"), "").unwrap();
        fs::write(dir.join("a.c"), "").unwrap();
        fs::write(dir.join(".hidden"), "").unwrap();
        let names: Vec<String> = read_folder(&dir)
            .into_iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, ["src", "a.c", "Makefile"]);
    }
}
