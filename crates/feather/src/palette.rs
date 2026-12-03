//! The palette, VSCode style, on gpui-kit's command palette:
//!
//! - ctrl-p: fuzzy search through the project's files;
//! - `>` first (or ctrl-shift-p): the commands, with their shortcuts;
//! - `:` first (or ctrl-g): go to a line.
//!
//! Confirming a command closes the palette, gives the focus back to where it
//! was, and only then dispatches the action, so editor commands (toggle
//! comment...) reach the editor.

use crate::i18n::{t, tf};
use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IndexPath,
        command::{Command, CommandItem, CommandState},
        kbd::Kbd,
    },
    *,
};

use crate::fuzzy;

/// What the palette asks the workspace to do.
pub enum PaletteEvent {
    OpenFile(PathBuf),
    GoToLine(usize),
    /// Dispatch this action once the focus is back where it was.
    Run(Box<dyn Action>),
    /// The answer to a question (see [`Palette::ask`]).
    Answer(String),
    Dismissed,
}

/// A command offered in the palette.
pub struct PaletteCommand {
    pub label: SharedString,
    pub action: Box<dyn Action>,
}

enum Mode {
    Files,
    Commands,
    Line,
    Ask,
}

/// A question: one of `options` (what is typed filters them), or what is
/// typed itself when `free` gives the label to offer it with ("{}" stands
/// for the text).
struct Question {
    options: Vec<String>,
    free: Option<&'static str>,
}

const MAX_RESULTS: usize = 60;
const MAX_FILES: usize = 20_000;
const SKIPPED_FOLDERS: &[&str] = &["target", "node_modules", "build", "dist", "__pycache__"];

pub(crate) struct FileEntry {
    pub(crate) path: PathBuf,
    pub(crate) relative: String,
    name_start: usize,
}

pub struct Palette {
    state: Entity<CommandState>,
    query: String,
    files: Vec<FileEntry>,
    commands: Vec<PaletteCommand>,
    /// The current results: indexes into `files` or `commands`.
    results: Vec<usize>,
    /// Replaces the file search's placeholder (e.g. "Ouvrir à côté").
    prompt: Option<&'static str>,
    question: Option<Question>,
    /// A question's answers for the current query: (answer, label).
    answers: Vec<(String, String)>,
}

/// Every file of the project, hidden files and build folders left out.
/// The files of the roots. With several, each path starts with its root's
/// name, so that two src/main.c can be told apart.
pub(crate) fn index_roots(roots: &[PathBuf]) -> Vec<FileEntry> {
    let several = roots.len() > 1;
    let mut files = Vec::new();
    for root in roots {
        let prefix = if several {
            root.file_name().map(|n| format!("{}/", n.to_string_lossy())).unwrap_or_default()
        } else {
            String::new()
        };
        if root.is_file() {
            let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            files.push(FileEntry { path: root.clone(), relative: name, name_start: 0 });
            continue;
        }
        for mut file in index_files(root) {
            file.relative.insert_str(0, &prefix);
            file.name_start += prefix.len();
            files.push(file);
        }
    }
    files
}

fn index_files(root: &Path) -> Vec<FileEntry> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if !SKIPPED_FOLDERS.contains(&name.as_str()) {
                    stack.push(path);
                }
            } else if let Ok(relative) = path.strip_prefix(root) {
                let relative = relative.to_string_lossy().into_owned();
                let name_start = relative.len() - name.len();
                files.push(FileEntry { path, relative, name_start });
                if files.len() >= MAX_FILES {
                    return files;
                }
            }
        }
    }
    files.sort_by(|a, b| a.relative.cmp(&b.relative));
    files
}

impl Palette {
    /// `query` starts the palette in a mode: "" for files, ">" for commands,
    /// ":" for go to line.
    /// `roots`: what the file list shows (folders, or a file opened alone).
    pub fn new(
        roots: &[PathBuf],
        commands: Vec<PaletteCommand>,
        query: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let files = index_roots(roots);
        cx.new(|cx| {
            let state = cx.new(|cx| CommandState::new(window, cx));
            if !query.is_empty() {
                state.update(cx, |s, cx| s.set_query(query, window, cx));
            }
            let mut this = Self {
                state,
                query: query.to_string(),
                files,
                commands,
                results: Vec::new(),
                prompt: None,
                question: None,
                answers: Vec::new(),
            };
            this.refresh();
            this
        })
    }

