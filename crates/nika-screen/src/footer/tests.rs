//! What ends a screen: map rows M2 and M4, the named cases of the plan and the helpers of the
//! other case files.

mod above_box;
mod above_box_misfits;
mod bypass;
/// The builders the case files share; they live in `crate::fixture`.
mod builders {
    pub(super) use crate::fixture::subagents::{Agent, Pointer, Subagents, agent, agents};
    pub(super) use crate::fixture::tasks::{Claim, Rule, Tasks, task_screen};
}
mod dialog_ends;
mod dialogs;
mod hover;
/// The dialog tests read these screens too.
pub(crate) mod misfits;
mod subagents;
mod task_list;
mod task_list_sums;
mod task_list_v2;
mod task_list_v2_refused;
mod waiting_gates;
mod waiting_rows;

use super::{
    ModelDialog, PROMPT_ROWS, block_end, footer_end, last_non_blank, model_dialog_at, option_row,
    prompt_parts,
};
use crate::mode::{Footer, Mode, footer_of};

const AUTO: &str = "\u{23f5}\u{23f5} auto mode on";
const MANUAL: &str = "\u{23f8} manual mode on";
const PLAN: &str = "\u{23f8} plan mode on";
const BOX: [&str; 2] = [
    "\u{2502} > \u{2502}",
    "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
];
const HINT: &str = "Esc to cancel \u{b7} Tab to amend";

/// The rows as owned texts.
fn lines(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| (*row).to_owned()).collect()
}

/// `head` followed by `tail`.
fn join(head: &[String], tail: &[String]) -> Vec<String> {
    [head, tail].concat()
}

/// The last non-blank row as every reader of the footer sees it.
fn last_row(texts: &[String]) -> String {
    last_non_blank(texts, 1).pop().unwrap_or_default()
}

/// The row `footer_end` ends on.
fn end_row(texts: &[String]) -> &str {
    footer_end(texts)
        .checked_sub(1)
        .and_then(|at| texts.get(at))
        .map_or("", String::as_str)
}

/// The window the permission prompt is read in.
fn window(texts: &[String]) -> Vec<String> {
    last_non_blank(texts, PROMPT_ROWS)
}

fn mode(mode: Mode) -> Footer {
    Footer::Mode(mode)
}

// The named cases of the plan.

#[test]
fn pos_a_model_dialog_without_its_rule_is_still_found() {
    let rows = lines(&[
        "a row of text",
        "Switch model?",
        "Your next reply uses another model.",
        "\u{276f} 1. Yes",
        "  2. No",
        "Enter to confirm \u{b7} Esc to cancel",
    ]);
    let found: Option<ModelDialog> = model_dialog_at(&rows);
    let found = found.map(|d| (d.foot, d.title, d.rule));
    assert_eq!(found, Some((5, 1, None)));
    assert_eq!(footer_end(&rows), 6);
}

#[test]
fn pos_a_task_list_under_a_permission_prompt_is_cut() {
    let prompt = lines(&[
        "Do you want to proceed?",
        "\u{276f} 1. Yes",
        "  2. No",
        HINT,
    ]);
    let list = lines(&[
        "",
        "  1 tasks (0 done, 1 open)",
        "  \u{25fb} a made-up task",
    ]);
    assert_eq!(block_end(&join(&prompt, &list)), prompt.len());
    let one = lines(&["Do you want to proceed?", "\u{276f} 1. Yes", HINT]);
    let all = join(&one, &list);
    assert_eq!(block_end(&all), all.len());
}

#[test]
fn pos_a_subagent_list_under_the_footer_is_left_out() {
    let rows = lines(&[
        "text",
        "\u{23f5}\u{23f5} accept edits on",
        "",
        "  \u{23fa} main",
        "  \u{25ef} scout  reads files",
        "  \u{2193} 2 more",
    ]);
    assert_eq!(footer_of(&rows), mode(Mode::AcceptEdits));
    assert_eq!(footer_end(&rows), 2);
}

// M2: OPTION.

