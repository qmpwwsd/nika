//! Port map rows G16 and G19: what a question step carries for the form (checked, typed)
//! and an ellipsis at the end of a wrapped question row.

use super::fixtures::{Ask, ask, checks, q, q_at, question_rows, reason, row_at, step, strings};
use crate::dialog::{Dialog, DialogKind, Reason, TextRow};
use crate::fixture::{row, spans};
use crate::screen::{Row, Style};

const ELL: &str = "\u{2026}";
const ROW1: &str = "Which of the pewter kettles on the north shelf";
const ROW2: &str = "should go to the tea room first?";
const ROW3: &str = "and which one stays behind?";

#[expect(clippy::needless_pass_by_value, reason = "a throwaway screen per call")]
fn checked(a: Ask) -> Vec<bool> {
    q(a.rows()).options.iter().map(|o| o.checked).collect()
}

fn multi_tab(current: usize, text: Option<&str>) -> Ask {
    Ask {
        tabs: strings(&["Tools", "Project"]),
        current: vec![current],
        multi: true,
        options: checks(),
        button: if current == 1 { "Submit" } else { "Next" },
        text: text.map(|t| vec![t.to_owned()]),
        ..ask()
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with `Question::text_row`"
)]
fn typed(value: &str, checked: bool) -> Option<TextRow> {
    Some(TextRow {
        n: 4,
        value: Some(value.to_owned()),
        checked,
    })
}

fn barred(text: &str) -> Row {
    let dim = Style {
        dim: true,
        ..Style::default()
    };
    spans(&[
        ("\u{2502}", dim),
        (" ", Style::default()),
        (text, Style::default()),
    ])
}

fn asked(rows: &[&str]) -> Ask {
    Ask {
        question: question_rows(rows),
        ..ask()
    }
}

#[test]
fn pos_single_select_options_are_checked_when_claude_ticked_them() {
    assert_eq!(
        checked(Ask {
            ticks: vec![2],
            ..ask()
        }),
        [false, true, false]
    );
    assert_eq!(checked(ask()), [false, false, false]);
}

#[test]
fn pos_multi_select_options_keep_claudes_checkbox_marks() {
    let marked = Ask {
        checks: vec![1, 3],
        ..multi_tab(0, None)
    };
    assert_eq!(checked(marked), [true, false, true]);
}

#[test]
fn pos_typed_text_of_a_single_select_tab_is_answered_when_ticked() {
    let text = |t: &str| {
        q(Ask {
            text: Some(vec![t.to_owned()]),
            ..ask()
        }
        .rows())
        .text_row
    };
    assert_eq!(text("kiwi \u{2714}"), typed("kiwi", true));
    assert_eq!(text("kiwi"), typed("kiwi", false));
    let wrapped = strings(&["a long typed answer", "that wraps onto a second row"]);
    let read = q(Ask {
        text: Some(wrapped),
        ..ask()
    }
    .rows());
    assert_eq!(
        read.text_row,
        typed("a long typed answer that wraps onto a second row", false)
    );
}

#[test]
fn pos_typed_text_of_a_multi_tab_is_answered_when_its_box_is_ticked() {
    let ask = multi_tab(1, Some("kiwi"));
    assert_eq!(q(ask.rows()).text_row, typed("kiwi", true));
    let mut unticked = ask.rows();
    let at = row_at(&unticked, "kiwi");
    unticked[at] = row("  4. [ ] kiwi");
    assert_eq!(q(unticked).text_row, typed("kiwi", false));
}

#[test]
fn neg_an_empty_text_row_has_no_typed_text() {
    let empty = |a: Ask| q(a.rows()).text_row.and_then(|t| t.value);
    assert_eq!(empty(ask()), None);
    assert_eq!(empty(multi_tab(0, None)), None);
}

#[test]
fn neg_ticks_and_typed_text_are_not_part_of_the_sig() {
    let sig = |a: Ask| step(a.rows()).sig;
    let base = sig(ask());
    assert_eq!(
        sig(Ask {
            ticks: vec![2],
            ..ask()
        }),
        base
    );
    assert_eq!(
        sig(Ask {
            text: Some(strings(&["kiwi"])),
            ..ask()
        }),
        base
    );
    assert_eq!(
        sig(Ask {
            text: Some(strings(&["kiwi \u{2714}"])),
            ..ask()
        }),
        base
    );
}

#[test]
fn neg_typed_text_over_500_characters_is_layout() {
    let with = |n: usize| Ask {
        text: Some(vec!["x".repeat(n)]),
        ..ask()
    };
    let kept = q(with(500).rows()).text_row.and_then(|t| t.value);
    assert_eq!(kept.map(|v| v.len()), Some(500));
    assert_eq!(
        super::fixtures::read(with(501).rows()),
        Some(Dialog::Unreadable {
            kind: Some(DialogKind::Ask),
            reason: Reason::Layout,
        })
    );
}

#[test]
fn neg_an_ellipsis_at_the_end_of_a_question_row_that_is_not_the_last_is_clipped() {
    let first = format!("{ROW1}{ELL}");
    let middle = format!("{ROW2}{ELL}");
    assert_eq!(reason(asked(&[&first, ROW2]).rows()), Some(Reason::Clipped));
    assert_eq!(
        reason(asked(&[ROW1, &middle, ROW3]).rows()),
        Some(Reason::Clipped)
    );
    let bars = Ask {
        question: vec![barred(&first), barred(ROW2)],
        ..ask()
    };
    assert_eq!(reason(bars.rows()), Some(Reason::Clipped));
}

#[test]
fn pos_the_same_question_without_an_ellipsis_reads_joined() {
    assert_eq!(
        q(asked(&[ROW1, ROW2]).rows()).question,
        format!("{ROW1} {ROW2}")
    );
    assert_eq!(
        q(asked(&[ROW1, ROW2, ROW3]).rows()).question,
        format!("{ROW1} {ROW2} {ROW3}")
    );
    let bars = Ask {
        question: vec![barred(ROW1), barred(ROW2)],
        ..ask()
    };
    assert_eq!(q_at(bars.rows(), 120).question, format!("{ROW1} {ROW2}"));
}

#[test]
fn pos_an_ellipsis_inside_a_row_is_text() {
    let mid = format!("Which of the pewter{ELL} kettles on the north shelf");
    assert_eq!(
        q(asked(&[&mid, ROW2]).rows()).question,
        format!("{mid} {ROW2}")
    );
}
