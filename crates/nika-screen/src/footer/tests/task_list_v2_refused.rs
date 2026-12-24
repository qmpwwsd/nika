//! M20, the screens of the 2.1.326 form that are not cut.

use super::builders::{Rule, Subagents, Tasks};
use super::task_list_v2::{V2, cut_both, kept_both, kept_under, shown};
use super::{BOX, PLAN, footer_of, join, lines};
use crate::footer::footer_end;
use crate::mode::Footer;

const NOTE: &str = "  A notice from the shell";

#[test]
fn neg_no_other_header_of_the_new_form_is_cut() {
    for (name, v2) in [
        (
            "1/2 task done",
            shown(1, 0, 1).head("  1/2 task done \u{b7} 1 in progress"),
        ),
        ("0/1 tasks done", shown(0, 1, 0).head("  0/1 tasks done")),
        ("1/1 tasks done", shown(0, 0, 1).head("  1/1 tasks done")),
        ("3/9 task done", shown(0, 6, 3).head("  3/9 task done")),
        (
            "0 in progress, with rows",
            shown(0, 2, 1).head("  1/3 tasks done \u{b7} 0 in progress"),
        ),
    ] {
        kept_both(name, &v2);
    }
    for head in [
        "  3/4 tasks done \u{b7} 2 in progress",
        "  5/4 tasks done",
        "  1/3 tasks done \u{b7} 0 in progress",
        "  0/0 tasks done",
        "  0/0 task done",
        "  1/2 task done",
        "  0/1 tasks done",
        " 3/9 tasks done",
        "   3/9 tasks done",
        "3/9 tasks done",
        "  3/9 tasks done, 1 in progress",
        "  3/9 tasks done \u{b7} 1 in progress \u{b7} 5 open",
        "  3 of 9 tasks done",
        "  10000/10000 tasks done",
        "  -1/3 tasks done",
    ] {
        kept_both(head, &shown(0, 0, 0).head(head));
    }
}

#[test]
fn neg_no_other_overflow_row_of_the_new_form_is_cut() {
    for (hid, more) in [
        ((0, 1, 1), "  \u{2026} +2 task (1 open, 1 done)"),
        ((0, 0, 1), "  \u{2026} +1 tasks (1 done)"),
        ((0, 1, 3), "  \u{2026} +5 tasks (1 open, 3 done)"),
        ((0, 1, 3), "  \u{2026} +3 tasks (1 open, 3 done)"),
        ((0, 1, 3), "  \u{2026} +04 tasks (1 open, 3 done)"),
        ((0, 0, 3), "  \u{2026} +0 tasks (3 done)"),
        ((0, 1, 3), "  \u{2026} +4 tasks (3 done, 1 open)"),
        ((1, 1, 0), "  \u{2026} +2 tasks (1 open, 1 in progress)"),
        ((1, 0, 1), "  \u{2026} +2 tasks (1 done, 1 in progress)"),
        ((0, 2, 0), "  \u{2026} +2 tasks (1 open, 1 open)"),
        (
            (2, 0, 0),
            "  \u{2026} +2 tasks (1 in progress, 1 in progress)",
        ),
        ((0, 0, 2), "  \u{2026} +2 tasks (1 done, 1 done)"),
        ((0, 0, 3), "  \u{2026} +3 tasks (0 open, 3 done)"),
        ((0, 0, 3), "  \u{2026} +3 tasks (0 in progress, 3 done)"),
        ((0, 3, 0), "  \u{2026} +3 tasks (3 open, 0 done)"),
        ((0, 1, 3), "  \u{2026} +4 tasks (1 pending, 3 completed)"),
        ((0, 0, 3), "  \u{2026} +3 tasks (3 completed)"),
        ((0, 3, 0), "  \u{2026} +3 tasks (3 pending)"),
        ((0, 1, 3), "  \u{2026} +4 tasks (1 open, 3 completed)"),
        ((0, 1, 3), "  \u{2026} +4 tasks (1 pending, 3 done)"),
        ((0, 1, 3), "   \u{2026} +4 tasks (1 open, 3 done)"),
        ((0, 1, 3), " \u{2026} +4 tasks (1 open, 3 done)"),
        ((0, 1, 3), "    \u{2026} +4 tasks (1 open, 3 done)"),
        ((0, 1, 3), "  \u{2026} +4 tasks 1 open, 3 done"),
        ((0, 1, 3), "  \u{2026} +4 tasks ()"),
        ((0, 1, 3), "  \u{2026} +4 tasks (1 open, 3 done) soon"),
        ((0, 1, 3), "  \u{2026} +4 tasks (1 open 3 done)"),
        ((0, 1, 3), "  \u{2026} +4 tasks (1 open, 3 finished)"),
        ((0, 1, 3), "  \u{2026} +4 (1 open, 3 done)"),
        ((0, 1, 3), "  ... +4 tasks (1 open, 3 done)"),
    ] {
        kept_both(more, &V2::default().hiding(hid.0, hid.1, hid.2).more(more));
    }
}

