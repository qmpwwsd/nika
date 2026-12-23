//! M18: the auto-mode nudge, and the "Switch model?" question that shares its footer.

use super::builders::agents;
use super::{AUTO, BOX, end_row, join, last_row, lines, mode, window};
use crate::footer::{footer_end, last_non_blank, model_dialog_at, nudge_footer_at, prompt_parts};
use crate::mode::{Footer, Mode, footer_of};
use crate::text::mentions_bypass;

const TITLE: &str = "  Teach auto mode about your environment?";
const FOOT: &str = "  Enter to confirm \u{b7} Esc to cancel";
const MODE: &str = "  -- INSERT -- \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)";

fn rule() -> String {
    "\u{2500}".repeat(40)
}

/// The nudge above the input box. `inside` are the box rows, `status` the rows between the lower
/// rule and the mode line.
fn nudge_of(inside: &[String], status: &[String], mode_line: &str) -> Vec<String> {
    let rule = rule();
    let top = lines(&[
        "\u{23fa} All done.",
        "",
        &rule,
        TITLE,
        "",
        "  Auto mode works better when it knows your environment.",
        "",
        "  \u{276f} 1. Yes",
        "    2. Not now",
        "    3. Don't show again",
        "",
        FOOT,
        &rule,
    ]);
    [
        &top,
        inside,
        std::slice::from_ref(&rule),
        status,
        &[mode_line.to_owned()],
    ]
    .concat()
}

fn nudge() -> Vec<String> {
    nudge_of(&lines(&["\u{276f}"]), &[], MODE)
}

fn foot_at(rows: &[String]) -> Option<usize> {
    rows.iter().position(|row| row == FOOT)
}

/// The rows of a box layout, with `RULE` for a rule row.
fn layout(rows: &[&str]) -> Option<usize> {
    let rows: Vec<String> = rows
        .iter()
        .map(|row| row.replace("RULE", &rule()))
        .collect();
    nudge_footer_at(&rows)
}

#[test]
fn pos_the_nudge_footer_becomes_the_last_row() {
    let rows = nudge();
    assert_eq!(last_row(&rows), FOOT);
    assert_eq!(footer_of(&rows), Footer::Unknown);
    assert!(prompt_parts(&window(&rows)).is_none());
    assert_eq!(last_non_blank(&rows, 3).len(), 3);
    assert_eq!(nudge_footer_at(&rows), foot_at(&rows));
}

#[test]
fn pos_a_subagent_list_under_the_nudge_is_cut_first() {
    assert_eq!(last_row(&join(&nudge(), &agents(2))), FOOT);
}

#[test]
fn pos_a_nudge_above_a_tall_input_box_is_still_the_nudge() {
    for n in [1, 6, 10, 12, 20] {
        let mut inside = lines(&["\u{276f}"]);
        inside.extend((2..=n).map(|i| format!("  draft line {i}")));
        let rows = nudge_of(&inside, &[], MODE);
        assert_eq!(nudge_footer_at(&rows), foot_at(&rows), "{n} box rows");
        assert_eq!(last_row(&rows), FOOT, "{n} box rows");
        assert_eq!(footer_of(&rows), Footer::Unknown, "{n} box rows");
    }
}

#[test]
fn pos_a_status_line_of_up_to_three_rows_does_not_hide_the_nudge() {
    let box_row = lines(&["\u{276f}"]);
    let status =
        |n: usize| -> Vec<String> { (0..n).map(|i| format!("  acme-api  master {i}")).collect() };
    for n in [1, 2, 3] {
        let rows = nudge_of(&box_row, &status(n), MODE);
        assert_eq!(nudge_footer_at(&rows), foot_at(&rows), "{n}");
        assert_eq!(footer_of(&rows), Footer::Unknown, "{n}");
    }
    assert_eq!(nudge_footer_at(&nudge_of(&box_row, &status(4), MODE)), None);
}

#[test]
fn neg_nudge_rows_quoted_in_a_prompt_preview_cut_nothing() {
    let rows = lines(&[
        "Bash command",
        "",
        "  echo 'quoted dialog'",
        "  Teach auto mode about your environment?",
        "  Enter to confirm \u{b7} Esc to cancel",
        "",
        "Do you want to proceed?",
        "\u{276f} 1. Yes",
        "  2. Yes, and switch to bypass permissions",
        "  3. No",
        "Esc to cancel",
    ]);
    assert_eq!(nudge_footer_at(&rows), None);
    assert_eq!(last_row(&rows), "Esc to cancel");
    assert!(prompt_parts(&window(&rows)).is_some());
}

#[test]
fn neg_nudge_rows_quoted_above_a_question_cut_nothing() {
    let ask = "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel";
    let rule = rule();
    let rows = lines(&[
        "\u{23fa} The dialog reads:",
        TITLE,
        FOOT,
        "",
        &rule,
        "Which mode should I use?",
        "",
        "\u{276f} 1. bypass permissions",
        "    Skip every check.",
        "  2. Type something.",
        &rule,
        "  3. Chat about this",
        "",
        ask,
    ]);
    assert_eq!(nudge_footer_at(&rows), None);
    assert_eq!(last_row(&rows), ask);
    assert_eq!(footer_of(&rows), Footer::Unknown);
}

#[test]
fn neg_a_bypass_mode_line_under_a_nudge_is_outside_the_cut_window() {
    let line = "  -- INSERT -- \u{23f5}\u{23f5} bypass permissions on (shift+tab to cycle)";
    let rows = nudge_of(&lines(&["\u{276f}"]), &[], line);
    assert_eq!(nudge_footer_at(&rows), foot_at(&rows));
    assert!(!mentions_bypass(&window(&rows).join(" ")));
}

