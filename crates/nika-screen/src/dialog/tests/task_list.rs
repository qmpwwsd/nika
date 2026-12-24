//! Port map row G17 (`a task list under the dialog or the prompt`, F13-A): every dialog shape
//! reads the same with the block under it, and no misfit of the block makes a form.

use super::fixtures::{
    Ask, COLS, ask, at, checks, padded, read, read_at, reason, row_at, step, strings, texts_rows,
    trailing,
};
use super::plan_fixture::Plan;
use super::review_fixture::Review;
use crate::dialog::{Dialog, dialog};
use crate::draft::draft;
use crate::fixture::row;
use crate::fixture::tasks::{Tasks, task_screen};
use crate::footer::is_dialog_end;
use crate::footer::tests::misfits::task_misfits;
use crate::mode::{Footer, footer};
use crate::prompt::{bypass_window, permission_prompt};
use crate::screen::Row;

const PLAN_325: &str =
    "   ctrl+g to edit in Vim \u{b7} ~/.claude/plans/two-line-plan-calm-river.md";

fn plan_325() -> Vec<Row> {
    let mut parts = Plan::default().parts();
    parts.footer = texts_rows(&[PLAN_325]);
    parts.rows()
}

/// The dialog shapes: name, rows, and whether a misfit block under them is still on screen.
fn screens() -> Vec<(&'static str, Vec<Row>, bool)> {
    let one_tab = Ask {
        tabs: strings(&["Project"]),
        ..ask()
    };
    let insert = Ask {
        focus: 4,
        insert: true,
        ..ask()
    };
    let multi = Ask {
        tabs: strings(&["Tools", "Project"]),
        multi: true,
        options: checks(),
        ..ask()
    };
    let editor = Ask {
        focus: 4,
        ctrl: Some(true),
        ..ask()
    };
    vec![
        ("question (several tabs)", ask().rows(), false),
        ("question (one tab)", one_tab.rows(), false),
        ("question (vim insert)", insert.rows(), true),
        ("multi-select question", multi.rows(), false),
        ("question with the editor hint", editor.rows(), false),
        ("review", Review::default().rows(), false),
        ("plan approval", Plan::default().rows(), true),
        ("plan approval (2.1.325 footer)", plan_325(), true),
    ]
}

fn block_rows(tasks: &Tasks) -> Vec<Row> {
    tasks.rows().iter().map(|t| row(t)).collect()
}

fn lone_rule() -> Vec<Row> {
    block_rows(&Tasks::bare()).into_iter().take(1).collect()
}

fn tails() -> Vec<(&'static str, Vec<Row>)> {
    let unnamed = || Tasks::named(false);
    let mut late_rule = texts_rows(&["", "", ""]);
    late_rule.extend(lone_rule());
    vec![
        ("named", block_rows(&Tasks::default())),
        (
            "named, 11 blank rows",
            block_rows(&Tasks {
                blank: Some(11),
                ..Tasks::default()
            }),
        ),
        ("unnamed", block_rows(&unnamed())),
        (
            "unnamed, 10 blank rows",
            block_rows(&Tasks {
                blank: Some(10),
                ..unnamed()
            }),
        ),
        (
            "unnamed, 1 done task",
            block_rows(&Tasks {
                doing: 0,
                open: 0,
                shown_done: 1,
                hidden_done: 0,
                ..unnamed()
            }),
        ),
        (
            "all done with an overflow row",
            block_rows(&Tasks {
                doing: 0,
                open: 0,
                shown_done: 5,
                hidden_done: 3,
                ..Tasks::default()
            }),
        ),
        (
            "overflow of pending and in progress",
            block_rows(&Tasks {
                hidden_doing: 1,
                hidden_open: 2,
                hidden_done: 0,
                ..Tasks::default()
            }),
        ),
        ("a lone rule row", lone_rule()),
        ("a lone rule after blank rows", late_rule),
    ]
}

fn with(rows: &[Row], tail: &[Row]) -> Vec<Row> {
    [rows, tail].concat()
}

