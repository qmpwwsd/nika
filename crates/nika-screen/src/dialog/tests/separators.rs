//! Note 1: a body with a line separator is no option row (`(.*)$` and `(.+)$` of 0.x), and the
//! review and plan rows of JS lines 1128 and 1225 to 1240.

use super::fixtures::{
    Ask, ask, checks, read, read_at, reason, reason_at, row_at, strings, texts_rows,
};
use super::plan_fixture::Plan;
use super::review_fixture::{Review, WARN_OLD, pairs_of};
use super::switch_fixture::{Below, Question, over_box};
use crate::dialog::{Dialog, Reason};
use crate::fixture::row;
use crate::screen::Row;

const SEPARATOR: char = '\u{2028}';

/// The screen with a separator in the body of the first row that holds `part`.
fn broken(mut rows: Vec<Row>, part: &str) -> Vec<Row> {
    let at = row_at(&rows, part);
    let text = rows[at]
        .text()
        .replacen(part, &format!("{part}{SEPARATOR}x"), 1);
    rows[at] = row(&text);
    rows
}

fn ready(rows: Vec<Row>) -> bool {
    matches!(read(rows), Some(Dialog::Ready(_)))
}

#[test]
fn neg_a_line_separator_in_an_option_body_is_no_option_row() {
    let question = ask().rows();
    let multi = Ask {
        tabs: strings(&["Tools"]),
        multi: true,
        options: checks(),
        button: "Submit",
        ..ask()
    }
    .rows();
    let q = Question::default();
    let switch = over_box(&q.parts(), q.cols, &Below::default());
    let cases = [
        (question, "web-shop"),
        (multi, "test"),
        (Plan::default().rows(), "manually approve edits"),
        (Review::default().rows(), "web-shop"),
        (switch, "No, go back"),
    ];
    for (rows, part) in cases {
        assert!(ready(rows.clone()), "{part}");
        assert!(!ready(broken(rows, part)), "{part}");
    }
}

#[test]
fn neg_a_review_answer_over_its_maximum_is_layout() {
    let answer = |n: usize| {
        let long = "a".repeat(n);
        Review {
            cols: 800,
            pairs: pairs_of(&[("Which?", &long)]),
            answered: vec![0],
            warn: Some(WARN_OLD.to_owned()),
            ..Review::default()
        }
        .rows()
    };
    assert_eq!(reason_at(answer(501), 800), Some(Reason::Layout));
    assert!(matches!(read_at(answer(500), 800), Some(Dialog::Ready(_))));
}

#[test]
fn neg_a_survey_or_post_rating_row_on_a_plan_is_survey() {
    for above in [
        "How is Claude doing this session? (optional)",
        "(Optional) Press [1] to tell us more",
    ] {
        let mut parts = Plan::default().parts();
        parts.above = texts_rows(&[above]);
        assert_eq!(reason(parts.rows()), Some(Reason::Survey), "{above}");
    }
}
