//! The Git tab, beside the file list (ctrl-shift-g): the branch and how far
//! it is from its remote, the files staged and those changed, a message and
//! Commit, Push, Pull. Git runs off the interface's thread; nothing waits
//! for a password (a push that needs one says so).

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        ActiveTheme as _, ElementExt as _, Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelEvent},
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::i18n::{t, tf};

/// A file in `git status`: its path from the repository's top and its
/// letter (M changed, A added, D deleted, R renamed, U new and not added).
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub path: String,
    pub letter: char,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub top: PathBuf,
    pub branch: String,
    /// The remote branch followed, if any.
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: Vec<Entry>,
    pub changes: Vec<Entry>,
}

/// The repository holding `dir`, read now. `None` out of a repository.
pub fn read(dir: &Path) -> Option<Status> {
    let top = crate::sync::git(dir, &["rev-parse", "--show-toplevel"]).ok()?;
    let top = PathBuf::from(top);
    // -b first: the trimmed output then starts with "##", never with a
    // status column's space.
    let out = crate::sync::git(&top, &["status", "--porcelain=v1", "-z", "-b", "--untracked-files=all"]).ok()?;
    let mut status = parse(&out);
    status.top = top;
    Some(status)
}

/// `git status --porcelain=v1 -z -b`.
pub fn parse(out: &str) -> Status {
    let mut status = Status::default();
    let mut entries = out.split('\0');
    while let Some(entry) = entries.next() {
        if let Some(head) = entry.strip_prefix("## ") {
            read_branch(head, &mut status);
            continue;
        }
        if entry.len() < 4 {
            continue;
        }
        let (code, path) = entry.split_at(3);
        let code: Vec<char> = code.chars().collect();
        if matches!(code[0], 'R' | 'C') {
            entries.next(); // the old name
        }
        let path = path.to_string();
        match (code[0], code[1]) {
            ('?', '?') => status.changes.push(Entry { path, letter: 'U' }),
            ('!', '!') => {}
            (x, y) => {
                if x != ' ' {
                    status.staged.push(Entry { path: path.clone(), letter: x });
                }
                if y != ' ' {
                    status.changes.push(Entry { path, letter: y });
                }
            }
        }
    }
    status
}

/// "main...origin/main [ahead 1, behind 2]", "No commits yet on main",
/// "HEAD (no branch)".
fn read_branch(head: &str, status: &mut Status) {
    let (names, counts) = match head.split_once(" [") {
        Some((names, counts)) => (names, counts.trim_end_matches(']')),
        None => (head, ""),
    };
    let names = names.strip_prefix("No commits yet on ").unwrap_or(names);
    match names.split_once("...") {
        Some((branch, upstream)) => {
            status.branch = branch.to_string();
            status.upstream = Some(upstream.to_string());
        }
        None => status.branch = names.to_string(),
    }
    for part in counts.split(", ") {
        if let Some(n) = part.strip_prefix("ahead ") {
            status.ahead = n.parse().unwrap_or(0);
        } else if let Some(n) = part.strip_prefix("behind ") {
            status.behind = n.parse().unwrap_or(0);
        }
    }
}

pub enum GitEvent {
    Open(PathBuf),
    /// Something to say in the status bar.
    Notice(String),
}

pub struct GitPanel {
    focus_handle: FocusHandle,
    project: PathBuf,
    status: Option<Status>,
    message: Entity<InputState>,
    /// A git command running (its name), or a refresh.
    busy: Option<&'static str>,
    reading: bool,
    /// Empty the message at the next drawing (a commit went through).
    clear_message: bool,
    _enter: Subscription,
}

impl EventEmitter<GitEvent> for GitPanel {}

