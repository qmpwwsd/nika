//! M19: the task list and the lone rule row under a dialog or a permission prompt (2.1.325).

use super::builders::{Claim, Rule, Tasks, task_screen};
use super::misfits::task_misfits;
use super::{BOX, PLAN, footer_of, join, last_row, lines, mode, window};
use crate::footer::{footer_end, nudge_footer_at, prompt_parts};
use crate::mode::{Footer, Mode};
use crate::text::mentions_bypass;

pub(super) const ONE: &str =
    "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel";
pub(super) const MANY: &str =
    "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} Esc to cancel";
const INSERT: &str = "-- INSERT -- \u{b7} Enter to select \u{b7} Tab/Arrow keys to navigate \
                      \u{b7} ctrl+g to edit in Vim";
const CTRL: &str = "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} ctrl+g to edit in Vim";
const PLAN_END: &str = "   ctrl+g to edit in Vim \u{b7} <plans>/demo-api.md";
const PROMPT_END: &str = "Esc to cancel \u{b7} Tab to amend";

pub(super) fn body(end: &str) -> Vec<String> {
    lines(&[
        "transcript line",
        "",
        "Which project should I open?",
        "",
        "\u{276f} 1. acme-api",
        "  2. Type something.",
        end,
    ])
}

/// The permission prompt of spike S-F13, made-up text.
pub(super) fn prompt() -> Vec<String> {
    lines(&[
        &"\u{2500}".repeat(128),
        " Bash command",
        "",
        "   make a made-up file",
        &"\u{254c}".repeat(74),
        " Do you want to proceed?",
        " \u{276f} 1. Yes",
        "   2. Yes, and always allow access to <dir> from this project",
        "   3. Yes, and switch to auto mode \u{b7} auto mode handles these prompts for you",
        "   4. No",
        "",
        &format!(" {PROMPT_END}"),
    ])
}

/// Every anchor a block may hang under.
pub(super) fn screens() -> Vec<(&'static str, Vec<String>)> {
    vec![
        ("one tab", body(ONE)),
        ("several tabs", body(MANY)),
        ("insert", body(INSERT)),
        ("editor hint", body(CTRL)),
        ("review", body("  2. Cancel")),
        ("review with the pointer", body("\u{276f} 2. Cancel")),
        ("plan", body(PLAN_END)),
        ("permission prompt", prompt()),
    ]
}

/// The lone rule row, plain or labelled.
fn lone_rule(rule: Rule) -> Vec<String> {
    let rows = Tasks {
        rule,
        ..Tasks::bare()
    }
    .rows();
    rows[..1].to_vec()
}

#[test]
fn pos_footer_end_is_the_last_row_of_the_dialog_under_the_block() {
    for (name, dialog) in screens() {
        for named in [true, false] {
            for blank in [usize::from(!named), 3, 11] {
                let tasks = Tasks {
                    blank: Some(blank),
                    ..Tasks::named(named)
                };
                let rows = join(&dialog, &tasks.rows());
                assert_eq!(footer_end(&rows), dialog.len(), "{name} {named} {blank}");
                assert_eq!(last_row(&rows), last_row(&dialog), "{name}");
            }
        }
    }
}

#[test]
fn pos_the_same_on_whole_screens_of_45_and_60_rows() {
    for (name, dialog) in screens() {
        for rows in [45, 60] {
            for named in [true, false] {
                let screen = task_screen(&dialog, rows, named);
                assert_eq!(screen.len(), rows, "{name}");
                assert_eq!(footer_end(&screen), 12 + dialog.len(), "{name} {rows}");
            }
        }
    }
}

#[test]
fn pos_a_lone_rule_row_under_the_dialog_is_left_out() {
    for (name, dialog) in screens() {
        for rule in [Rule::Labelled, Rule::Plain] {
            for blank in [0, 2, 10] {
                let blanks = vec![String::new(); blank];
                let rows = join(&join(&dialog, &blanks), &lone_rule(rule));
                assert_eq!(footer_end(&rows), dialog.len(), "{name} {blank}");
                let rows = join(&rows, &lines(&["", ""]));
                assert_eq!(footer_end(&rows), dialog.len(), "{name} {blank}");
            }
        }
    }
}

