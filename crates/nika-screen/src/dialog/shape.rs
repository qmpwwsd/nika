//! Which dialog the bottom of the screen shows (`shapeOf` of 0.x).

use crate::footer::{
    AskFooter, ModelDialog, ask_footer, ask_footer_rows, footer_end, is_plan_footer,
    model_dialog_at, nudge_footer_at,
};
use crate::screen::Screen;
use crate::text::{js_space, plain, trimmed};

/// The footer of a question step, with its rows.
#[derive(Clone, Copy)]
pub(super) struct Ask {
    pub(super) footer: AskFooter,
    /// The hints disagree with each other.
    pub(super) bad: bool,
}

/// The dialogs.
pub(super) enum Kind {
    /// The auto-mode nudge: recognised, never read.
    Nudge,
    /// "Switch model?".
    Model(ModelDialog),
    /// "Exit plan mode?": recognised, never read.
    Exit,
    /// A question step.
    Ask(Ask),
    /// The plan approval.
    Plan,
    /// The review step.
    Review,
}

/// A dialog and its rows.
pub(super) struct Shape {
    /// The rows with no-break spaces read as spaces, trimmed at the end.
    pub(super) texts: Vec<String>,
    pub(super) kind: Kind,
    /// The first row of the footer.
    pub(super) first: usize,
    /// The last row of the footer.
    pub(super) last: usize,
}

/// The dialog on screen.
pub(super) fn shape_of(screen: &Screen) -> Option<Shape> {
    let raw = screen.texts();
    let end = footer_end(&raw);
    let texts: Vec<String> = raw
        .iter()
        .map(|row| plain(row).trim_end_matches(js_space).to_owned())
        .collect();
    let shown: Vec<usize> = texts
        .iter()
        .take(end)
        .enumerate()
        .filter(|(_, row)| !row.is_empty())
        .map(|(at, _)| at)
        .collect();
    let last = shown.last().copied()?;
    let (kind, first, last) = above_box(&raw, last)
        .or_else(|| is_exit(&texts, &shown).then_some((Kind::Exit, last, last)))
        .or_else(|| with_footer(&texts, &shown, last))
        .or_else(|| is_review(&texts, &shown).then_some((Kind::Review, last, last)))?;
    Some(Shape {
        texts,
        kind,
        first,
        last,
    })
}

/// The two dialogs whose footer is found above the input box.
fn above_box(raw: &[String], last: usize) -> Option<(Kind, usize, usize)> {
    if nudge_footer_at(raw) == Some(last) {
        return Some((Kind::Nudge, last, last));
    }
    let model = model_dialog_at(raw)?;
    (model.foot == last).then_some((Kind::Model(model), last, last))
}

fn text(texts: &[String], at: usize) -> String {
    trimmed(texts.get(at).map_or("", String::as_str))
}

fn unpointed(row: &str) -> &str {
    row.strip_prefix("\u{276f} ").unwrap_or(row)
}

/// "Exit plan mode?": two options and no footer, the title two to five rows above them.
fn is_exit(texts: &[String], shown: &[usize]) -> bool {
    let mut rows = shown.iter().rev().map(|&at| text(texts, at));
    let (Some(no), Some(yes)) = (rows.next(), rows.next()) else {
        return false;
    };
    let yes = unpointed(&yes)
        .strip_prefix("1. Yes")
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
    unpointed(&no) == "2. No" && yes && rows.take(4).any(|row| row == "Exit plan mode?")
}

/// A question footer or a plan footer. Claude may wrap a question footer over three rows.
fn with_footer(texts: &[String], shown: &[usize], last: usize) -> Option<(Kind, usize, usize)> {
    let wrapped = ask_footer_rows(texts, last);
    if wrapped > 0 {
        let first = (last + 1).checked_sub(wrapped)?;
        return ask_shape(texts, first, last);
    }
    for n in 1..=shown.len().min(3) {
        let rows = shown.get(shown.len() - n..)?;
        let first = rows.first().copied()?;
        let joined: Vec<String> = rows.iter().map(|&at| text(texts, at)).collect();
        let joined = joined.join(" ");
        if n == 1 && ask_footer(&joined).is_some() {
            return ask_shape(texts, first, last);
        }
        if is_plan_footer(&joined) {
            let ready = texts
                .iter()
                .take(first)
                .any(|row| trimmed(row) == "Ready to code?");
            if ready {
                return Some((Kind::Plan, first, last));
            }
        }
    }
    None
}

/// The hints are one set: `n to add notes` goes with the up and down arrows and with
/// `Tab to switch questions`, and never with vim insert mode.
fn ask_shape(texts: &[String], first: usize, last: usize) -> Option<(Kind, usize, usize)> {
    let joined: Vec<String> = (first..=last).map(|at| text(texts, at)).collect();
    let footer = ask_footer(&joined.join(" "))?;
    let insert = text(texts, first).starts_with("-- INSERT --");
    let bad = (footer.notes && !footer.updown)
        || footer.notes != footer.switch
        || (footer.notes && insert);
    Some((Kind::Ask(Ask { footer, bad }), first, last))
}

/// The review: `2. Cancel` is the last row and the heading is in the 40 rows before.
fn is_review(texts: &[String], shown: &[usize]) -> bool {
    let cancel = shown
        .last()
        .is_some_and(|&at| unpointed(&text(texts, at)) == "2. Cancel");
    cancel
        && shown
            .iter()
            .rev()
            .take(40)
            .any(|&at| text(texts, at) == "Review your answers")
}