const BYPASS_LABEL: &str = "Check the bypass settings";

fn labelled() -> Vec<Row> {
    block_rows(&Tasks {
        labels: vec![BYPASS_LABEL],
        ..Tasks::default()
    })
}

fn prompt_screen() -> Vec<Row> {
    texts_rows(&[
        "Bash command",
        "",
        "  make a made-up file",
        "",
        "Do you want to proceed?",
        "\u{276f} 1. Yes",
        "  2. Yes, and always allow access to <dir> from this project",
        "  3. No",
        "",
        " Esc to cancel \u{b7} Tab to amend",
    ])
}

#[test]
fn pos_every_dialog_with_the_block_under_it_reads_as_the_same_step() {
    for (name, rows, _) in screens() {
        let plain = step(rows.clone());
        for (tail_name, tail) in tails() {
            assert_eq!(step(with(&rows, &tail)), plain, "{name} / {tail_name}");
        }
    }
}

#[test]
fn pos_padded_rows_and_trailing_blank_rows_read_the_same() {
    let plain = step(ask().rows());
    for tasks in [Tasks::default(), Tasks::named(false)] {
        let rows = padded(with(&ask().rows(), &block_rows(&tasks)), COLS);
        assert_eq!(step(rows), plain);
    }
    for tail in [block_rows(&Tasks::default()), lone_rule()] {
        assert_eq!(step(trailing(with(&ask().rows(), &tail), 2)), plain);
    }
}

#[test]
fn pos_the_2_1_325_plan_footer_is_a_dialog_end_and_the_plan_reads() {
    assert!(is_dialog_end(PLAN_325));
    assert!(matches!(read(plan_325()), Some(Dialog::Ready(_))));
}

#[test]
fn pos_the_dialog_is_on_screen_and_nothing_else_is() {
    for (name, rows, _) in screens() {
        for tail in [
            block_rows(&Tasks::default()),
            block_rows(&Tasks::named(false)),
            lone_rule(),
        ] {
            let screen = at(with(&rows, &tail), COLS);
            assert!(dialog(&screen).is_some(), "{name}");
            assert_eq!(permission_prompt(&screen), None, "{name}");
            assert_eq!(footer(&screen), Footer::Unknown, "{name}");
            assert!(draft(&screen).is_none(), "{name}");
        }
    }
}

#[test]
fn pos_a_permission_prompt_with_the_block_under_it_is_the_same_prompt_and_no_dialog() {
    let plain = permission_prompt(&at(prompt_screen(), COLS)).expect("a prompt");
    for (name, tail) in tails() {
        let screen = at(with(&prompt_screen(), &tail), COLS);
        assert_eq!(permission_prompt(&screen).as_ref(), Some(&plain), "{name}");
        assert_eq!(dialog(&screen), None, "{name}");
        assert!(!bypass_window(&screen), "{name}");
    }
}

#[test]
fn pos_a_task_label_that_mentions_bypass_sets_bypass() {
    for (name, rows, _) in screens() {
        assert!(step(with(&rows, &labelled())).bypass, "{name}");
        assert!(!step(with(&rows, &block_rows(&Tasks::default()))).bypass);
        assert!(!step(rows).bypass, "{name}");
    }
    let screen = at(with(&prompt_screen(), &labelled()), COLS);
    assert!(bypass_window(&screen));
    assert!(permission_prompt(&screen).is_some());
}