    /// A palette that asks: pick one of `options`, or with `free`, type an
    /// answer of your own.
    pub fn ask(
        prompt: &'static str,
        options: Vec<String>,
        free: Option<&'static str>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let state = cx.new(|cx| CommandState::new(window, cx));
            let mut this = Self {
                state,
                query: String::new(),
                files: Vec::new(),
                commands: Vec::new(),
                results: Vec::new(),
                prompt: Some(prompt),
                question: Some(Question { options, free }),
                answers: Vec::new(),
            };
            this.refresh();
            this
        })
    }

    pub fn set_prompt(&mut self, prompt: &'static str, cx: &mut Context<Self>) {
        self.prompt = Some(prompt);
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.state.update(cx, |s, cx| s.focus(window, cx));
    }

    /// The highlighted result's row.
    #[cfg(test)]
    pub(crate) fn selected(&self, cx: &App) -> Option<usize> {
        self.state.read(cx).selected_index().map(|ix| ix.row)
    }

    fn mode(&self) -> Mode {
        if self.question.is_some() {
            Mode::Ask
        } else if self.query.starts_with('>') {
            Mode::Commands
        } else if self.query.starts_with(':') {
            Mode::Line
        } else {
            Mode::Files
        }
    }

    /// Recomputes the results for the current query, best first.
    fn refresh(&mut self) {
        let mut scored: Vec<(i64, usize)> = match self.mode() {
            Mode::Files => {
                let query = self.query.trim();
                self.files
                    .iter()
                    .enumerate()
                    .filter_map(|(i, f)| fuzzy::score(query, &f.relative, f.name_start).map(|(s, _)| (s, i)))
                    .collect()
            }
            Mode::Commands => {
                let query = self.query[1..].trim();
                self.commands
                    .iter()
                    .enumerate()
                    .filter_map(|(i, c)| fuzzy::score(query, &c.label, 0).map(|(s, _)| (s, i)))
                    .collect()
            }
            Mode::Line => vec![(0, 0)],
            Mode::Ask => {
                let Some(question) = &self.question else { return };
                let query = self.query.trim();
                let mut scored: Vec<(i64, usize)> = question
                    .options
                    .iter()
                    .enumerate()
                    .filter_map(|(i, o)| fuzzy::score(query, o, 0).map(|(s, _)| (s, i)))
                    .collect();
                scored.sort_by(|a, b| b.0.cmp(&a.0));
                self.answers = scored.into_iter().map(|(_, i)| (question.options[i].clone(), question.options[i].clone())).collect();
                if let Some(label) = question.free {
                    if !query.is_empty() && !question.options.iter().any(|o| o == query) {
                        self.answers.insert(0, (query.to_string(), label.replace("{}", query)));
                    }
                }
                Vec::new()
            }
        };
        // Stable sort: equal scores keep the alphabetical (or listed) order.
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        self.results = scored.into_iter().take(MAX_RESULTS).map(|(_, i)| i).collect();
    }

    fn line_number(&self) -> Option<usize> {
        self.query[1..].trim().parse::<usize>().ok().filter(|&n| n > 0)
    }

    fn confirm(&mut self, index: usize, cx: &mut Context<Self>) {
        match self.mode() {
            Mode::Files => {
                if let Some(file) = self.results.get(index).and_then(|&i| self.files.get(i)) {
                    cx.emit(PaletteEvent::OpenFile(file.path.clone()));
                }
            }
            Mode::Commands => {
                if let Some(command) = self.results.get(index).and_then(|&i| self.commands.get(i)) {
                    cx.emit(PaletteEvent::Run(command.action.boxed_clone()));
                }
            }
            Mode::Line => {
                if let Some(line) = self.line_number() {
                    cx.emit(PaletteEvent::GoToLine(line));
                }
            }
            Mode::Ask => {
                if let Some((answer, _)) = self.answers.get(index) {
                    cx.emit(PaletteEvent::Answer(answer.clone()));
                }
            }
        }
    }

    fn items(&self, window: &Window, cx: &App) -> Vec<CommandItem> {
        let muted = cx.theme().muted_foreground;
        match self.mode() {
            Mode::Files => self
                .results
                .iter()
                .map(|&i| {
                    let file = &self.files[i];
                    let name: SharedString = file.relative[file.name_start..].to_string().into();
                    let folder: SharedString = file.relative[..file.name_start].trim_end_matches('/').to_string().into();
                    CommandItem::new().label(file.relative.clone()).child(move |_, _| {
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(name.clone())
                            .child(div().text_xs().text_color(muted).child(folder.clone()))
                    })
                })
                .collect(),
            Mode::Commands => self
                .results
                .iter()
                .map(|&i| {
                    let command = &self.commands[i];
                    let label = command.label.clone();
                    let shortcut = shortcut_for(command.action.as_ref(), window);
                    CommandItem::new().label(command.label.clone()).child(move |_, _| {
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(label.clone())
                            .children(shortcut.clone())
                    })
                })
                .collect(),
            Mode::Ask => {
                if self.answers.is_empty() {
                    let hint = match self.question.as_ref().and_then(|q| q.free) {
                        Some(_) => t("Tape un nom"),
                        None => t("Aucun preset : crée-en un (« Créer un preset »)"),
                    };
                    return vec![CommandItem::new().label(hint).disabled(true)];
                }
                self.answers.iter().map(|(_, label)| CommandItem::new().label(label.clone())).collect()
            }
            Mode::Line => {
                let label = match self.line_number() {
                    Some(n) => tf("Aller à la ligne {}", &[&n.to_string()]),
                    None => t("Tape un numéro de ligne").into(),
                };
                vec![CommandItem::new().label(label)]
            }
        }
    }
}