#[test]
fn pos_an_option_row_gives_its_number_and_label() {
    assert_eq!(
        option_row("  2. Yes, and more"),
        Some(("2", "Yes, and more"))
    );
    assert_eq!(option_row("\u{276f} 1. Yes"), Some(("1", "Yes")));
    // A two-digit number is seen so that it can be refused.
    assert_eq!(option_row("10. ten").map(|o| o.0), Some("10"));
}

#[test]
fn neg_a_wrapped_label_or_prose_is_no_option_row() {
    for row in [
        "      wrapped label",
        "2 Yes",
        "Do you want to proceed?",
        "1.Yes",
        "",
        "1000. four digits",
    ] {
        assert_eq!(option_row(row), None, "{row}");
    }
}

#[test]
fn neg_a_prompt_takes_only_its_own_numbering() {
    for rows in [
        &["Proceed?", "1. Yes", "01. No", HINT][..],
        &["Proceed?", "01. Yes", "2. No", HINT],
    ] {
        assert!(prompt_parts(&lines(rows)).is_none(), "{rows:?}");
    }
}

#[test]
fn pos_a_prompt_gives_its_question_its_options_and_where_they_start() {
    let rows = lines(&[
        "text",
        "Proceed?",
        "\u{276f} 1. Yes",
        "  2. No,",
        "     not now",
        HINT,
    ]);
    let parts = prompt_parts(&rows).map(|p| (p.question, p.first, p.options));
    let options = vec![(1, "Yes".to_owned()), (2, "No, not now".to_owned())];
    assert_eq!(parts, Some(("Proceed?".to_owned(), 2, options)));
}

#[test]
fn neg_an_empty_label_or_a_number_and_a_dot_alone_refuses_the_prompt() {
    let rows = |last| {
        lines(&[
            "Proceed?",
            "\u{276f} 1. Yes",
            "  2. No",
            last,
            "Esc to cancel",
        ])
    };
    for last in [
        "  3.   ",
        "  3.",
        "3.",
        " \u{276f} 3.",
        "\u{276f} 3.",
        "  10.",
    ] {
        assert!(prompt_parts(&rows(last)).is_none(), "{last:?}");
    }
    let options = prompt_parts(&rows("     3.5 times")).map(|p| p.options);
    let expected = vec![(1, "Yes".to_owned()), (2, "No 3.5 times".to_owned())];
    assert_eq!(options, Some(expected));
}

// M4: lastNonBlank.

#[test]
fn pos_last_non_blank_returns_the_last_n_rows_oldest_first() {
    let rows = lines(&["a", "", "b", "  ", "cd", ""]);
    assert_eq!(last_non_blank(&rows, 2), ["b", "cd"]);
    assert_eq!(last_non_blank(&rows, 3), ["a", "b", "cd"]);
    assert_eq!(last_non_blank(&rows, 1), ["cd"]);
    assert_eq!(last_non_blank(&rows, 99), ["a", "b", "cd"]);
    assert_eq!(last_non_blank(&lines(&["  x  "]), 1), ["  x  "]);
}

#[test]
fn pos_the_prompt_window_is_the_last_prompt_rows() {
    let rows: Vec<String> = (0..PROMPT_ROWS + 5).map(|i| format!("row {i}")).collect();
    let got = window(&rows);
    assert_eq!(got.len(), PROMPT_ROWS);
    assert_eq!(got.first().map(String::as_str), Some("row 5"));
    assert_eq!(got.last(), rows.last());
}

#[test]
fn neg_last_non_blank_of_no_rows_asked_is_empty() {
    assert_eq!(last_non_blank(&lines(&["a", "b"]), 0), [] as [String; 0]);
}

#[test]
fn neg_empty_and_all_blank_rows_give_an_empty_list() {
    let none: [String; 0] = [];
    assert_eq!(last_non_blank(&[], 3), none);
    assert_eq!(last_non_blank(&lines(&["", " "]), 3), none);
    assert_eq!(last_non_blank(&lines(&["", "\u{a0}\u{feff}"]), 3), none);
}
