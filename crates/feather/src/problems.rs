//! Errors out of sight: an arrow at the top of the editor for each error
//! above the visible lines, at the bottom for those below. The further
//! right, the further away (on a log scale of the file's length, so near
//! errors spread out and a distance always lands at the same place).
//! Hovering an arrow shows the line, alt shows the message, a click goes
//! there. F8 / shift-F8 go to the next / previous error.

use crate::i18n::{t, tf};
use std::ops::Range;

use gpui_kit::{prelude::FluentBuilder as _, *};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// From 0.
    pub line: usize,
    pub column: usize,
    pub severity: Severity,
    pub message: SharedString,
}

/// One arrow: the problems that land at the same place, the one to show
/// (the most severe, then the nearest) first.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrow {
    /// Where along the bar, from 0 (next to the screen) to 1 (the file's end).
    pub place: f32,
    pub problems: Vec<Problem>,
}

/// Places along a bar that are one arrow.
const SLOTS: f32 = 48.;

/// The arrows above and below the `visible` lines of a file of `lines`.
pub fn arrows(problems: &[Problem], visible: Range<usize>, lines: usize) -> (Vec<Arrow>, Vec<Arrow>) {
    let scale = ((lines.max(2)) as f32).ln_1p();
    let mut above: Vec<(usize, &Problem)> = Vec::new();
    let mut below: Vec<(usize, &Problem)> = Vec::new();
    for problem in problems {
        if problem.line < visible.start {
            above.push((visible.start - problem.line, problem));
        } else if problem.line >= visible.end {
            below.push((problem.line + 1 - visible.end, problem));
        }
    }
    let group = |mut list: Vec<(usize, &Problem)>| -> Vec<Arrow> {
        list.sort_by_key(|(distance, p)| (*distance, p.severity));
        let mut arrows: Vec<(i32, Arrow)> = Vec::new();
        for (distance, problem) in list {
            let place = ((distance as f32).ln_1p() / scale).min(1.);
            let slot = (place * SLOTS).round() as i32;
            match arrows.iter_mut().find(|(s, _)| *s == slot) {
                Some((_, arrow)) => arrow.problems.push(problem.clone()),
                None => arrows.push((slot, Arrow { place, problems: vec![problem.clone()] })),
            }
        }
        // The one shown: the most severe; among equals, the nearest (the
        // list was sorted by distance, and the sort is stable).
        arrows
            .into_iter()
            .map(|(_, mut arrow)| {
                arrow.problems.sort_by_key(|p| p.severity);
                arrow
            })
            .collect()
    };
    (group(above), group(below))
}

/// The problem after (or before) the cursor, wrapping around.
pub fn next(problems: &[Problem], cursor: (usize, usize), forward: bool) -> Option<&Problem> {
    let mut sorted: Vec<&Problem> = problems.iter().collect();
    sorted.sort_by_key(|p| (p.line, p.column));
    if forward {
        sorted.iter().find(|p| (p.line, p.column) > cursor).or(sorted.first()).copied()
    } else {
        sorted.iter().rev().find(|p| (p.line, p.column) < cursor).or(sorted.last()).copied()
    }
}

/// What hovering an arrow shows: the line; with alt, the messages.
pub struct ArrowTip {
    pub line: usize,
    pub code: SharedString,
    pub messages: Vec<SharedString>,
}

impl Render for ArrowTip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::ActiveTheme as _;
        let details = window.modifiers().alt;
        // Follows alt while it is shown (only then).
        window.request_animation_frame();
        let theme = cx.theme();
        let (muted, border, popover, fg) = (theme.muted_foreground, theme.border, theme.popover, theme.popover_foreground);
        let font = cx.global::<crate::config::Settings>().editor.font_family.clone();
        let count = self.messages.len();
        div()
            .max_w(px(520.))
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(border)
            .bg(popover)
            .text_color(fg)
            .text_sm()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().text_color(muted).child(tf("Ligne {}", &[&(self.line + 1).to_string()])))
                    .child(div().overflow_hidden().whitespace_nowrap().font_family(font).child(self.code.clone())),
            )
            .map(|d| {
                if details {
                    d.children(self.messages.iter().map(|m| div().pt_1().child(m.clone())))
                } else {
                    let hint = if count > 1 { tf("{} problèmes ici · alt : détails · clic : y aller", &[&count.to_string()]) } else { t("alt : détails · clic : y aller").to_string() };
                    d.child(div().pt_1().text_xs().text_color(muted).child(hint))
                }
            })
    }
}

#[cfg(test)]
mod tests {
    // No glob import: gpui's `test` macro would shadow Rust's own #[test].
    use super::{Problem, Severity, arrows, next};

    fn problem(line: usize, severity: Severity) -> Problem {
        Problem { line, column: 0, severity, message: format!("at {line}").into() }
    }

    #[test]
    fn errors_out_of_sight_get_arrows_further_right_when_further_away() {
        let problems =
            [problem(2, Severity::Error), problem(40, Severity::Warning), problem(55, Severity::Error), problem(990, Severity::Error)];
        let (above, below) = arrows(&problems, 30..50, 1000);
        // Line 40 is visible: no arrow.
        assert_eq!(above.len(), 1);
        assert_eq!(above[0].problems[0].line, 2);
        assert_eq!(below.iter().map(|a| a.problems[0].line).collect::<Vec<_>>(), [55, 990]);
        assert!(below[0].place < below[1].place, "nearer, further left");
        assert!(below[1].place > 0.9, "near the end of the file, near the right");
    }

    #[test]
    fn problems_at_one_place_share_an_arrow_showing_the_worst() {
        // Far away, a line apart is the same place on the bar.
        let problems = [problem(300, Severity::Warning), problem(300, Severity::Error), problem(301, Severity::Warning)];
        let (_, below) = arrows(&problems, 0..50, 1000);
        assert_eq!(below.len(), 1, "too close to tell apart: one arrow");
        assert_eq!(below[0].problems.len(), 3);
        assert_eq!(below[0].problems[0].severity, Severity::Error);
    }

    #[test]
    fn f8_goes_round_the_problems() {
        let problems = [problem(10, Severity::Error), problem(3, Severity::Warning), problem(20, Severity::Error)];
        assert_eq!(next(&problems, (5, 0), true).unwrap().line, 10);
        assert_eq!(next(&problems, (25, 0), true).unwrap().line, 3, "wraps to the first");
        assert_eq!(next(&problems, (10, 0), false).unwrap().line, 3);
        assert_eq!(next(&problems, (1, 0), false).unwrap().line, 20, "wraps to the last");
        assert!(next(&[], (0, 0), true).is_none());
    }
}