/// The shortcut shown next to a command. The palette has the focus while it
/// looks, so bindings scoped to the editor (toggle comment, move line...)
/// are looked up in the editor's context too.
pub fn shortcut_for(action: &dyn Action, window: &Window) -> Option<Kbd> {
    Kbd::binding_for_action(action, None, window)
        .or_else(|| Kbd::binding_for_action(action, Some("EditorPanel"), window))
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let on_query = {
            let this = this.clone();
            move |query: &str, _: &mut Window, cx: &mut App| {
                let query = query.to_string();
                this.update(cx, |p, cx| {
                    p.query = query;
                    p.refresh();
                    cx.notify();
                })
                .ok();
            }
        };
        let on_confirm = {
            let this = this.clone();
            move |index: IndexPath, _: &mut Window, cx: &mut App| {
                this.update(cx, |p, cx| p.confirm(index.row, cx)).ok();
            }
        };
        let on_cancel = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |_, cx| cx.emit(PaletteEvent::Dismissed)).ok();
        };
        let placeholder = match self.mode() {
            Mode::Files => self.prompt.unwrap_or(t("Chercher un fichier  (> commandes, : ligne)")),
            Mode::Commands => t("Chercher une commande"),
            Mode::Line => t("Numéro de ligne"),
            Mode::Ask => self.prompt.unwrap_or(""),
        };
        Command::new(&self.state)
            .items(self.items(window, cx))
            .filterable(false)
            .placeholder(placeholder)
            .on_query(on_query)
            .on_confirm(on_confirm)
            .on_cancel(on_cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::index_files;

    #[test]
    fn indexing_skips_hidden_files_and_build_folders() {
        let dir = std::env::temp_dir().join(format!("feather-test-palette-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for path in ["src/main.c", "include/libft.h", "target/debug/x", ".git/HEAD", ".hidden"] {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let files: Vec<String> = index_files(&dir).into_iter().map(|f| f.relative).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(files, ["include/libft.h", "src/main.c"]);
    }
}
