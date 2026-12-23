//! `taskMisfits` of `test/helpers.js`: screens that look like a task block and are none.

use super::builders::{Claim, Rule, Subagents, Tasks};
use super::{PLAN, lines};

type Named = Vec<(&'static str, Vec<String>)>;

/// `dialog` followed by the block.
fn with_block(dialog: &[String], tasks: &Tasks) -> Vec<String> {
    [dialog, &tasks.rows()].concat()
}

/// The same with a change made to the rows; `head` is the header's row.
fn edited(
    dialog: &[String],
    tasks: &Tasks,
    change: impl FnOnce(&mut Vec<String>, usize),
) -> Vec<String> {
    let mut rows = with_block(dialog, tasks);
    let head = rows.iter().position(|row| row.contains("tasks (")).unwrap();
    change(&mut rows, head);
    rows
}

/// The block with a change made to its builder.
fn changed(dialog: &[String], base: &Tasks, change: fn(&mut Tasks)) -> Vec<String> {
    let mut tasks = base.clone();
    change(&mut tasks);
    with_block(dialog, &tasks)
}

/// Header numbers that do not add up with the rows.
fn claim_misfits(dialog: &[String], base: &Tasks) -> Named {
    let of = |change| changed(dialog, base, change);
    vec![
        ("the total", of(|t| t.claim.total = Some(8))),
        (
            "the done count",
            of(|t| (t.claim.done, t.claim.total) = (Some(6), Some(8))),
        ),
        (
            "the in-progress count",
            of(|t| (t.claim.doing, t.claim.total) = (Some(2), Some(8))),
        ),
        (
            "the open count",
            of(|t| (t.claim.open, t.claim.total) = (Some(2), Some(8))),
        ),
        (
            "the hidden in-progress count",
            of(|t| {
                t.hidden_doing = 2;
                (t.claim.doing, t.claim.total) = (Some(4), Some(10));
            }),
        ),
        (
            "the hidden pending count",
            of(|t| {
                t.hidden_open = 2;
                (t.claim.open, t.claim.total) = (Some(4), Some(10));
            }),
        ),
    ]
}

/// Headers that no block has.
fn head_misfits(dialog: &[String], base: &Tasks) -> Named {
    let of = |change| changed(dialog, base, change);
    vec![
        (
            "total 0",
            of(|t| (t.doing, t.open, t.shown_done, t.hidden_done) = (0, 0, 0, 0)),
        ),
        (
            "an overflow row and no task row",
            of(|t| (t.doing, t.open, t.shown_done) = (0, 0, 0)),
        ),
        (
            "the header says 0 in progress",
            of(|t| {
                (t.doing, t.open, t.hidden_done) = (0, 2, 0);
                t.head = Some("  4 tasks (2 done, 0 in progress, 2 open)".to_owned());
            }),
        ),
        (
            "the header says 1 task",
            of(|t| {
                (t.doing, t.open, t.shown_done, t.hidden_done) = (0, 0, 1, 0);
                t.head = Some("  1 task (1 done, 0 open)".to_owned());
            }),
        ),
    ]
}

/// The block in another place.
fn place_misfits(dialog: &[String], base: &Tasks) -> Named {
    let of = |change| changed(dialog, base, change);
    let note = |offset: usize| {
        edited(dialog, base, move |rows, head| {
            "  a note".clone_into(&mut rows[head - offset]);
        })
    };
    let unnamed = Tasks {
        rule: Rule::None,
        ..base.clone()
    };
    let above_unnamed = edited(dialog, &unnamed, |rows, head| {
        rows.insert(head, String::new());
        rows.insert(head, "  a note".to_owned());
    });
    vec![
        ("two blank rows under the rule", of(|t| t.gap = 2)),
        ("no blank row under the rule", of(|t| t.gap = 0)),
        (
            "unnamed with no blank row",
            of(|t| (t.rule, t.blank) = (Rule::None, Some(0))),
        ),
        ("an indented rule row", of(|t| t.rule = Rule::Indented)),
        ("a text row for the blank row", note(1)),
        ("a text row for the rule row", note(2)),
        ("a text row above an unnamed block", above_unnamed),
    ]
}

/// Single rows of the block that are not a task row.
fn row_misfits(dialog: &[String], base: &Tasks) -> Named {
    let row_at = |text: &'static str| {
        edited(dialog, base, |rows, head| {
            text.clone_into(&mut rows[head + 1]);
        })
    };
    let insert_at = |offset: usize, text: &'static str| {
        edited(dialog, base, |rows, head| {
            rows.insert(head + offset, text.to_owned());
        })
    };
    vec![
        ("an unknown glyph", insert_at(2, "  \u{25cf} Another thing")),
        (
            "a task row indented by four",
            row_at("    \u{25fc} Draft the outline"),
        ),
        (
            "a task row indented by one",
            row_at(" \u{25fc} Draft the outline"),
        ),
        (
            "a task row indented by three",
            row_at("   \u{25fc} Draft the outline"),
        ),
        ("a glyph row without a label", row_at("  \u{25fc} ")),
        (
            "a second row under a task",
            insert_at(2, "    rest of the label"),
        ),
        (
            "a notice between the tasks",
            insert_at(3, "  A notice from the shell"),
        ),
    ]
}