/// The block shapes of the spike.
fn shapes() -> Vec<(&'static str, Tasks)> {
    let base = Tasks::default;
    let shown = |doing, open, shown_done, hidden_done| Tasks {
        doing,
        open,
        shown_done,
        hidden_done,
        ..base()
    };
    let hidden = |hidden_doing, hidden_open, hidden_done| Tasks {
        hidden_doing,
        hidden_open,
        hidden_done,
        ..base()
    };
    let header = |doing| Tasks {
        claim: Claim {
            total: Some(5),
            done: Some(3),
            doing,
            open: Some(if doing.is_some() { 1 } else { 2 }),
        },
        ..Tasks::bare()
    };
    vec![
        ("plain block", base()),
        ("1 tasks, in progress", shown(1, 0, 0, 0)),
        ("1 tasks, done", shown(0, 0, 1, 0)),
        ("all done, overflow", shown(0, 0, 5, 3)),
        ("no overflow row", hidden(0, 0, 0)),
        ("overflow: in progress", hidden(2, 0, 0)),
        ("overflow: pending", hidden(0, 2, 0)),
        ("overflow: completed", hidden(0, 0, 4)),
        ("overflow: in progress and pending", hidden(1, 2, 0)),
        ("overflow: pending and completed", hidden(0, 2, 3)),
        ("overflow: all three", hidden(1, 2, 3)),
        ("header only", header(None)),
        ("header only, in progress", header(Some(1))),
        (
            "mixed order",
            Tasks {
                order: Some("xdxoxo"),
                hidden_done: 1,
                ..base()
            },
        ),
        ("only open", shown(0, 3, 0, 0)),
        ("long list", shown(3, 2, 5, 1234)),
        (
            "labels with suffixes",
            Tasks {
                labels: vec![
                    "A label that was cut by Claude\u{2026}",
                    "Review the notes \u{203a} blocked by #1, #2",
                    "Tidy the folders (@robin)",
                    "\u{25fc} \u{2714} \u{25fb} inside the label",
                ],
                ..base()
            },
        ),
    ]
}

#[test]
fn pos_the_block_shapes_of_the_spike_are_cut() {
    let dialog = body(MANY);
    for (name, shape) in shapes() {
        for named in [true, false] {
            let tasks = Tasks {
                rule: Tasks::named(named).rule,
                ..shape.clone()
            };
            let rows = join(&dialog, &tasks.rows());
            assert_eq!(footer_end(&rows), dialog.len(), "{name} {named}");
        }
    }
}

#[test]
fn pos_padded_and_trailing_blank_rows_change_nothing() {
    let dialog = body(ONE);
    let block = Tasks {
        cols: 64,
        doing: 1,
        open: 0,
        shown_done: 4,
        hidden_done: 12,
        ..Tasks::default()
    }
    .rows();
    let rows = join(&dialog, &block);
    assert_eq!(footer_end(&rows), dialog.len());
    let padded: Vec<String> = rows.iter().map(|row| format!("{row:<64}")).collect();
    assert_eq!(footer_end(&padded), dialog.len());
    for tail in [lines(&["", ""]), lines(&[&" ".repeat(64)])] {
        assert_eq!(footer_end(&join(&rows, &tail)), dialog.len());
    }
}

#[test]
fn pos_every_reader_sees_the_last_row_of_the_dialog() {
    for (name, dialog) in screens() {
        for named in [true, false] {
            let rows = join(&dialog, &Tasks::named(named).rows());
            assert_eq!(window(&rows), window(&dialog), "{name}");
            assert_eq!(footer_of(&rows), footer_of(&dialog), "{name}");
            assert_eq!(nudge_footer_at(&rows), None, "{name}");
        }
    }
}

/// What the permission prompt reads as.
fn read(rows: &[String]) -> Option<(String, Vec<(u8, String)>)> {
    prompt_parts(&window(rows)).map(|p| (p.question, p.options))
}

#[test]
fn pos_the_permission_prompt_reads_the_same_with_the_block() {
    let plain = read(&prompt());
    let numbers = plain.as_ref().map(|p| p.1.iter().map(|o| o.0).collect());
    assert_eq!(numbers, Some(vec![1, 2, 3, 4]));
    assert_eq!(
        plain.as_ref().map(|p| p.0.as_str()),
        Some("Do you want to proceed?")
    );
    for named in [true, false] {
        for blank in [usize::from(!named), 3] {
            let tasks = Tasks {
                blank: Some(blank),
                ..Tasks::named(named)
            };
            assert_eq!(read(&join(&prompt(), &tasks.rows())), plain);
        }
    }
}