#[test]
fn pos_a_64_column_task_screen_gives_the_step_of_the_screen_without_the_block() {
    const NARROW: u16 = 64;
    for tabs in [vec!["Project"], vec!["Project", "Tools"]] {
        let shown = Ask {
            cols: NARROW,
            tabs: strings(&tabs),
            ..ask()
        }
        .rows();
        let texts: Vec<String> = shown.iter().map(Row::text).collect();
        let want = super::fixtures::step_at(shown.clone(), NARROW);
        for (height, named) in [(45, true), (45, false), (60, true), (60, false)] {
            let lead = task_screen(&texts, height, named);
            let block = Tasks {
                cols: usize::from(NARROW),
                doing: 1,
                open: 0,
                shown_done: 4,
                hidden_done: 12,
                ..Tasks::named(named)
            };
            // The dialog keeps its styled rows: only the older text and the block are plain.
            let mut screen: Vec<Row> = lead[..12].iter().map(|t| row(t)).collect();
            screen.extend(shown.iter().cloned());
            let gap = height - screen.len() - block.rows().len();
            screen.extend((0..gap).map(|_| row("")));
            screen.extend(block_rows(&block));
            assert_eq!(screen.len(), height);
            let mut got = super::fixtures::step_at(screen, NARROW);
            assert_eq!(got.top, want.top + 12, "{tabs:?} {height} {named}");
            assert!(!got.bypass);
            got.top = want.top;
            assert_eq!(got, want, "{tabs:?} {height} {named}");
        }
    }
}

#[test]
fn neg_odd_widths_under_a_task_block_never_panic() {
    let rows = with(&ask().rows(), &block_rows(&Tasks::default()));
    for cols in [0, 5, 64] {
        let _ = dialog(&at(rows.clone(), cols));
    }
}

#[test]
fn pos_an_unreadable_dialog_keeps_its_reason_with_the_block_under_it() {
    let wide = Ask {
        options: vec![
            super::fixtures::opt(&"a".repeat(usize::from(COLS) - 4), &["x"]),
            super::fixtures::opt("b", &["y"]),
        ],
        ..ask()
    }
    .rows();
    let mut no_strip = ask().rows();
    let strip = row_at(&no_strip, "Project");
    no_strip.remove(strip);
    let mut survey = texts_rows(&[
        "\u{25cf} How is Claude doing this session? (optional)",
        "  1: Bad    2: Fine    3: Good    0: Dismiss",
    ]);
    survey.extend(ask().rows());
    for (name, rows) in [("wide", wide), ("no strip", no_strip), ("survey", survey)] {
        let before = reason(rows.clone());
        assert!(before.is_some(), "{name}");
        for (tail_name, tail) in tails() {
            assert_eq!(
                read(with(&rows, &tail)),
                read(rows.clone()),
                "{name} / {tail_name}"
            );
        }
    }
}

const HERE: &str = "\u{1}dialog";

/// A misfit with the styled rows of the dialog in place of the marker.
fn styled(misfit: &[String], dialog_rows: &[Row]) -> Vec<Row> {
    let mut out = Vec::new();
    for text in misfit {
        if text == HERE {
            out.extend(dialog_rows.iter().cloned());
        } else {
            out.push(row(text));
        }
    }
    out
}

fn misfits() -> Vec<(&'static str, Vec<String>)> {
    task_misfits(&[HERE.to_owned()], usize::from(COLS))
}

#[test]
fn neg_a_block_or_rule_in_any_other_shape_is_never_a_form() {
    for (name, rows, on_screen) in screens() {
        for (bad, misfit) in misfits() {
            let shown = read_at(styled(&misfit, &rows), COLS);
            assert!(!matches!(shown, Some(Dialog::Ready(_))), "{name}: {bad}");
            if !on_screen {
                assert_eq!(shown, None, "{name}: {bad}");
            }
        }
    }
    for (bad, misfit) in misfits() {
        assert_eq!(read(styled(&misfit, &prompt_screen())), None, "{bad}");
    }
}

#[test]
fn neg_the_block_does_not_make_a_prompt_or_hide_one() {
    let no_prompt = texts_rows(&["transcript line", "Esc to cancel \u{b7} Tab to amend"]);
    let screen = at(with(&no_prompt, &block_rows(&Tasks::default())), COLS);
    assert_eq!(permission_prompt(&screen), None);
    assert_eq!(dialog(&screen), None);
    let gap = block_rows(&Tasks {
        gap: 2,
        ..Tasks::default()
    });
    assert_eq!(
        permission_prompt(&at(with(&prompt_screen(), &gap), COLS)),
        None
    );
}