/// Misfits of the overflow row.
fn overflow_misfits(dialog: &[String], base: &Tasks) -> Named {
    let text = |hidden_done, hidden_open, hidden_text| {
        let tasks = Tasks {
            hidden_done,
            hidden_open,
            hidden_text: Some(hidden_text),
            ..base.clone()
        };
        with_block(dialog, &tasks)
    };
    let mut unknown = with_block(dialog, base);
    *unknown.last_mut().unwrap() = "   \u{2026} +3 finished".to_owned();
    let longer = Tasks {
        shown_done: 3,
        ..base.clone()
    };
    let mut not_last = with_block(dialog, &longer);
    let moved = not_last.remove(not_last.len() - 2);
    not_last.push(moved);
    let mut claimed = base.clone();
    claimed.claim = Claim {
        total: Some(10),
        done: Some(8),
        ..Claim::default()
    };
    let again = lines(&["   \u{2026} +3 completed"]);
    let two = [with_block(dialog, &claimed), again].concat();
    vec![
        ("an unknown state", unknown),
        ("another order", text(3, 1, "3 completed, 1 pending")),
        ("a zero count", text(3, 0, "0 pending, 3 completed")),
        ("a state twice", text(1, 0, "2 completed, 1 completed")),
        ("text after the last part", text(3, 0, "3 completed soon")),
        (
            "parts joined by a space",
            text(3, 1, "1 pending 3 completed"),
        ),
        ("the overflow row is not last", not_last),
        ("two overflow rows", two),
    ]
}

/// The rule row of a block, alone.
fn lone_rule(cols: usize) -> Vec<String> {
    let tasks = Tasks {
        cols,
        ..Tasks::bare()
    };
    tasks.rows().into_iter().take(1).collect()
}

/// The block and the rule row among the other rows of a screen.
fn around_misfits(dialog: &[String], base: &Tasks) -> Named {
    let cols = base.cols;
    let block = base.rows();
    let under_mode = lines(&["transcript line", "\u{2502} > \u{2502}", PLAN]);
    let under_cancel = lines(&["transcript line", "Esc to cancel \u{b7} Tab to amend"]);
    let subagents = Subagents {
        cols,
        ..Subagents::of(2)
    }
    .rows();
    let rule = lone_rule(cols);
    let note = lines(&["  a note"]);
    let later = lines(&["\u{23fa} A later message."]);
    let unnamed = Tasks {
        rule: Rule::None,
        ..base.clone()
    }
    .rows();
    let held = with_block(dialog, base);
    vec![
        (
            "a notice after the block",
            [&held[..], &lines(&["  A notice"])].concat(),
        ),
        (
            "a lone rule then a text row",
            [dialog, &rule, &note].concat(),
        ),
        ("two rule rows", [dialog, &rule, &rule].concat()),
        (
            "the block under a mode line",
            [&under_mode[..], &block].concat(),
        ),
        (
            "a lone rule under a mode line",
            [&under_mode[..], &rule].concat(),
        ),
        (
            "Esc to cancel with no prompt",
            [&under_cancel[..], &block].concat(),
        ),
        (
            "subagents below the block",
            [&held[..], &subagents].concat(),
        ),
        (
            "the block below subagents",
            [dialog, &subagents, &block].concat(),
        ),
        (
            "an unnamed block below subagents",
            [dialog, &subagents, &unnamed].concat(),
        ),
        (
            "the block above a real box",
            [&held[..], &later, &under_mode].concat(),
        ),
    ]
}

/// Screens with a block or a rule row that must not be cut: `footer_end` stays at the last row.
pub(super) fn task_misfits(dialog: &[String], cols: usize) -> Named {
    let base = Tasks {
        cols,
        ..Tasks::default()
    };
    [
        claim_misfits(dialog, &base),
        head_misfits(dialog, &base),
        place_misfits(dialog, &base),
        row_misfits(dialog, &base),
        overflow_misfits(dialog, &base),
        around_misfits(dialog, &base),
    ]
    .concat()
}
