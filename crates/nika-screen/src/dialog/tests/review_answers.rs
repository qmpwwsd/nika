//! Port map rows G22 (`a review answer wrapped at the pane width`, FU-4 I1) and the review part
//! of G19.

use super::fixtures::{padded, read_at, reason_at, row_at, step_at};
use super::review_bar_fixture::{C, FILL, both, fill_from, item, pairs, read_c, reason_c, review};
use super::review_fixture::Review;
use crate::dialog::{Dialog, Reason};
use crate::fixture::row;
use crate::screen::Row;

/// The text after `   \u{2192} ` of 101 columns, and of 105.
fn answers() -> (String, String) {
    (fill_from(&FILL, 'k', 96, 0), fill_from(&FILL, 'k', 100, 5))
}

const WQ: [&str; 2] = ["Which kettle goes first?", "Which shelf keeps the rest?"];
const REST1: &str = "thistle bramble quill";
const REST2: &str = "heron walnut";

/// The review of these answers, `cols` wide: each answer's rest at indent 3.
fn answered(cols: u16, a: &[&str], b: &[&str]) -> Vec<Row> {
    let mut parts = Review {
        cols,
        pairs: Vec::new(),
        ..Review::default()
    }
    .parts();
    for (q, a) in WQ.iter().zip([a, b]) {
        parts.pairs.push(row(&format!(" \u{25cf} {q}")));
        for (j, t) in a.iter().enumerate() {
            let lead = if j == 0 { "   \u{2192} " } else { "   " };
            parts.pairs.push(row(&format!("{lead}{t}")));
        }
    }
    padded(parts.rows(), cols)
}

#[test]
fn pos_a_full_answer_row_with_its_rest_below_reads_joined_at_every_width() {
    let (a1, a2) = answers();
    let live = |cols| answered(cols, &[&a1, REST1], &[&a2, REST2]);
    let joined = [format!("{a1} {REST1}"), format!("{a2} {REST2}")];
    let at105 = step_at(live(105), 105);
    let one = answered(147, &[&joined[0]], &[&joined[1]]);
    for read in [step_at(live(106), 106), step_at(one, 147), at105.clone()] {
        let got: Vec<String> = pairs(&read).into_iter().map(|p| p.1).collect();
        assert_eq!(got, joined);
        assert_eq!(read.sig, at105.sig);
    }
}

#[test]
fn neg_the_last_row_of_an_answer_as_wide_as_the_pane_is_wide() {
    let (a1, a2) = answers();
    let at = |a: &[&str], b: &[&str]| reason_at(answered(105, a, b), 105);
    assert_eq!(at(&[&a1], &[&a2]), Some(Reason::Wide));
    assert_eq!(at(&[&a1], &[&fill_from(&FILL, 'k', 99, 5)]), None);
    let short = fill_from(&FILL, 'k', 60, 0);
    let full = fill_from(&FILL, 'k', 102, 3);
    assert_eq!(at(&[&a1, REST1], &[&short, &full]), Some(Reason::Wide));
    let fits = fill_from(&FILL, 'k', 101, 3);
    assert_eq!(at(&[&a1, REST1], &[&short, &fits]), None);
}

#[test]
fn neg_a_full_answer_row_without_its_rest_right_below_is_wide() {
    let (a1, a2) = answers();
    assert_eq!(
        reason_at(answered(105, &[&a2], &["two"]), 105),
        Some(Reason::Wide)
    );
    let rows = answered(105, &[&a1, REST1], &[&a2, REST2]);
    assert_eq!(reason_at(rows.clone(), 105), None);
    let at = row_at(&rows, &a2);
    let mut gap = rows;
    gap.insert(at + 1, row(""));
    assert_eq!(reason_at(gap, 105), Some(Reason::Wide));
}

#[test]
fn neg_a_wrapped_answer_row_ending_in_an_ellipsis_is_clipped() {
    let (a1, _) = answers();
    let cut = format!("{}\u{2026}", fill_from(&FILL, 'k', 60, 0));
    let rows = answered(106, &[&cut, REST1], &["two"]);
    assert_eq!(reason_at(rows, 106), Some(Reason::Clipped));
    let full = format!("{}\u{2026}", fill_from(&FILL, 'k', 99, 5));
    let rows = answered(105, &[&a1, REST1], &[&full, REST2]);
    assert_eq!(reason_at(rows, 105), Some(Reason::Clipped));
    let plain = fill_from(&FILL, 'k', 60, 0);
    assert_eq!(
        reason_at(answered(106, &[&plain, REST1], &["two"]), 106),
        None
    );
    let inside = format!("pewter\u{2026} {}", fill_from(&FILL, 'k', 50, 0));
    let read = step_at(answered(106, &[&inside, REST1], &["two"]), 106);
    assert_eq!(pairs(&read)[0].1, format!("{inside} {REST1}"));
}

#[test]
fn neg_a_wrapped_question_row_ending_in_an_ellipsis_is_clipped() {
    let (row1, row2, row3) = (
        "Which of the pewter kettles on the north shelf",
        "should go to the tea room first?",
        "and which one stays behind?",
    );
    let shown = |q: &[&str]| {
        review(&[
            item(q, false, &["amber"]),
            item(&["Which second?"], false, &["two"]),
        ])
    };
    let first = format!("{row1}\u{2026}");
    let middle = format!("{row2}\u{2026}");
    assert_eq!(reason_c(shown(&[&first, row2])), Some(Reason::Clipped));
    assert_eq!(
        reason_c(shown(&[row1, &middle, row3])),
        Some(Reason::Clipped)
    );
    assert_eq!(
        pairs(&read_c(shown(&[row1, row2])))[0],
        both(&format!("{row1} {row2}"), "amber")
    );
    let inside = "Which of the pewter\u{2026} kettles on the north shelf";
    assert_eq!(
        pairs(&read_c(shown(&[inside, row2])))[0].0,
        format!("{inside} {row2}")
    );
    assert!(matches!(
        read_at(shown(&[inside, row2]), C),
        Some(Dialog::Ready(_))
    ));
}
