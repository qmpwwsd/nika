//! The `bypassWindow` halves of the cases of map rows M10, M11, M16 to M20: no cut shrinks
//! what the guard reads.

use super::builders::{Subagents, Tasks, agent, agents};
use super::subagents::head;
use super::task_list::{MANY, body, prompt, screens};
use super::task_list_v2::{dialogs, shown};
use super::waiting_rows::{LIVE, list, live, live_row, pill, waiting, waiting_row};
use super::{PROMPT_ROWS, dialogs as nudges, join, lines, window};
use crate::fixture::nudge::{nudge, nudge_of};
use crate::fixture::screen_of;
use crate::prompt::{bypass_window, permission_prompt};
use crate::text::mentions_bypass;

fn flagged(rows: &[String]) -> bool {
    bypass_window(&screen_of(rows))
}

const LABEL: &str = "check the bypass settings";

fn labelled_tree() -> Vec<String> {
    Subagents {
        agents: vec![agent(LABEL)],
        ..Subagents::of(0)
    }
    .rows()
}

// M10.

#[test]
fn neg_a_waiting_label_that_mentions_bypass_is_still_read() {
    let under = |row: &str| join(&head(&pill(1)), &list(&[row]));
    assert!(flagged(&under(&waiting_row("bypass the checks", 1))));
    assert!(!flagged(&under(&waiting())));
}

// M11.

#[test]
fn neg_an_activity_label_that_mentions_bypass_is_still_read() {
    let under = |row: &str| join(&head(LIVE), &list(&[row]));
    assert!(flagged(&under(&live_row(64, "bypass the checks"))));
    assert!(!flagged(&under(&live())));
}

// M16.

#[test]
fn pos_the_rows_of_a_dialog_are_read_with_and_without_a_subagent_list() {
    let ask = |first: &str| {
        lines(&[
            "transcript line",
            "Which mode should I use?",
            first,
            "  2. Type something.",
            "",
            MANY,
        ])
    };
    let rows = ask("\u{276f} 1. bypass permissions");
    assert!(flagged(&rows));
    assert!(flagged(&join(&rows, &agents(3))));
    assert!(!flagged(&ask("\u{276f} 1. plain")));
}

#[test]
fn neg_a_label_under_a_question_dialog_is_still_read() {
    let rows = join(&body(MANY), &labelled_tree());
    assert!(!mentions_bypass(&window(&rows).join(" ")));
    assert!(flagged(&rows));
    assert!(!flagged(&join(&body(MANY), &agents(2))));
}

// M17.

#[test]
fn pos_the_rows_of_a_step_with_a_wrapped_footer_are_read() {
    let step = |first: &str| {
        lines(&[
            "Which mode should I use?",
            first,
            "",
            "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} n to add notes \u{b7} Tab to switch questions \u{b7}",
            "Esc to cancel",
        ])
    };
    let rows = step("\u{276f} 1. bypass permissions");
    assert!(flagged(&rows));
    assert!(flagged(&join(&rows, &agents(2))));
    assert!(!flagged(&step("\u{276f} 1. plain")));
}

// M18.

#[test]
fn pos_the_rows_of_the_nudge_are_read() {
    let allowing: Vec<String> = nudge()
        .into_iter()
        .map(|row| row.replace("2. Not now", "2. Allow bypass"))
        .collect();
    assert!(flagged(&allowing));
    assert!(!flagged(&nudge()));
}

#[test]
fn neg_nudge_rows_quoted_in_a_prompt_preview_hide_nothing() {
    assert!(flagged(&nudges::quoted_in_preview()));
}

#[test]
fn neg_nudge_rows_quoted_above_a_question_hide_nothing() {
    assert!(flagged(&nudges::quoted_above_question()));
}

#[test]
fn neg_a_bypass_mode_line_under_a_nudge_is_read() {
    let line = "  -- INSERT -- \u{23f5}\u{23f5} bypass permissions on (shift+tab to cycle)";
    assert!(flagged(&nudge_of(&lines(&["\u{276f}"]), &[], line)));
    assert!(!flagged(&nudge()));
}

#[test]
fn neg_the_pair_quoted_away_from_the_box_flags_nothing() {
    assert!(!flagged(&nudges::quoted_away()));
}

// M19.

#[test]
fn pos_a_task_block_changes_neither_the_prompt_nor_its_sig_and_flags_nothing() {
    let read = |rows: &[String]| permission_prompt(&screen_of(rows));
    let plain = read(&prompt());
    assert!(plain.is_some());
    for named in [true, false] {
        for blank in [usize::from(!named), 3] {
            let tasks = Tasks {
                blank: Some(blank),
                ..Tasks::named(named)
            };
            let rows = join(&prompt(), &tasks.rows());
            assert_eq!(read(&rows), plain, "{named} {blank}");
            assert!(!flagged(&rows), "{named} {blank}");
        }
    }
}

#[test]
fn pos_a_task_label_that_mentions_bypass_is_read_under_every_anchor() {
    let labelled = Tasks {
        labels: vec!["Check the bypass settings"],
        ..Tasks::default()
    };
    for (name, dialog) in screens() {
        let rows = join(&dialog, &labelled.rows());
        assert!(!mentions_bypass(&window(&rows).join(" ")), "{name}");
        assert!(flagged(&rows), "{name}");
        assert!(!flagged(&join(&dialog, &Tasks::default().rows())), "{name}");
    }
}

#[test]
fn pos_a_mention_that_only_a_cut_window_reaches_is_found() {
    let mut dialog = lines(&["Which mode should I use?", "\u{276f} 1. bypass permissions"]);
    dialog.extend((0..8).map(|i| format!("  {}. Option {}", i + 3, i + 3)));
    dialog.extend(lines(&["", MANY]));
    let rows = join(&dialog, &Tasks::default().rows());
    let live: Vec<&String> = rows.iter().filter(|row| !row.trim().is_empty()).collect();
    let at = live.iter().position(|row| row.contains("bypass"));
    assert!(at.is_some_and(|at| live.len() - at > PROMPT_ROWS));
    assert!(flagged(&rows));
}

// M20.

#[test]
fn pos_the_2_1_326_block_flags_only_a_label_that_mentions_bypass() {
    for (name, dialog) in dialogs() {
        for tail in shown(2, 1, 2).hiding(0, 1, 3).forms() {
            assert!(!flagged(&join(&dialog, &tail)), "{name}");
        }
    }
    let mut labelled = shown(1, 1, 2);
    labelled.rest.labels = vec!["Check the bypass settings"];
    assert!(flagged(&join(&prompt(), &labelled.rows())));
}
