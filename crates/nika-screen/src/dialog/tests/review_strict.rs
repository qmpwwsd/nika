//! Port map row G3, the refusals: where the pairs end and what may not stand among them.

use super::fixtures::{reason, review_of, row_at, step, texts_rows};
use super::review::{after, pair, swapped};
use super::review_fixture::{Review, WARN_OLD, pairs_of};
use crate::dialog::{Focus, Reason};
use crate::fixture::row;

#[test]
fn neg_without_a_ready_row_the_pairs_end_only_at_a_column_zero_option() {
    let v328 = |submit: &[&str], cancel: &[&str]| {
        let mut parts = Review {
            v328: true,
            ..Review::default()
        }
        .parts();
        parts.submit = texts_rows(submit);
        if !cancel.is_empty() {
            parts.cancel = texts_rows(cancel);
        }
        parts.rows()
    };
    review_of(&step(v328(&["\u{276f} 1. Submit answers"], &[])));
    for (rows, what) in [
        (
            v328(&["    1. Submit answers"], &["    2. Cancel"]),
            "both options indented 4",
        ),
        (v328(&["   1. Submit answers"], &[]), "Submit indented 3"),
        (
            v328(&["    \u{276f} 1. Submit answers"], &[]),
            "indented 4 with the pointer",
        ),
        (v328(&[], &[]), "Cancel only"),
        (
            v328(&[], &["\u{276f} 2. Cancel"]),
            "Cancel with the pointer",
        ),
        (swapped(|p| p.submit.clear()), "Cancel only, 2.1.326"),
        (v328(&["\u{276f} 1. Send answers"], &[]), "another label"),
        (
            swapped(|p| {
                p.ready.clear();
                p.submit = texts_rows(&["    1. Submit answers"]);
                p.cancel = texts_rows(&["    2. Cancel"]);
            }),
            "no Ready row and the options indented",
        ),
    ] {
        assert_eq!(reason(rows), Some(Reason::Layout), "{what}");
    }
}

#[test]
fn neg_an_indented_submit_answers_row_stays_part_of_the_answer() {
    for v328 in [true, false] {
        let rows = after(
            Review {
                v328,
                ..Review::default()
            }
            .rows(),
            "\u{2192} web-shop",
            "   1. Submit answers",
        );
        let read_step = step(rows);
        let review = review_of(&read_step);
        assert_eq!(
            review.pairs[0],
            pair("Which project should I open?", "web-shop 1. Submit answers")
        );
        assert_eq!(review.pairs.len(), 2);
        assert_eq!(read_step.focus, Some(Focus::Option(1)));
    }
}

#[test]
fn neg_a_column_zero_cancel_row_among_the_pairs_is_a_stray_row() {
    let cut = "web-shop and more\u{2026}";
    for v328 in [true, false] {
        let rows = Review {
            v328,
            pairs: pairs_of(&[
                ("Which project should I open?", cut),
                ("Which checks should I run?", "lint"),
            ]),
            ..Review::default()
        }
        .rows();
        assert_eq!(reason(rows.clone()), Some(Reason::Clipped), "{v328}");
        let stray = after(rows, cut, "  2. Cancel");
        assert_eq!(reason(stray.clone()), Some(Reason::Clipped), "{v328}");
        let mut whole = stray;
        let at = row_at(&whole, cut);
        whole[at] = row("   \u{2192} web-shop");
        assert_eq!(reason(whole), Some(Reason::Layout), "{v328}");
    }
}

#[test]
fn neg_the_submit_mark_is_needed_on_a_review_and_an_ellipsis_is_clipped() {
    let clipped = |q: &str, a: &str| {
        Review {
            answered: vec![0],
            warn: Some(WARN_OLD.to_owned()),
            pairs: pairs_of(&[(q, a)]),
            ..Review::default()
        }
        .rows()
    };
    for rows in [
        clipped("Which?", "a very long answer that was\u{2026}"),
        clipped("Which project should\u{2026}", "x"),
    ] {
        assert_eq!(reason(rows), Some(Reason::Clipped));
    }
    let mut cut = Review {
        pairs: pairs_of(&[("Which?", "a very long answer that was\u{2026}")]),
        ..Review::default()
    }
    .parts();
    cut.top = texts_rows(&[""]);
    assert_eq!(reason(cut.rows()), Some(Reason::Cut));
}
