//! M21: the blocks above the input box that are no task list.

use super::above_box::{add, counts, counts2, set, v1, v2};
use super::{join, lines};

/// Numbers that do not add up, in both versions.
fn wrong_numbers() -> Vec<(&'static str, Vec<String>)> {
    let claim = |total, done, doing, open| {
        v1(|t| {
            t.claim.total = total;
            t.claim.done = done;
            t.claim.doing = doing;
            t.claim.open = open;
        })
    };
    let head = |shown: (usize, usize, usize), head: &'static str| {
        v1(|t| {
            (t.doing, t.open, t.shown_done) = shown;
            t.hidden_done = 0;
            t.head = Some(head.to_owned());
        })
    };
    vec![
        ("325 total", claim(Some(8), None, None, None)),
        ("325 done", claim(Some(8), Some(6), None, None)),
        ("325 in progress", claim(Some(8), None, Some(2), None)),
        ("325 open", claim(Some(8), None, None, Some(2))),
        (
            "325 hidden in progress",
            v1(|t| {
                t.hidden_doing = 2;
                t.claim.doing = Some(4);
                t.claim.total = Some(10);
            }),
        ),
        ("325 total 0", counts(0, 0, 0, (0, 0, 0))),
        ("325 overflow and no task", counts(0, 0, 0, (0, 0, 3))),
        (
            "325 0 in progress",
            head((0, 2, 2), "  4 tasks (2 done, 0 in progress, 2 open)"),
        ),
        ("325 1 task", head((0, 0, 1), "  1 task (1 done, 0 open)")),
        ("326 above the total", v2(|b| b.claim.0 = Some(2))),
        ("326 more rows than counted", v2(|b| b.claim.0 = Some(3))),
        (
            "326 1/2 task",
            v2(|b| {
                (b.doing, b.done) = (0, 1);
                b.head = Some("  1/2 task done");
            }),
        ),
        (
            "326 0 in progress",
            v2(|b| {
                (b.doing, b.open, b.done) = (0, 2, 1);
                b.head = Some("  1/3 tasks done \u{b7} 0 in progress");
            }),
        ),
        ("326 overflow and no task", counts2(0, 0, 0, (0, 0, 3))),
    ]
}

/// Shapes that are no block, in both versions.
fn wrong_shapes() -> Vec<(&'static str, Vec<String>)> {
    let plain = || v1(|_| ());
    let last = |block: Vec<String>, row: &str| {
        let at = block.len() - 1;
        set(block, at, row)
    };
    let more = |hid: (usize, usize, usize), more: &'static str| {
        v2(|b| {
            b.hid = hid;
            b.more = Some(more);
        })
    };
    let notice = "  A notice from the shell";
    let done = "  \u{2026} +3 tasks (3 done)";
    vec![
        (
            "325 unknown state",
            last(plain(), "   \u{2026} +3 finished"),
        ),
        (
            "325 unknown glyph",
            add(plain(), 2, "  \u{25cf} Another thing"),
        ),
        (
            "325 indent one",
            set(plain(), 1, " \u{25fc} Draft the outline"),
        ),
        (
            "325 indent three",
            set(plain(), 1, "   \u{25fc} Draft the outline"),
        ),
        ("325 no label", set(plain(), 1, "  \u{25fc} ")),
        ("325 second row", add(plain(), 2, "    rest of the label")),
        ("325 notice between", add(plain(), 3, notice)),
        ("325 notice after", join(&plain(), &lines(&[notice]))),
        (
            "326 +N",
            more((0, 1, 3), "  \u{2026} +5 tasks (1 open, 3 done)"),
        ),
        (
            "326 +1 tasks",
            more((0, 0, 1), "  \u{2026} +1 tasks (1 done)"),
        ),
        (
            "326 order",
            more((0, 1, 3), "  \u{2026} +4 tasks (3 done, 1 open)"),
        ),
        (
            "326 old words",
            more((0, 0, 3), "  \u{2026} +3 tasks (3 completed)"),
        ),
        (
            "326 two overflow rows",
            join(&counts2(1, 1, 2, (0, 0, 3)), &lines(&[done])),
        ),
        (
            "326 header, 325 overflow",
            more((0, 1, 3), "   \u{2026} +1 pending, 3 completed"),
        ),
        ("325 header, 326 overflow", last(plain(), done)),
    ]
}

pub(super) fn misfits() -> Vec<(&'static str, Vec<String>)> {
    let mut all = wrong_numbers();
    all.extend(wrong_shapes());
    all
}
