//! M19: a wrong number stops the cut, and short or blank screens have their end.

use super::builders::{Claim, Tasks};
use super::task_list::{MANY, body};
use super::{join, lines};
use crate::footer::{footer_end, last_non_blank};

#[test]
fn neg_one_wrong_number_stops_the_cut() {
    let dialog = body(MANY);
    let cut = |tasks: &Tasks| footer_end(&join(&dialog, &tasks.rows())) == dialog.len();
    let claim = |claim| Tasks {
        claim,
        ..Tasks::default()
    };
    let none = Claim::default();
    assert!(cut(&Tasks::default()));
    assert!(cut(&Tasks {
        hidden_doing: 2,
        hidden_open: 1,
        ..Tasks::default()
    }));
    for wrong in [
        Claim {
            total: Some(8),
            ..none
        },
        Claim {
            done: Some(6),
            total: Some(8),
            ..none
        },
        Claim {
            doing: Some(2),
            total: Some(8),
            ..none
        },
        Claim {
            open: Some(2),
            total: Some(8),
            ..none
        },
    ] {
        assert!(!cut(&claim(wrong)));
    }
    let hidden = Tasks {
        hidden_doing: 2,
        ..claim(Claim {
            doing: Some(4),
            total: Some(10),
            ..none
        })
    };
    assert!(!cut(&hidden));
    let pending = Tasks {
        hidden_open: 2,
        ..claim(Claim {
            open: Some(4),
            total: Some(10),
            ..none
        })
    };
    assert!(!cut(&pending));
}

#[test]
fn neg_footer_end_of_short_or_blank_screens() {
    let none: [String; 0] = [];
    assert_eq!(footer_end(&none), 0);
    let rule = "\u{2500}".repeat(7);
    for (rows, end) in [
        (lines(&[""]), 1),
        (lines(&["  1 tasks (1 done, 0 open)"]), 1),
        (
            lines(&["x", "", "  \u{2714} a", "   \u{2026} +1 completed"]),
            4,
        ),
        (lines(&["", "  1 tasks (1 done, 0 open)"]), 2),
        (lines(&[&rule, ""]), 2),
        (lines(&[&rule]), 1),
    ] {
        assert_eq!(footer_end(&rows), end, "{rows:?}");
    }
    assert_eq!(last_non_blank(&none, 3), [] as [String; 0]);
}
