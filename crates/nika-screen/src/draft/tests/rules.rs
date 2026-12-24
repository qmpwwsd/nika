//! D16: the rule row and the history label.

use crate::draft::is_history_label;
use crate::footer::is_rule_row;

fn dashes(n: usize) -> String {
    "\u{2500}".repeat(n)
}

#[test]
fn pos_a_plain_rule_and_one_with_a_name_or_a_history_label_are_rule_rows() {
    for row in [
        dashes(40),
        dashes(2),
        format!("{} acme-api {}", dashes(19), dashes(1)),
        format!("{} History 3/3 {}", dashes(3), dashes(104)),
        format!("{} two words here {}", dashes(3), dashes(10)),
    ] {
        assert!(is_rule_row(&row), "{row:?}");
    }
}

#[test]
fn neg_one_dash_or_a_label_of_another_shape_is_no_rule_row() {
    for row in [
        dashes(1),
        format!("{} no closing", dashes(5)),
        format!("{} a{}b {}", dashes(5), dashes(1), dashes(5)),
        format!("{} a\tb {}", dashes(5), dashes(5)),
        format!("{}  spaced {}", dashes(5), dashes(5)),
        format!("{} {} {}", dashes(5), "n".repeat(81), dashes(5)),
        String::new(),
        format!("| {}", dashes(10)),
    ] {
        assert!(!is_rule_row(&row), "{row:?}");
    }
}

#[test]
fn pos_the_history_label_is_exactly_history_n_of_m() {
    for yes in [
        "History 3/3",
        "History 17/17",
        "History  3/3",
        "History 3 / 3",
        "History\u{a0}3/3",
        "History\t3/3",
    ] {
        assert!(is_history_label(yes), "{yes:?}");
    }
    for no in [
        "History",
        "History 3",
        "History 3/x",
        "history 3/3",
        "My History 3/3",
        "History 3/3 x",
        " History 3/3",
        "",
    ] {
        assert!(!is_history_label(no), "{no:?}");
    }
}
