//! Port map row G10 (`dialogCapture: top`): the row a crop of the terminal view starts at, for
//! a question step. The review and the plan are Task 7's.

use super::fixtures::{
    Ask, COLS, Mark, ask, checks, padded, read, row_at, step, strings, texts_rows, trailing,
    with_agents,
};
use crate::dialog::{Dialog, identity};
use crate::fixture::row;
use crate::footer::is_rule_row;
use crate::screen::Row;

fn variants(rows: &[Row]) -> [Vec<Row>; 3] {
    [
        rows.to_vec(),
        trailing(padded(rows.to_vec(), COLS), 3),
        with_agents(rows.to_vec(), 2),
    ]
}

#[test]
fn pos_top_is_the_rule_row_above_the_strip_for_every_tab_shape_and_any_rows_around_it() {
    let shapes = [
        ("several tabs", ask()),
        (
            "one tab",
            Ask {
                tabs: strings(&["Project"]),
                ..ask()
            },
        ),
        (
            "multi, last tab",
            Ask {
                tabs: strings(&["Tools", "Project"]),
                multi: true,
                options: checks(),
                current: vec![1],
                button: "Submit",
                ..ask()
            },
        ),
        (
            "long transcript above",
            Ask {
                above: texts_rows(&["\u{23fa} one", "", "\u{23fa} two", "", "\u{23fa} three", ""]),
                ..ask()
            },
        ),
        (
            "no row above the rule",
            Ask {
                above: Vec::new(),
                ..ask()
            },
        ),
    ];
    for (name, shape) in shapes {
        for rows in variants(&shape.rows()) {
            let strip = row_at(&rows, "\u{2610} ");
            let top = step(rows.clone()).top;
            assert_eq!(top + 1, strip, "{name}");
            assert!(is_rule_row(&rows[top].text()), "{name}: the row at top");
        }
    }
}

#[test]
fn pos_top_is_from_1_to_the_last_row_on_a_ready_step() {
    for rows in [
        ask().rows(),
        Ask {
            tabs: strings(&["Project"]),
            ..ask()
        }
        .rows(),
    ] {
        let top = step(rows.clone()).top;
        assert!(top >= 1 && top < rows.len(), "{top}");
    }
}

#[test]
fn neg_an_unreadable_dialog_and_no_dialog_carry_no_step() {
    let unreadable = [
        Ask {
            mark: Mark::None,
            ..ask()
        }
        .rows(),
        Ask {
            tabs: strings(&["T"; 9]),
            ..ask()
        }
        .rows(),
        super::others::nudge_rows(1),
    ];
    for rows in unreadable {
        assert!(matches!(read(rows), Some(Dialog::Unreadable { .. })));
    }
    assert_eq!(read(vec![row("> ")]), None);
}

#[test]
fn neg_rows_above_move_top_but_not_the_sig_or_the_identity() {
    let low = Ask {
        above: texts_rows(&[
            "\u{23fa} I have a question first.",
            "",
            "\u{23fa} more",
            "",
            "\u{23fa} still more",
            "",
        ]),
        ..ask()
    };
    let (high, low) = (step(ask().rows()), step(low.rows()));
    assert_ne!(low.top, high.top, "the cut moved");
    assert_eq!(low.sig, high.sig);
    assert_eq!(high.sig, "5a9df54a8c7b5ef8");
    assert_eq!(identity(&low), identity(&high));
    assert!(identity(&high).is_some_and(|id| !id.contains("top")));
}

#[test]
fn neg_a_bypass_dialog_still_says_so_and_still_has_a_top() {
    let asked = step(
        Ask {
            question: super::fixtures::question_rows(&["Allow bypass?"]),
            ..ask()
        }
        .rows(),
    );
    assert!(asked.bypass);
    assert!(asked.top >= 1);
}
