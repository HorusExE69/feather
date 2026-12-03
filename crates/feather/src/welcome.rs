//! The welcome screen: over the untitled editor shown when no file is open.
//! Open a file or a folder with the system's file chooser, find a file of
//! the project, reopen a recent project; or just start typing (a new file).

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    *,
};
use serde::Deserialize;

actions!(
    feather,
    [
        /// ctrl-o: one or more files, through the system's file chooser.
        OpenFileDialog,
        /// ctrl-k ctrl-o: a folder, in its own window.
        OpenFolderDialog,
        /// ctrl-n: a new untitled file.
        NewFile,
    ]
);

/// A recent project, from the welcome screen.
#[derive(Clone, PartialEq, Deserialize, Action)]
#[action(namespace = feather, no_json)]
pub struct OpenRecent {
    pub path: PathBuf,
}

/// The projects that have a saved session, most recent first, without
/// `exclude` and folders that are gone.
pub fn recent_projects(sessions: &Path, exclude: &Path, limit: usize) -> Vec<PathBuf> {
    #[derive(Deserialize)]
    struct Head {
        project: PathBuf,
    }
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(sessions)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let time = entry.metadata().and_then(|m| m.modified()).ok()?;
            let text = std::fs::read_to_string(entry.path()).ok()?;
            let head: Head = serde_json::from_str(&text).ok()?;
            Some((time, head.project))
        })
        .filter(|(_, project)| project != exclude && project.is_dir())
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().take(limit).map(|(_, p)| p).collect()
}

/// `~/…` for a path in the home folder.
pub fn short_path(path: &Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(&home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The screen itself. `project`: the window has a folder (ctrl-p searches
/// it); `recent`: projects to reopen.
pub fn render(project: bool, recent: &[PathBuf], cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (muted, fg) = (theme.muted_foreground, theme.foreground);
    use crate::i18n::t;
    let action_row = |id: &'static str, label: String, keys: &'static str, action: Box<dyn Action>| {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_6()
            .w(px(380.))
            .child(
                Button::new(id).label(label).ghost().small().on_click(move |_, window, cx| {
                    window.dispatch_action(action.boxed_clone(), cx);
                }),
            )
            .child(div().text_xs().text_color(muted).child(keys))
    };
    let mut column = div()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .child(div().text_3xl().text_color(fg).child("Feather"))
        .child(div().pb_4().text_sm().text_color(muted).child(t("Un éditeur de code rapide et minimaliste")))
        .child(action_row("welcome-open-file", t("Ouvrir un fichier…").to_string(), "ctrl-o", Box::new(OpenFileDialog)))
        .child(action_row("welcome-open-folder", t("Ouvrir un dossier…").to_string(), "ctrl-k ctrl-o", Box::new(OpenFolderDialog)));
    if project {
        column = column.child(action_row(
            "welcome-find",
            t("Chercher un fichier du projet").to_string(),
            "ctrl-p",
            Box::new(crate::workspace::OpenFileFinder),
        ));
    }
    column = column.child(action_row("welcome-new", t("Nouveau fichier").to_string(), "ctrl-n", Box::new(NewFile)));
    if !recent.is_empty() {
        column = column.child(div().pt_4().pb_1().text_sm().text_color(muted).child(t("Récents")));
        for (ix, path) in recent.iter().enumerate() {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let target = path.clone();
            column = column.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_6()
                    .w(px(380.))
                    .child(Button::new(("welcome-recent", ix)).label(name).ghost().small().on_click(
                        move |_, window, cx| {
                            window.dispatch_action(Box::new(OpenRecent { path: target.clone() }), cx);
                        },
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(short_path(path)),
                    ),
            );
        }
    }
    column = column.child(div().pt_6().text_xs().text_color(muted).child(t("Ou commence simplement à taper : c'est un nouveau fichier.")));
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        // Opaque: the empty file underneath (where typing goes) stays hidden.
        .bg(theme.background)
        .child(column)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::recent_projects;

    #[test]
    fn recent_projects_come_newest_first_without_the_current_one() {
        let dir = std::env::temp_dir().join(format!("feather-test-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sessions = dir.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let (a, b, gone) = (dir.join("a"), dir.join("b"), dir.join("gone"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        for (file, project) in [("1.json", &a), ("2.json", &gone), ("3.json", &b)] {
            std::fs::write(sessions.join(file), format!("{{\"project\": {:?}}}", project)).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::write(sessions.join("junk.json"), "not json").unwrap();
        assert_eq!(recent_projects(&sessions, &PathBuf::from("/nowhere"), 10), [b.clone(), a.clone()]);
        assert_eq!(recent_projects(&sessions, &b, 10), [a]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
