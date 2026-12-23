//! Port map row G3 (`readDialogScreen: the review step`), with the review rows of G6, G16 and G18.

use super::fixtures::{
    COLS, Mark, at, read, reason, review_of, row_at, step, texts_rows, with_agents,
};
use super::review_fixture::{Review, ReviewParts, WARN_NEW, WARN_OLD, pairs_of};
use crate::dialog::{Focus, Pair, Reason, Tab};
use crate::fixture::row;
use crate::prompt::permission_prompt;
use crate::screen::Row;
use crate::text::sig16;

pub(super) fn pair(question: &str, answer: &str) -> Pair {
    Pair {
        question: question.to_owned(),
        answer: answer.to_owned(),
    }
}

fn tab(header: &str, answered: bool) -> Tab {
    Tab {
        header: header.to_owned(),
        answered,
    }
}

fn default_pairs() -> Vec<Pair> {
    vec![
        pair("Which project should I open?", "web-shop"),
        pair("Which checks should I run?", "lint, my custom check"),
    ]
}

#[test]
fn pos_the_review_sig_is_over_the_documented_bytes() {
    assert_eq!(
        sig16(br#"["ask",["review",["Color"],false,[["Which color?","Red"]]]]"#),
        "4e2848d89d98ffe5"
    );
}

#[test]
fn pos_a_review_reads_its_pairs_and_its_warning() {
    let read_step = step(Review::default().rows());
    let review = review_of(&read_step);
    assert_eq!(review.tabs, [tab("Project", true), tab("Tools", true)]);
    assert!(!review.warn);
    assert_eq!(review.pairs, default_pairs());
    assert_eq!(read_step.focus, Some(Focus::Option(1)));
    assert_eq!(
        (read_step.insert, read_step.bypass, read_step.top),
        (false, false, 2)
    );
    assert_eq!(read_step.sig, "fd92069bce804954");
    for warn in [WARN_OLD, WARN_NEW] {
        let shown = Review {
            warn: Some(warn.to_owned()),
            answered: vec![1],
            pairs: pairs_of(&[("Which checks should I run?", "lint, my custom check")]),
            v328: warn == WARN_NEW,
            ..Review::default()
        };
        assert!(review_of(&step(shown.rows())).warn, "{warn}");
    }
}

#[test]
fn pos_the_warning_row_reads_with_no_pairs_and_with_one() {
    let none = Review {
        warn: Some(WARN_OLD.to_owned()),
        answered: Vec::new(),
        pairs: Vec::new(),
        ..Review::default()
    };
    let none = step(none.rows());
    assert!(review_of(&none).warn);
    assert_eq!(review_of(&none).pairs, []);
    let one = Review {
        warn: Some(WARN_OLD.to_owned()),
        answered: vec![1],
        pairs: pairs_of(&[("Which checks should I run?", "lint, my custom check")]),
        ..Review::default()
    };
    let one = step(one.rows());
    assert_eq!(review_of(&one).pairs.len(), 1);
    assert!(!review_of(&one).tabs[0].answered);
}

#[test]
fn pos_the_bracketed_submit_and_reverse_video_read() {
    let bracket = Review {
        bracket: true,
        ..Review::default()
    };
    let reverse = Review {
        mark: Mark::Reverse,
        ..Review::default()
    };
    for review in [bracket, reverse] {
        review_of(&step(review.rows()));
    }
}

#[test]
fn pos_the_pointer_decides_the_focus() {
    for (focus, want) in [(1, Some(1)), (2, Some(2)), (3, None)] {
        for v328 in [false, true] {
            let review = Review {
                focus,
                v328,
                ..Review::default()
            };
            assert_eq!(
                step(review.rows()).focus,
                want.map(Focus::Option),
                "{focus} {v328}"
            );
        }
    }
}

/// `rows` with `extra` inserted after the first row holding `part`.
pub(super) fn after(mut rows: Vec<Row>, part: &str, extra: &str) -> Vec<Row> {
    let at = row_at(&rows, part);
    rows.insert(at + 1, row(extra));
    rows
}

#[test]
fn pos_a_long_question_and_answer_wrap_onto_rows_that_join_the_pair() {
    for v328 in [false, true] {
        let rows = Review {
            v328,
            ..Review::default()
        }
        .rows();
        let answer = after(
            rows.clone(),
            "\u{2192} web-shop",
            "     storefront and payments",
        );
        assert_eq!(
            review_of(&step(answer)).pairs[0].answer,
            "web-shop storefront and payments"
        );
        let question = after(rows, "\u{25cf} Which project", "   today?");
        assert_eq!(
            review_of(&step(question)).pairs[0].question,
            "Which project should I open? today?"
        );
    }
}

#[test]
fn pos_the_review_is_a_dialog_and_a_subagent_list_below_it_is_cut() {
    let rows = Review::default().rows();
    assert_eq!(read(with_agents(rows.clone(), 2)), read(rows.clone()));
    assert_eq!(permission_prompt(&at(rows, COLS)), None);
}

#[test]
fn pos_bypass_in_an_answer_sets_bypass() {
    let review = Review {
        pairs: pairs_of(&[
            ("Which mode?", "bypass permissions"),
            ("Which checks should I run?", "lint"),
        ]),
        ..Review::default()
    };
    assert!(step(review.rows()).bypass);
    assert!(!step(Review::default().rows()).bypass);
}

#[test]
fn pos_the_2_1_328_review_reads_like_the_2_1_326_one() {
    let old = step(Review::default().rows());
    let rows = Review {
        v328: true,
        ..Review::default()
    }
    .rows();
    assert!(
        rows.iter()
            .all(|r| r.text() != "Ready to submit your answers?")
    );
    assert_eq!(step(rows.clone()), old);
    let mut barred = rows;
    let first = row_at(&barred, "\u{25cf} Which project");
    barred[first] = row(" \u{2502} \u{25cf} Which project should I open?");
    assert_eq!(review_of(&step(barred)).pairs, review_of(&old).pairs);
    let bracket = Review {
        v328: true,
        bracket: true,
        ..Review::default()
    };
    review_of(&step(bracket.rows()));
}

#[test]
fn pos_the_2_1_328_review_reads_with_the_warning_and_with_nothing_answered() {
    let one = |v328| Review {
        v328,
        warn: Some(WARN_OLD.to_owned()),
        answered: vec![1],
        pairs: pairs_of(&[("Which checks should I run?", "lint, my custom check")]),
        ..Review::default()
    };
    let new = step(one(true).rows());
    let review = review_of(&new);
    assert_eq!(
        (review.warn, review.pairs.len(), review.tabs[0].answered),
        (true, 1, false)
    );
    assert_eq!(new.sig, step(one(false).rows()).sig);
    let none = Review {
        v328: true,
        warn: Some(WARN_OLD.to_owned()),
        answered: Vec::new(),
        pairs: Vec::new(),
        ..Review::default()
    };
    let none = step(none.rows());
    assert!(review_of(&none).warn && review_of(&none).pairs.is_empty());
}

const PAIRS3: [(&str, &str); 3] = [
    ("Which project should I open?", "web-shop"),
    ("Which checks should I run?", "lint"),
    ("Which mode should I use?", "fast"),
];

/// The 2.1.329 partial review: the new warning, no Ready row, one question left out.
fn partial() -> Review {
    Review {
        v328: true,
        warn: Some(WARN_NEW.to_owned()),
        tabs: super::fixtures::strings(&["Project", "Tools", "Mode", "Name"]),
        answered: vec![0, 1, 2],
        pairs: pairs_of(&PAIRS3),
        ..Review::default()
    }
}

#[test]
fn pos_the_partial_review_reads_with_one_sig_for_either_warning_text() {
    let new = step(partial().rows());
    let review = review_of(&new);
    assert!(review.warn);
    assert_eq!(review.pairs.len(), 3);
    let answered: Vec<bool> = review.tabs.iter().map(|t| t.answered).collect();
    assert_eq!(answered, [true, true, true, false]);
    let old = Review {
        warn: Some(WARN_OLD.to_owned()),
        ..partial()
    };
    assert_eq!(step(old.rows()), new);
}

#[test]
fn pos_the_new_warning_with_nothing_answered_reads() {
    let none = Review {
        answered: Vec::new(),
        pairs: Vec::new(),
        ..partial()
    };
    let none = step(none.rows());
    assert!(review_of(&none).warn && review_of(&none).pairs.is_empty());
}

#[test]
fn neg_the_new_warning_with_a_ready_row_is_layout() {
    let with = |warn: &str| Review {
        v328: false,
        warn: Some(warn.to_owned()),
        ..partial()
    };
    assert_eq!(reason(with(WARN_NEW).rows()), Some(Reason::Layout));
    review_of(&step(with(WARN_OLD).rows()));
}

#[test]
fn neg_a_near_miss_of_the_new_warning_is_layout() {
    for warn in [
        "\u{26a0} Some questions are unanswered.",
        "\u{26a0} Some question is unanswered",
        "Some questions are unanswered",
        "\u{26a0} some questions are unanswered",
        "\u{26a0} Some questions are unanswered yet",
    ] {
        let review = Review {
            warn: Some(warn.to_owned()),
            ..partial()
        };
        assert_eq!(reason(review.rows()), Some(Reason::Layout), "{warn}");
    }
}

#[test]
fn neg_the_warning_and_the_pairs_must_agree_with_the_strip() {
    let mut all = PAIRS3.to_vec();
    all.push(("What should the report be called?", "weekly"));
    let every = Review {
        answered: vec![0, 1, 2, 3],
        pairs: pairs_of(&all),
        ..partial()
    };
    let missing = Review {
        pairs: pairs_of(&PAIRS3[..2]),
        ..partial()
    };
    let unwarned = Review {
        warn: None,
        ..partial()
    };
    for review in [every, missing, unwarned] {
        assert_eq!(reason(review.rows()), Some(Reason::Layout));
    }
}

#[test]
fn neg_the_review_disagrees_with_its_strip() {
    let one = || pairs_of(&[("Which project should I open?", "web-shop")]);
    let build = |answered: &[usize], warn: bool, pairs: Vec<(String, String)>| {
        Review {
            answered: answered.to_vec(),
            warn: warn.then(|| WARN_OLD.to_owned()),
            pairs,
            ..Review::default()
        }
        .rows()
    };
    let two = Review::default().pairs;
    for (rows, what) in [
        (build(&[0, 1], false, one()), "two answered tabs, one pair"),
        (
            build(&[0], true, two.clone()),
            "one answered tab, two pairs",
        ),
        (
            build(&[0, 1], true, two),
            "a warning with every tab answered",
        ),
        (build(&[0], false, one()), "a tab open and no warning"),
    ] {
        assert_eq!(reason(rows), Some(Reason::Layout), "{what}");
    }
    review_of(&step(build(&[0], true, one())));
}

pub(super) fn swapped(edit: impl FnOnce(&mut ReviewParts)) -> Vec<Row> {
    let mut parts = Review::default().parts();
    edit(&mut parts);
    parts.rows()
}

#[test]
fn neg_a_review_lacking_its_heading_a_pair_answer_or_with_a_stray_row_is_not_read() {
    assert_eq!(read(swapped(|p| p.heading.clear())), None);
    review_of(&step(swapped(|p| p.ready.clear())));
    let question_only = swapped(|p| p.pairs.truncate(1));
    let stray = swapped(|p| p.pairs.push(row("stray")));
    let other = swapped(|p| p.submit = texts_rows(&["\u{276f} 1. Send answers"]));
    for rows in [question_only, stray, other] {
        assert_eq!(reason(rows), Some(Reason::Layout));
    }
}
