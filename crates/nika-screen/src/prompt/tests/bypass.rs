//! `bypass_window`: the named cases of the plan and map row M8. The bypass halves of the
//! screen-end cases are in `footer::tests::bypass`.

use super::{HINT, PROMPT, PROMPT_ROWS, read};
use crate::fixture::nudge::nudge_of;
use crate::fixture::screen_of;
use crate::fixture::subagents::{Subagents, agent, agents};
use crate::fixture::tasks::Tasks;
use crate::footer::{block_end, footer_end};
use crate::prompt::bypass_window;

fn flagged<S: AsRef<str>>(rows: &[S]) -> bool {
    bypass_window(&screen_of(rows))
}

fn owned(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| (*row).to_owned()).collect()
}

/// The auto-mode nudge above an input box of `box_rows` rows, over `mode_line`.
fn nudge(second: &str, box_rows: usize, mode_line: &str) -> Vec<String> {
    let mut inside = owned(&["\u{276f}"]);
    inside.extend((1..box_rows).map(|i| format!("  draft line {i}")));
    nudge_of(&inside, &[], mode_line)
        .into_iter()
        .map(|row| row.replace("    2. Not now", second))
        .collect()
}

fn question() -> Vec<String> {
    owned(&[
        "transcript line",
        "",
        "Which project should I open?",
        "",
        "\u{276f} 1. acme-api",
        "  2. Type something.",
        "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} Esc to cancel",
    ])
}

#[test]
fn pos_the_word_bypass_near_the_prompt_is_flagged() {
    let mut rows = owned(&PROMPT);
    rows[3] = "   2. Yes, and bypass permissions".to_owned();
    assert!(read(&rows).unwrap().bypass);
    assert!(flagged(&rows));
}

// Only the window at `block_end` sees the word.
#[test]
fn pos_a_nudge_cannot_hide_a_bypass_mode_line() {
    let line = "  -- INSERT -- \u{23f5}\u{23f5} bypass permissions on (shift+tab to cycle)";
    let rows = [nudge("    2. Not now", 1, line), agents(15)].concat();
    assert!(footer_end(&rows) < block_end(&rows));
    assert!(flagged(&rows));
}

// Only the window at `footer_end` sees the word: the box under the nudge pushes it out of the
// two others.
#[test]
fn pos_a_tall_box_under_a_nudge_cannot_hide_a_bypass_option() {
    let line = "  \u{23f5}\u{23f5} auto mode on";
    let rows = nudge("    2. Allow bypass", 20, line);
    assert!(footer_end(&rows) < block_end(&rows));
    assert!(flagged(&rows));
    assert!(!flagged(&nudge("    2. Not now", 20, line)));
}

// Only the window at the last row sees the word.
#[test]
fn pos_a_subagent_label_cannot_hide_a_bypass_option() {
    let tree = Subagents {
        agents: vec![agent("check the bypass settings")],
        ..Subagents::of(0)
    };
    let rows = [question(), tree.rows()].concat();
    assert!(flagged(&rows));
}

#[test]
fn pos_a_task_label_cannot_hide_a_bypass_option() {
    let labelled = Tasks {
        labels: vec!["Check the bypass settings"],
        ..Tasks::default()
    };
    let prompt = owned(&PROMPT);
    assert!(flagged(&[prompt.clone(), labelled.rows()].concat()));
    let mut option = prompt;
    option[3] = "   2. Yes, and bypass permissions".to_owned();
    let long = Tasks {
        doing: 0,
        open: 0,
        shown_done: PROMPT_ROWS,
        hidden_done: 0,
        ..Tasks::default()
    };
    let rows = [option.clone(), long.rows()].concat();
    assert_eq!(footer_end(&rows), option.len());
    assert!(flagged(&rows));
}

// M8.

#[test]
fn pos_the_word_in_any_row_of_the_window_is_found() {
    let filler: Vec<String> = (0..PROMPT_ROWS)
        .map(|i| format!("output row {i}"))
        .collect();
    let mut oldest = owned(&["Switch to bypass permissions mode?"]);
    oldest.extend_from_slice(&filler[1..]);
    assert!(flagged(&oldest));
    assert!(flagged(&[
        "old",
        "",
        "Yes, and BY-PASS permissions",
        "",
        ""
    ]));
    assert!(flagged(&["b y p a s s"]));
}

#[test]
fn neg_an_older_or_absent_word_is_not_found() {
    let filler: Vec<String> = (0..PROMPT_ROWS)
        .map(|i| format!("output row {i}"))
        .collect();
    let older = [owned(&["the word bypass"]), filler].concat();
    assert!(!flagged(&older));
    assert!(!flagged(&[
        "Do you want to proceed?",
        "1. Yes",
        "2. No",
        HINT
    ]));
    assert!(!flagged::<&str>(&[]));
}