#[test]
fn neg_sums_that_do_not_add_up_are_not_cut() {
    // Rows 1 / 1 / 2 and hidden 1 / 2 / 3: in progress 2, open 3, done 5, total 10.
    let base = V2::default().hiding(1, 2, 3);
    cut_both("control: the true numbers", &base);
    let claim = |total, done, doing| base.clone().claiming(total, done, doing);
    let more = |more| base.clone().more(more);
    for (name, v2) in [
        ("total too high", claim(Some(11), None, None)),
        ("total too low", claim(Some(9), None, None)),
        ("done too high", claim(Some(11), Some(6), None)),
        ("done too low", claim(Some(9), Some(4), None)),
        ("doing too high", claim(Some(11), None, Some(3))),
        ("doing too low", claim(Some(9), None, Some(1))),
        ("no in-progress part", claim(Some(8), None, Some(0))),
        (
            "hidden in progress",
            more("  \u{2026} +7 tasks (2 in progress, 2 open, 3 done)"),
        ),
        (
            "hidden open",
            more("  \u{2026} +5 tasks (1 in progress, 1 open, 3 done)"),
        ),
        (
            "hidden done",
            more("  \u{2026} +7 tasks (1 in progress, 2 open, 4 done)"),
        ),
    ] {
        kept_both(name, &v2);
    }
}

#[test]
fn neg_no_state_shows_more_rows_than_the_header_counts() {
    // Without an overflow row a state may show fewer rows than counted, never more.
    for (name, v2) in [
        (
            "in progress",
            shown(3, 1, 1).claiming(Some(5), None, Some(2)),
        ),
        ("open", shown(1, 3, 1).claiming(Some(4), None, None)),
        ("done", shown(1, 1, 3).claiming(Some(4), Some(2), None)),
        (
            "a state counted 0",
            shown(1, 0, 0).claiming(Some(1), Some(0), Some(0)),
        ),
    ] {
        kept_both(name, &v2);
    }
    let fewer = Tasks {
        hidden_done: 0,
        head: Some("  6 tasks (4 done, 1 in progress, 1 open)".to_owned()),
        ..Tasks::default()
    };
    kept_under("2.1.325 stays exact", &fewer.rows());
    let more = Tasks {
        doing: 2,
        open: 0,
        shown_done: 1,
        hidden_done: 0,
        head: Some("  3 tasks (1 done, 1 in progress, 1 open)".to_owned()),
        ..Tasks::default()
    };
    kept_under("2.1.325 more rows", &more.rows());
}

fn base() -> V2 {
    shown(2, 1, 2).hiding(0, 1, 3)
}

/// The block with a change made to what stands above its header.
fn moved(change: fn(&mut Tasks)) -> Vec<String> {
    let mut v2 = base();
    change(&mut v2.rest);
    v2.rows()
}