#[test]
fn neg_a_task_label_that_mentions_bypass_is_outside_the_cut_window() {
    let labelled = Tasks {
        labels: vec!["Check the bypass settings"],
        ..Tasks::default()
    };
    for (name, dialog) in screens() {
        let rows = join(&dialog, &labelled.rows());
        assert_eq!(footer_end(&rows), dialog.len(), "{name}");
        assert!(!mentions_bypass(&window(&rows).join(" ")), "{name}");
    }
}

#[test]
fn pos_a_bypass_mention_that_only_the_cut_window_reaches_is_in_it() {
    let mut dialog = lines(&["Which mode should I use?", "\u{276f} 1. bypass permissions"]);
    dialog.extend((0..8).map(|i| format!("  {}. Option {}", i + 3, i + 3)));
    dialog.extend(lines(&["", MANY]));
    let rows = join(&dialog, &Tasks::default().rows());
    let live: Vec<&String> = rows.iter().filter(|row| !row.trim().is_empty()).collect();
    let at = live.iter().position(|row| row.contains("bypass"));
    assert!(at.is_some_and(|at| live.len() - at > 15));
    assert!(mentions_bypass(&window(&rows).join(" ")));
}

#[test]
fn neg_no_other_shape_of_a_block_is_cut() {
    for cols in [64, 120] {
        for (name, rows) in task_misfits(&body(MANY), cols) {
            assert_eq!(footer_end(&rows), rows.len(), "{name} / {cols}");
        }
    }
}

#[test]
fn neg_the_same_misfits_under_every_other_anchor_are_not_cut() {
    for (label, dialog) in screens() {
        for (name, rows) in task_misfits(&dialog, 120) {
            assert_eq!(footer_end(&rows), rows.len(), "{label}: {name}");
        }
    }
}

#[test]
fn neg_other_footers_are_no_anchors() {
    let block = Tasks::default().rows();
    for foot in [
        "Enter to confirm \u{b7} Esc to cancel",
        "  2. No",
        "Do you want to proceed?",
        "1. Submit answers",
    ] {
        let rows = join(&body(foot), &block);
        assert_eq!(footer_end(&rows), rows.len(), "{foot}");
    }
    for foot in [PROMPT_END, "Esc to cancel"] {
        for top in [
            &["transcript line", "a message"][..],
            &["Do you want to proceed?", "\u{276f} 1. Yes"],
            &["Some text", "\u{276f} 1. Yes", "  2. No"],
        ] {
            let rows = join(&join(&lines(top), &lines(&[foot])), &block);
            assert_eq!(footer_end(&rows), rows.len(), "{top:?} {foot}");
        }
    }
}

#[test]
fn neg_a_prompt_taller_than_its_window_has_no_block_cut_under_it() {
    let mut tall = lines(&["Do you want to proceed?", "\u{276f} 1. Yes"]);
    tall.extend(vec!["     more words of the label".to_owned(); 15]);
    tall.extend(lines(&["  2. No", "", &format!(" {PROMPT_END}")]));
    assert!(prompt_parts(&window(&tall)).is_none());
    assert!(prompt_parts(&window(&prompt())).is_some());
    for named in [true, false] {
        let rows = join(&tall, &Tasks::named(named).rows());
        assert_eq!(footer_end(&rows), rows.len(), "{named}");
    }
}

#[test]
fn neg_a_fake_footer_above_a_real_box_cuts_nothing() {
    let idle = lines(&["transcript line", BOX[0], BOX[1], super::AUTO]);
    let rows = join(&join(&body(MANY), &Tasks::default().rows()), &idle);
    assert_eq!(footer_end(&rows), rows.len());
    assert_eq!(footer_of(&rows), mode(Mode::Auto));
}

#[test]
fn neg_a_block_under_a_mode_line_changes_nothing() {
    let top = lines(&["transcript line", BOX[0], BOX[1], PLAN]);
    for tail in [
        Tasks::default().rows(),
        Tasks::named(false).rows(),
        lone_rule(Rule::Labelled),
    ] {
        let rows = join(&top, &tail);
        assert_eq!(footer_end(&rows), rows.len());
        assert_eq!(footer_of(&rows), Footer::Unknown);
    }
    assert_eq!(footer_of(&top), mode(Mode::Plan));
}