#[test]
fn neg_the_pair_quoted_away_from_the_box_cuts_nothing() {
    let rule = rule();
    let rows = lines(&[
        "\u{23fa} I saw this dialog:",
        TITLE,
        FOOT,
        "\u{23fa} Anyway, all done.",
        "",
        &rule,
        "\u{276f}",
        &rule,
        MODE,
    ]);
    assert_eq!(nudge_footer_at(&rows), None);
    assert_eq!(last_row(&rows), MODE);
    assert_eq!(footer_of(&rows), mode(Mode::Auto));
    assert!(prompt_parts(&window(&rows)).is_none());
}

#[test]
fn neg_the_pair_is_a_nudge_only_above_the_box_that_ends_the_screen() {
    let (t, f, p) = (TITLE, FOOT, "\u{276f}");
    assert_eq!(layout(&[t, f, "RULE", p, "RULE", MODE]), Some(1));
    assert_eq!(layout(&[t, f, "RULE", p, "RULE", "junk"]), None);
    assert_eq!(layout(&[t, f, "RULE", p, "RULE", MODE, "junk"]), None);
    assert_eq!(layout(&[t, f, p, "RULE", MODE]), None);
    assert_eq!(layout(&[t, f, "RULE", p, MODE]), None);
    assert_eq!(
        layout(&[t, f, "a row between", "RULE", p, "RULE", MODE]),
        None
    );
    assert_eq!(
        layout(&[t, "a row between", f, "RULE", p, "RULE", MODE]),
        Some(2)
    );
    assert_eq!(layout(&[f, "RULE", p, "RULE", MODE]), None);
    assert_eq!(
        layout(&[t, f, "", "", "RULE", p, "", "RULE", MODE]),
        Some(1)
    );
    assert_eq!(layout(&[t, f, "  RULE", p, "  RULE", MODE]), None);
}

#[test]
fn neg_the_title_or_the_footer_alone_or_too_far_apart_is_an_ordinary_screen() {
    for gone in [FOOT, TITLE] {
        let rows: Vec<String> = nudge().into_iter().filter(|row| row != gone).collect();
        assert_eq!(footer_of(&rows), mode(Mode::Auto), "{gone}");
    }
    let apart = |n: usize| {
        let between: Vec<String> = (0..n).map(|i| format!("  row {i}")).collect();
        let rule = rule();
        let under = lines(&[FOOT, &rule, "\u{276f}", &rule, MODE]);
        join(&join(&lines(&[TITLE]), &between), &under)
    };
    assert_eq!(footer_of(&apart(12)), mode(Mode::Auto));
    assert_eq!(nudge_footer_at(&apart(12)), None);
    assert_eq!(nudge_footer_at(&apart(7)), Some(8));
    assert_eq!(nudge_footer_at(&apart(8)), None);
    assert_eq!(nudge_footer_at(&lines(&["a", "b"])), None);
    assert_eq!(nudge_footer_at(&[]), None);
}

#[test]
fn neg_the_folder_trust_dialog_is_not_the_nudge() {
    let trust = lines(&[
        "Do you trust the files in this folder?",
        "",
        "\u{276f} 1. Yes, proceed",
        "  2. No, exit",
        "",
        "  Enter to confirm \u{b7} Esc to cancel",
    ]);
    assert_eq!(last_row(&trust), FOOT);
    assert_eq!(nudge_footer_at(&trust), None);
    assert!(prompt_parts(&window(&trust)).is_none());
}

#[test]
fn neg_an_idle_screen_and_a_prompt_read_as_before() {
    let idle = lines(&["transcript", BOX[0], BOX[1], AUTO]);
    assert_eq!(footer_of(&idle), mode(Mode::Auto));
    assert_eq!(
        last_non_blank(&idle, 2).first().map(String::as_str),
        Some(BOX[1])
    );
    let prompt = lines(&[
        "Do you want to proceed?",
        "\u{276f} 1. Yes",
        "  2. No",
        "Esc to cancel",
    ]);
    let question = prompt_parts(&window(&prompt)).map(|p| p.question);
    assert_eq!(question.as_deref(), Some("Do you want to proceed?"));
}

// The "Switch model?" question: the readers of Task 7 decide on it, this finds its footer.

fn switch(rule_row: &str, under: &[&str]) -> Vec<String> {
    let top = lines(&[
        "text",
        rule_row,
        "Switch model?",
        "  body",
        "\u{276f} 1. Yes",
        "  2. No",
        FOOT,
    ]);
    join(&top, &lines(under))
}

#[test]
fn pos_the_switch_model_question_is_found_on_both_paths() {
    let rule = rule();
    let high = "\u{2594}".repeat(40);
    let boxed = [rule.as_str(), "\u{276f}", rule.as_str(), MODE];
    for rows in [switch(&rule, &boxed), switch(&high, &[])] {
        let found = model_dialog_at(&rows).map(|d| (d.foot, d.title, d.rule));
        assert_eq!(found, Some((6, 2, Some(1))), "{rows:?}");
        assert_eq!(footer_end(&rows), 7);
        assert_eq!(end_row(&rows), FOOT);
    }
}

#[test]
fn neg_a_mixed_or_missing_rule_leaves_the_question_without_one() {
    let mixed = "\u{2500}\u{2500}\u{2594}\u{2594}";
    for row in [mixed, "\u{2500}", "text"] {
        let found = model_dialog_at(&switch(row, &[])).map(|d| d.rule);
        assert_eq!(found, Some(None), "{row}");
    }
}

#[test]
fn neg_text_under_the_footer_or_no_title_is_no_model_question() {
    let rule = rule();
    assert!(model_dialog_at(&switch(&rule, &["a later row"])).is_none());
    let untitled = lines(&["text", "Switch model? now", FOOT]);
    assert!(model_dialog_at(&untitled).is_none());
}