impl GitPanel {
    pub fn new(project: PathBuf, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let message = cx.new(|cx| InputState::new(window, cx).placeholder(t("Message du commit")));
            let enter = cx.subscribe_in(&message, window, |this: &mut Self, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.commit(window, cx);
                }
            });
            let mut this = Self {
                focus_handle: cx.focus_handle(),
                project,
                status: None,
                message,
                busy: None,
                reading: false,
                clear_message: false,
                _enter: enter,
            };
            this.refresh(cx);
            this
        })
    }

    #[cfg(test)]
    pub fn status(&self) -> Option<&Status> {
        self.status.as_ref()
    }

    #[cfg(test)]
    pub fn set_message(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.message.update(cx, |m, cx| m.set_value(text.to_string(), window, cx));
    }

    /// Reads the repository again (off the interface's thread).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            return;
        }
        self.reading = true;
        let dir = self.project.clone();
        let reading = cx.background_spawn(async move { read(&dir) });
        cx.spawn(async move |this, cx| {
            let status = reading.await;
            this.update(cx, |this: &mut Self, cx| {
                this.reading = false;
                if status != this.status {
                    this.status = status;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Runs git commands in the repository, one after the other (stopping
    /// at a failure), then reads it again; `done` gets the last result on
    /// the interface's thread.
    fn run(
        &mut self,
        name: &'static str,
        commands: Vec<Vec<String>>,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<String, String>, &mut Context<Self>) + 'static,
    ) {
        let Some(top) = self.status.as_ref().map(|s| s.top.clone()) else { return };
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(name);
        cx.notify();
        let running = cx.background_spawn(async move {
            let mut result = Ok(String::new());
            for args in &commands {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                result = crate::sync::git(&top, &args);
                if result.is_err() {
                    break;
                }
            }
            result
        });
        cx.spawn(async move |this, cx| {
            let result = running.await;
            this.update(cx, |this: &mut Self, cx| {
                this.busy = None;
                done(this, result, cx);
                this.refresh(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn report(&mut self, what: &str, result: Result<String, String>, cx: &mut Context<Self>) {
        match result {
            Ok(_) => cx.emit(GitEvent::Notice(what.to_string())),
            Err(e) => cx.emit(GitEvent::Notice(tf("git : {}", &[first_line(&e)]))),
        }
    }

    pub(crate) fn stage(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        let mut args = vec!["add".to_string()];
        match path {
            Some(path) => args.extend(["--".into(), path]),
            None => args.push("-A".into()),
        }
        self.run("add", vec![args], cx, |this, result, cx| {
            if result.is_err() {
                this.report("", result, cx);
            }
        });
    }

    pub(crate) fn unstage(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        let mut args = vec!["reset".to_string(), "-q".into()];
        if let Some(path) = path {
            args.extend(["--".into(), path]);
        }
        self.run("reset", vec![args], cx, |this, result, cx| {
            if result.is_err() {
                this.report("", result, cx);
            }
        });
    }

    /// Commits what is staged; with nothing staged, every change (like
    /// VSCode's smart commit).
    pub fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.message.read(cx).value().trim().to_string();
        let Some(status) = &self.status else { return };
        if message.is_empty() {
            cx.emit(GitEvent::Notice(t("Écris d'abord un message de commit").to_string()));
            return;
        }
        if status.staged.is_empty() && status.changes.is_empty() {
            cx.emit(GitEvent::Notice(t("Rien à commiter").to_string()));
            return;
        }
        let mut commands = Vec::new();
        // Nothing staged: every change, new files too.
        if status.staged.is_empty() {
            commands.push(vec!["add".to_string(), "-A".into()]);
        }
        commands.push(vec!["commit".to_string(), "-q".into(), "-m".into(), message]);
        self.run("commit", commands, cx, move |this, result, cx| {
            if result.is_ok() {
                this.clear_message = true;
            }
            this.report(t("Commit fait"), result, cx);
        });
        let _ = window;
    }

    fn push(&mut self, cx: &mut Context<Self>) {
        let Some(status) = &self.status else { return };
        let args: Vec<String> = if status.upstream.is_some() {
            vec!["push".into()]
        } else {
            // The first push of a branch: it follows origin's from now on.
            vec!["push".into(), "-u".into(), "origin".into(), "HEAD".into()]
        };
        self.run("push", vec![args], cx, |this, result, cx| this.report(t("Poussé"), result, cx));
    }

    fn pull(&mut self, cx: &mut Context<Self>) {
        self.run("pull", vec![vec!["pull".into(), "--ff-only".into()]], cx, |this, result, cx| {
            this.report(t("Récupéré"), result, cx)
        });
    }
}

fn first_line(text: &str) -> &str {
    text.lines().find(|l| !l.trim().is_empty()).unwrap_or(text).trim()
}

impl BasePanel for GitPanel {
    fn panel_name(&self) -> &'static str {
        "Git"
    }

    /// Hidden with its shortcut rather than closed.
    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for GitPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Git".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Git"
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for GitPanel {}

impl Focusable for GitPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl GitPanel {
    fn render_rows(&self, staged: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let (warning, success, danger, info) = (theme.warning, theme.success, theme.danger, theme.info);
        let Some(status) = &self.status else { return Vec::new() };
        let entries = if staged { &status.staged } else { &status.changes };
        entries
            .iter()
            .enumerate()
            .map(|(ix, entry)| {
                let color = match entry.letter {
                    'M' => warning,
                    'A' | 'U' => success,
                    'D' => danger,
                    _ => info,
                };
                let (folder, name) = match entry.path.rsplit_once('/') {
                    Some((folder, name)) => (folder.to_string(), name.to_string()),
                    None => (String::new(), entry.path.clone()),
                };
                let path = status.top.join(&entry.path);
                let relative = entry.path.clone();
                let id = if staged { ix * 2 } else { ix * 2 + 1 };
                div()
                    .id(("git-row", id))
                    .group("git-row")
                    .w_full()
                    .h(px(24.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(GitEvent::Open(path.clone()))))
                    .child(div().flex_none().w(px(12.)).text_color(color).text_xs().child(entry.letter.to_string()))
                    .child(div().flex_none().whitespace_nowrap().text_color(color).child(name))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_xs().text_color(muted).child(folder))
                    .child(
                        Button::new(("git-row-action", id))
                            .label(if staged { "−" } else { "+" })
                            .xsmall()
                            .ghost()
                            .tooltip(if staged { t("Retirer de l'index") } else { t("Ajouter à l'index (git add)") })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                if staged {
                                    this.unstage(Some(relative.clone()), cx);
                                } else {
                                    this.stage(Some(relative.clone()), cx);
                                }
                            })),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for GitPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.clear_message) {
            self.message.update(cx, |m, cx| m.set_value("", window, cx));
        }
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let (id, focus) = (cx.entity_id(), self.focus_handle.clone());
        let base = div()
            .size_full()
            .track_focus(&self.focus_handle)
            .on_prepaint(move |bounds, _, cx| crate::geometry::record(id, focus.clone(), bounds, cx))
            .flex()
            .flex_col()
            .text_sm();
        let Some(status) = self.status.clone() else {
            return base.child(
                div().p_3().text_color(muted).child(t("Ce dossier n'est pas un dépôt git.")),
            );
        };
        let busy = self.busy;
        let mut position = String::new();
        if status.ahead > 0 {
            position.push_str(&format!(" ↑{}", status.ahead));
        }
        if status.behind > 0 {
            position.push_str(&format!(" ↓{}", status.behind));
        }
        let header = div()
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(border)
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(format!("{}{position}", status.branch)))
            .child(
                Button::new("git-pull").label(t("Pull")).xsmall().ghost().disabled(busy.is_some()).tooltip(t("Récupérer (git pull --ff-only)"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pull(cx))),
            )
            .child(
                Button::new("git-push").label(t("Push")).xsmall().ghost().disabled(busy.is_some()).tooltip(t("Pousser (git push)"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.push(cx))),
            );
        let commit_label = if status.staged.is_empty() { t("Commit (tout)") } else { t("Commit") };
        let section = |title: String, action: Option<(&'static str, &'static str, bool)>, cx: &mut Context<Self>| {
            div()
                .px_2()
                .pt_2()
                .pb_1()
                .flex()
                .items_center()
                .child(div().flex_1().text_xs().text_color(muted).child(title))
                .when_some(action, |d, (id, label, staged)| {
                    d.child(Button::new(id).label(label).xsmall().ghost().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if staged {
                            this.unstage(None, cx);
                        } else {
                            this.stage(None, cx);
                        }
                    })))
                })
        };
        let staged_rows = self.render_rows(true, cx);
        let change_rows = self.render_rows(false, cx);
        base.child(header)
            .child(
                div()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(Input::new(&self.message).small())
                    .child(
                        Button::new("git-commit").label(commit_label).small().primary().w_full().disabled(busy.is_some())
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.commit(window, cx))),
                    )
                    .when_some(busy, |d, name| d.child(div().text_xs().text_color(muted).child(tf("git {}…", &[name])))),
            )
            .child(
                div()
                    .id("git-files")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(!status.staged.is_empty(), |d| {
                        d.child(section(tf("Indexés ({})", &[&status.staged.len().to_string()]), Some(("git-unstage-all", "−", true)), cx))
                            .children(staged_rows)
                    })
                    .child(section(
                        tf("Modifications ({})", &[&status.changes.len().to_string()]),
                        (!status.changes.is_empty()).then_some(("git-stage-all", "+", false)),
                        cx,
                    ))
                    .children(change_rows)
                    .when(status.staged.is_empty() && status.changes.is_empty(), |d| {
                        d.child(div().px_2().text_xs().text_color(muted).child(t("Rien de modifié depuis le dernier commit.")))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, parse};

    #[test]
    fn the_status_gives_the_branch_its_distance_and_the_files() {
        let out = "## main...origin/main [ahead 2, behind 1]\0M  staged.c\0 M changed.c\0MM both.c\0?? new.c\0R  new_name.c\0old_name.c\0";
        let status = parse(out);
        assert_eq!(status.branch, "main");
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!((status.ahead, status.behind), (2, 1));
        let e = |path: &str, letter| Entry { path: path.into(), letter };
        assert_eq!(status.staged, [e("staged.c", 'M'), e("both.c", 'M'), e("new_name.c", 'R')]);
        assert_eq!(status.changes, [e("changed.c", 'M'), e("both.c", 'M'), e("new.c", 'U')]);
        let fresh = parse("## No commits yet on main\0?? a.c\0");
        assert_eq!((fresh.branch.as_str(), fresh.upstream), ("main", None));
    }
}