/// The block with a change made to its rows; `head` is the header's row.
fn edited(named: bool, change: impl FnOnce(&mut Vec<String>, usize)) -> Vec<String> {
    let mut rows = base().named(named).rows();
    let head = rows
        .iter()
        .position(|row| row.contains("tasks done"))
        .unwrap();
    change(&mut rows, head);
    rows
}

#[test]
fn neg_no_other_place_of_the_new_form_is_cut() {
    let note_at = |back: usize| edited(true, |rows, head| NOTE.clone_into(&mut rows[head - back]));
    let above_unnamed = edited(false, |rows, head| {
        rows.insert(head, String::new());
        rows.insert(head, NOTE.to_owned());
    });
    let block = base().rows();
    let real_box = lines(&[
        "\u{23fa} A later message.",
        "transcript line",
        BOX[0],
        BOX[1],
        PLAN,
    ]);
    let subagents = Subagents::of(2).rows();
    for (name, tail) in [
        ("two blank rows under the rule", moved(|t| t.gap = 2)),
        ("no blank row under the rule", moved(|t| t.gap = 0)),
        (
            "unnamed, no blank row",
            moved(|t| (t.rule, t.blank) = (Rule::None, Some(0))),
        ),
        ("an indented rule", moved(|t| t.rule = Rule::Indented)),
        ("a note for the blank row", note_at(1)),
        ("a note for the rule", note_at(2)),
        ("a note above an unnamed block", above_unnamed),
        ("the block above a real box", join(&block, &real_box)),
        ("subagents below the block", join(&block, &subagents)),
        ("the block below subagents", join(&subagents, &block)),
    ] {
        kept_under(name, &tail);
    }
}

#[test]
fn neg_no_other_row_of_the_new_form_is_cut() {
    let set = |offset: usize, text: &'static str| {
        edited(true, |rows, head| text.clone_into(&mut rows[head + offset]))
    };
    let add = |offset: usize, text: &str| {
        edited(true, |rows, head| {
            rows.insert(head + offset, text.to_owned());
        })
    };
    let block = base().rows();
    let mut not_last = block.clone();
    let row = not_last.remove(not_last.len() - 2);
    not_last.push(row);
    let again = lines(&["  \u{2026} +3 tasks (3 done)"]);
    for (name, tail) in [
        ("an unknown glyph", add(2, "  \u{25cf} Another thing")),
        (
            "a task indented by one",
            set(1, " \u{25fc} Draft the outline"),
        ),
        (
            "a task indented by three",
            set(1, "   \u{25fc} Draft the outline"),
        ),
        ("a glyph row without a label", set(1, "  \u{25fc} ")),
        ("a second row under a task", add(2, "    rest of the label")),
        ("a notice after the block", join(&block, &lines(&[NOTE]))),
        ("a notice between the tasks", add(3, NOTE)),
        ("two overflow rows", join(&block, &again)),
        ("the overflow row is not last", not_last),
        (
            "an overflow row and no task",
            shown(0, 0, 0).hiding(0, 0, 3).rows(),
        ),
        (
            "overflow under the header",
            shown(0, 0, 0).hiding(1, 0, 2).rows(),
        ),
    ] {
        kept_under(name, &tail);
    }
}

#[test]
fn neg_a_block_of_the_new_form_under_another_row_is_not_cut() {
    let top = lines(&["transcript line", BOX[0], BOX[1], PLAN]);
    for tail in base().forms() {
        let rows = join(&top, &tail);
        assert_eq!(footer_end(&rows), rows.len());
        assert_eq!(footer_of(&rows), Footer::Unknown);
    }
    let cancel = "Esc to cancel \u{b7} Tab to amend";
    let under = lines(&["transcript line", "a message", cancel]);
    let rows = join(&under, &base().rows());
    assert_eq!(footer_end(&rows), rows.len());
}
