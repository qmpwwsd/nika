//! Reading the synthetic screens, and helpers over their rows.

use super::fixtures::COLS;
use crate::dialog::{
    Body, Dialog, DialogKind, Plan, Question, Reason, Review, Step, Switch, dialog,
};
use crate::fixture::{row, screen};
use crate::screen::{Row, Screen};
use crate::text::width;

/// The screen of these rows.
pub(super) fn at(rows: Vec<Row>, cols: u16) -> Screen {
    screen(cols, rows, None)
}

pub(super) fn read_at(rows: Vec<Row>, cols: u16) -> Option<Dialog> {
    dialog(&at(rows, cols))
}

pub(super) fn read(rows: Vec<Row>) -> Option<Dialog> {
    read_at(rows, COLS)
}

pub(super) fn reason_at(rows: Vec<Row>, cols: u16) -> Option<Reason> {
    match read_at(rows, cols)? {
        Dialog::Unreadable { reason, .. } => Some(reason),
        Dialog::Ready(_) => None,
    }
}

pub(super) fn reason(rows: Vec<Row>) -> Option<Reason> {
    reason_at(rows, COLS)
}

/// The step of a readable screen.
pub(super) fn step_at(rows: Vec<Row>, cols: u16) -> Step {
    match read_at(rows, cols) {
        Some(Dialog::Ready(step)) => *step,
        other => panic!("not ready: {other:?}"),
    }
}

pub(super) fn step(rows: Vec<Row>) -> Step {
    step_at(rows, COLS)
}

pub(super) fn question_of(step: &Step) -> &Question {
    match &step.body {
        Body::Question(q) => q,
        _ => panic!("not a question"),
    }
}

pub(super) fn review_of(step: &Step) -> &Review {
    match &step.body {
        Body::Review(review) => review,
        _ => panic!("not a review"),
    }
}

pub(super) fn plan_of(step: &Step) -> &Plan {
    match &step.body {
        Body::Plan(plan) => plan,
        _ => panic!("not a plan"),
    }
}

pub(super) fn switch_of(step: &Step) -> &Switch {
    match &step.body {
        Body::Switch(switch) => switch,
        _ => panic!("not a model switch"),
    }
}

/// An unreadable dialog of this kind.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with what `dialog` returns"
)]
pub(super) fn unread(kind: Option<DialogKind>, reason: Reason) -> Option<Dialog> {
    Some(Dialog::Unreadable { kind, reason })
}

pub(super) fn q(rows: Vec<Row>) -> Question {
    question_of(&step(rows)).clone()
}

pub(super) fn q_at(rows: Vec<Row>, cols: u16) -> Question {
    question_of(&step_at(rows, cols)).clone()
}

/// The index of the first row whose text holds `part`.
pub(super) fn row_at(rows: &[Row], part: &str) -> usize {
    rows.iter()
        .position(|r| r.text().contains(part))
        .unwrap_or_else(|| panic!("no row with {part}"))
}

/// `rows` padded with spaces to `cols`.
pub(super) fn padded(rows: Vec<Row>, cols: u16) -> Vec<Row> {
    rows.into_iter()
        .map(|r| {
            let gap = usize::from(cols).saturating_sub(width(&r.text()));
            let mut cells = r.cells().to_vec();
            cells.extend(row(&" ".repeat(gap)).cells().iter().cloned());
            Row::new(cells)
        })
        .collect()
}

/// `rows` with `n` blank rows after them.
pub(super) fn trailing(mut rows: Vec<Row>, n: usize) -> Vec<Row> {
    rows.extend((0..n).map(|_| row("")));
    rows
}

/// `rows` with a subagent list of `n` agents under them.
pub(super) fn with_agents(mut rows: Vec<Row>, n: usize) -> Vec<Row> {
    rows.extend(crate::fixture::subagents::agents(n).iter().map(|t| row(t)));
    rows
}
