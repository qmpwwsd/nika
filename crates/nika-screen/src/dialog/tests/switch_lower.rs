//! The lower-case confirm footer under the auto-mode nudge and "Switch model?": neither screen
//! was captured with it, so no reader may call the box free.

use super::switch_fixture::{EIGHTH, Question, in_place};
use crate::confirm::confirm_shown;
use crate::dialog::{Dialog, Reason, dialog};
use crate::draft::{draft, pasted_hint_draft, squashed, survey_box};
use crate::fixture::nudge::{FOOT, MODE, nudge_of, rule};
use crate::fixture::{row, screen};
use crate::screen::{Row, Screen};

const LOWER: &str = "  enter to confirm \u{b7} esc to cancel";
const HINT: &str = "  paste again to expand";
const PASTED: &str = "\u{276f}\u{a0}[Pasted text #6]";

/// The rows end in the box's rules around one row and one last row: the cursor is in the box.
fn boxed(rows: Vec<Row>) -> Screen {
    let at = u16::try_from(rows.len() - 3).unwrap();
    screen(120, rows, Some((2, at)))
}

/// The nudge above a box that holds `inside`, over `last`.
fn nudge(footer: &str, inside: &str, last: &str) -> Screen {
    let rows = nudge_of(&[inside.to_owned()], &[], last);
    boxed(
        rows.iter()
            .map(|text| row(if text == FOOT { footer } else { text }))
            .collect(),
    )
}

/// "Switch model?" above a box that holds `inside`, over `last`.
fn switch(footer: Option<&str>, inside: &str, last: &str) -> Screen {
    let mut parts = Question::default().parts();
    if let Some(footer) = footer {
        parts.footer = vec![row(footer)];
    }
    let mut rows = parts.rows();
    rows.extend([&rule(), inside, &rule(), last].map(row));
    boxed(rows)
}

fn assert_no_box(shown: &Screen) {
    assert_eq!(draft(shown), None);
    assert_eq!(survey_box(shown), None);
    assert_eq!(squashed(shown), None);
}

const UNREADABLE: Option<Dialog> = Some(Dialog::Unreadable {
    kind: None,
    reason: Reason::Layout,
});

/// The control of the `pasted_hint_draft` cases: under a footer that is no dialog's, the same
/// screens read as a pasted box.
#[test]
fn neg_a_footer_of_mixed_spelling_is_no_dialog_and_the_hinted_box_reads() {
    let mixed = "  Enter to confirm \u{b7} esc to cancel";
    for hinted in [
        nudge(mixed, PASTED, HINT),
        switch(Some(mixed), PASTED, HINT),
    ] {
        assert!(pasted_hint_draft(&hinted).is_some());
    }
}

#[test]
fn pos_the_nudge_in_lower_case_is_a_dialog_and_leaves_no_box() {
    let shown = nudge(LOWER, "\u{276f}", MODE);
    assert_no_box(&shown);
    assert_eq!(dialog(&shown), UNREADABLE);
    let hinted = nudge(LOWER, PASTED, HINT);
    assert_eq!(pasted_hint_draft(&hinted), None);
}

#[test]
fn pos_the_nudge_in_capitals_keeps_its_results() {
    let shown = nudge(FOOT, "\u{276f}", MODE);
    assert_no_box(&shown);
    assert_eq!(dialog(&shown), UNREADABLE);
    assert_eq!(pasted_hint_draft(&nudge(FOOT, PASTED, HINT)), None);
}

#[test]
fn neg_switch_model_in_lower_case_over_the_box_is_unreadable_and_leaves_no_box() {
    let shown = switch(Some(LOWER), "\u{276f}", MODE);
    assert_no_box(&shown);
    assert_eq!(dialog(&shown), UNREADABLE);
    let hinted = switch(Some(LOWER), PASTED, HINT);
    assert_eq!(pasted_hint_draft(&hinted), None);
}

#[test]
fn pos_switch_model_in_capitals_over_the_box_is_ready_and_leaves_no_box() {
    let shown = switch(None, "\u{276f}", MODE);
    assert_no_box(&shown);
    assert!(matches!(dialog(&shown), Some(Dialog::Ready(_))));
    assert_eq!(pasted_hint_draft(&switch(None, PASTED, HINT)), None);
}

#[test]
fn neg_switch_model_in_lower_case_in_place_of_the_box_is_a_dialog_and_no_confirm() {
    let mut parts = in_place(&Question::default(), EIGHTH);
    parts.footer = vec![row(LOWER)];
    let shown = screen(120, parts.rows(), None);
    assert_eq!(dialog(&shown), UNREADABLE);
    assert!(!confirm_shown(&shown));
}

#[test]
fn pos_switch_model_in_capitals_in_place_of_the_box_is_ready_and_no_confirm() {
    let shown = screen(120, in_place(&Question::default(), EIGHTH).rows(), None);
    assert!(matches!(dialog(&shown), Some(Dialog::Ready(_))));
    assert!(!confirm_shown(&shown));
}
