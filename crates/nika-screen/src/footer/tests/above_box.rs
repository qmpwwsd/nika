//! M21: the task list pinned above the input box.

use super::above_box_misfits::misfits;
use super::builders::Tasks;
use super::task_list::MANY;
use super::task_list_v2::V2;
use super::{join, lines};
use crate::footer::{footer_end, task_block_above};

fn full() -> String {
    "\u{2500}".repeat(120)
}

fn named_rule() -> String {
    format!("{} demo-session \u{2500}", "\u{2500}".repeat(104))
}

/// A 2.1.325 block alone, with these numbers.
pub(super) fn v1(change: impl FnOnce(&mut Tasks)) -> Vec<String> {
    let mut tasks = Tasks {
        blank: Some(0),
        ..Tasks::named(false)
    };
    change(&mut tasks);
    tasks.rows()
}

pub(super) fn counts(
    doing: usize,
    open: usize,
    shown: usize,
    hidden: (usize, usize, usize),
) -> Vec<String> {
    v1(|t| {
        (t.doing, t.open, t.shown_done) = (doing, open, shown);
        (t.hidden_doing, t.hidden_open, t.hidden_done) = hidden;
    })
}

/// A 2.1.326 block alone.
pub(super) fn v2(change: impl FnOnce(&mut V2)) -> Vec<String> {
    let mut block = V2::default();
    block.rest.rule = super::builders::Rule::None;
    block.rest.blank = Some(0);
    change(&mut block);
    block.rows()
}

pub(super) fn counts2(
    doing: usize,
    open: usize,
    done: usize,
    hid: (usize, usize, usize),
) -> Vec<String> {
    v2(|b| {
        (b.doing, b.open, b.done, b.hid) = (doing, open, done, hid);
    })
}

/// A whole screen: conversation, the block, `between` rows, `gap` blank rows, the box.
struct Frame {
    before: usize,
    gap: usize,
    rule: String,
    between: Option<&'static str>,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            before: 3,
            gap: 1,
            rule: full(),
            between: None,
        }
    }
}

struct Shown {
    texts: Vec<String>,
    top: usize,
    head: usize,
}

impl Frame {
    fn around(&self, block: &[String]) -> Shown {
        let mut texts: Vec<String> = (0..self.before)
            .map(|i| format!("transcript line {i}"))
            .collect();
        texts.extend_from_slice(block);
        texts.extend(self.between.map(str::to_owned));
        texts.extend(vec![String::new(); self.gap]);
        let top = texts.len();
        texts.extend(lines(&[
            &self.rule,
            "\u{276f} ",
            &full(),
            "  \u{23f8} manual mode on",
        ]));
        Shown {
            texts,
            top,
            head: self.before,
        }
    }
}

fn framed(block: &[String]) -> Shown {
    Frame::default().around(block)
}

/// `block` with its row `at` replaced, or a row inserted before it.
pub(super) fn set(mut block: Vec<String>, at: usize, row: &str) -> Vec<String> {
    row.clone_into(&mut block[at]);
    block
}

pub(super) fn add(mut block: Vec<String>, at: usize, row: &str) -> Vec<String> {
    block.insert(at, row.to_owned());
    block
}

fn header_only(doing: Option<usize>) -> Vec<String> {
    let head = match doing {
        Some(_) => "  5 tasks (3 done, 1 in progress, 1 open)",
        None => "  5 tasks (3 done, 2 open)",
    };
    v1(|t| {
        (t.doing, t.open, t.shown_done, t.hidden_done) = (0, 0, 0, 0);
        t.head = Some(head.to_owned());
    })
}

/// Every shape of both versions that is a block.
fn shapes() -> Vec<(&'static str, Vec<String>)> {
    let header2 = |total, done, doing| {
        v2(|b| {
            (b.doing, b.open, b.done) = (0, 0, 0);
            b.claim = (Some(total), Some(done), doing);
        })
    };
    vec![
        ("325 plain", v1(|_| ())),
        ("325 all done, overflow", counts(0, 0, 5, (0, 0, 3))),
        ("325 1 tasks in progress", counts(1, 0, 0, (0, 0, 0))),
        ("325 1 tasks done", counts(0, 0, 1, (0, 0, 0))),
        ("325 no overflow row", counts(1, 1, 2, (0, 0, 0))),
        ("325 overflow: in progress", counts(1, 1, 2, (2, 0, 0))),
        ("325 overflow: pending", counts(1, 1, 2, (0, 2, 0))),
        ("325 overflow: all three", counts(1, 1, 2, (1, 2, 3))),
        ("325 header only", header_only(None)),
        ("325 header only, in progress", header_only(Some(1))),
        (
            "325 mixed order",
            v1(|t| {
                t.order = Some("xdxoxo");
                t.hidden_done = 1;
            }),
        ),
        ("325 long list", counts(3, 2, 5, (0, 0, 1234))),
        (
            "325 labels with suffixes",
            v1(|t| {
                t.labels = vec![
                    "A label that was cut by Claude\u{2026}",
                    "Review the notes \u{203a} blocked by #1, #2",
                    "Tidy the folders (@robin)",
                    "\u{25fc} \u{2714} \u{25fb} inside the label",
                ];
            }),
        ),
        ("326 overflow, in progress", counts2(2, 1, 2, (0, 3, 3))),
        (
            "326 overflow, none in progress",
            counts2(0, 2, 3, (0, 3, 0)),
        ),
        ("326 all done, overflow", counts2(0, 0, 5, (0, 0, 3))),
        ("326 all done, no overflow", counts2(0, 0, 4, (0, 0, 0))),
        ("326 1/1 task done", counts2(0, 0, 1, (0, 0, 0))),
        ("326 0/1 task done", counts2(0, 1, 0, (0, 0, 0))),
        ("326 +1 task", counts2(2, 1, 2, (0, 0, 1))),
        (
            "326 three rows, tasks hidden",
            v2(|b| {
                b.done = 1;
                b.claim = (Some(10), Some(4), Some(2));
            }),
        ),
        ("326 header only", header2(9, 3, Some(4))),
        ("326 header only, all done", header2(6, 6, None)),
        ("326 four-digit counts", counts2(2, 1, 2, (1, 1234, 4321))),
    ]
}

fn dialog() -> Vec<String> {
    lines(&[
        "transcript line",
        "",
        "Which project should I open?",
        "",
        "\u{276f} 1. acme-api",
        "  2. Type something.",
        MANY,
        "",
    ])
}

#[test]
fn pos_the_header_row_of_every_shape_is_found() {
    for (name, block) in shapes() {
        for before in [0, 3, 40] {
            for rule in [full(), named_rule()] {
                let shown = Frame {
                    before,
                    rule,
                    ..Frame::default()
                }
                .around(&block);
                let got = task_block_above(&shown.texts, shown.top);
                assert_eq!(got, Some(shown.head), "{name} / {before}");
            }
        }
    }
}

#[test]
fn pos_the_answer_is_the_header_row_above_the_top_rule() {
    for (name, block) in shapes() {
        let shown = framed(&block);
        let at = task_block_above(&shown.texts, shown.top);
        assert!(at.is_some_and(|at| at < shown.top), "{name}");
        let head = at.map_or("", |at| &shown.texts[at]);
        assert!(head.contains("tasks (") || head.contains(" done"), "{name}");
    }
}

#[test]
fn pos_the_reader_under_a_dialog_and_above_a_box_is_the_same() {
    for (name, block) in shapes() {
        let rows = join(&dialog(), &block);
        assert_eq!(footer_end(&rows), dialog().len() - 1, "{name}");
    }
    for (name, block) in misfits() {
        let rows = join(&dialog(), &block);
        assert_eq!(footer_end(&rows), rows.len(), "{name}");
        let shown = framed(&block);
        assert_eq!(task_block_above(&shown.texts, shown.top), None, "{name}");
    }
}

#[test]
fn pos_padding_blank_rows_and_rows_below_the_box_do_not_matter() {
    for (name, block) in shapes() {
        let shown = framed(&block);
        let found = |texts: &[String]| {
            assert_eq!(
                task_block_above(texts, shown.top),
                Some(shown.head),
                "{name}"
            );
        };
        let padded: Vec<String> = shown.texts.iter().map(|t| format!("{t:<120}")).collect();
        found(&padded);
        let blank = "\u{a0}".repeat(120);
        found(&set(shown.texts.clone(), shown.top - 1, &blank));
        found(&shown.texts[..=shown.top]);
        found(&join(&shown.texts, &lines(&["a status line", ""])));
    }
}

#[test]
fn pos_a_block_quoted_above_the_real_one_is_not_part_of_it() {
    let frame = Frame {
        before: 0,
        ..Frame::default()
    };
    let quoted = frame.around(&v1(|_| ()));
    let quoted = &quoted.texts[..quoted.texts.len() - 4];
    let shown = frame.around(&counts2(2, 1, 2, (0, 3, 3)));
    let texts = join(&join(quoted, &lines(&[""])), &shown.texts);
    let top = shown.top + quoted.len() + 1;
    assert_eq!(task_block_above(&texts, top), Some(quoted.len() + 1));
}

#[test]
fn neg_no_other_place_of_the_block_is_above_the_box() {
    for (name, block) in shapes() {
        for (gap, between) in [
            (2, None),
            (3, None),
            (0, None),
            (1, Some("  A notice from the shell")),
            (1, Some("\u{23fa} The old block is above.")),
        ] {
            let shown = Frame {
                gap,
                between,
                ..Frame::default()
            }
            .around(&block);
            assert_eq!(
                task_block_above(&shown.texts, shown.top),
                None,
                "{name} {gap}"
            );
        }
        let shown = framed(&block);
        let note = set(shown.texts.clone(), shown.top - 1, "  a note");
        assert_eq!(task_block_above(&note, shown.top), None, "{name}");
    }
}

#[test]
fn neg_no_misfit_is_found_above_a_box() {
    for (name, block) in misfits() {
        for before in [0, 3] {
            let shown = Frame {
                before,
                ..Frame::default()
            }
            .around(&block);
            assert_eq!(task_block_above(&shown.texts, shown.top), None, "{name}");
        }
    }
}

#[test]
fn neg_top_must_be_the_top_rule_of_the_box() {
    let shown = framed(&v1(|_| ()));
    let above = |top| task_block_above(&shown.texts, top);
    assert_eq!(above(shown.top), Some(shown.head));
    let len = shown.texts.len();
    for top in [0, 1, len, len + 5, usize::MAX] {
        assert_eq!(above(top), None, "{top}");
    }
    for top in [
        shown.top - 1,
        shown.top - 2,
        shown.head,
        shown.top + 1,
        len - 1,
    ] {
        assert_eq!(above(top), None, "{top}");
    }
    let indented = format!("  {}", full());
    for row in [indented.as_str(), "\u{2500}"] {
        let texts = set(shown.texts.clone(), shown.top, row);
        assert_eq!(task_block_above(&texts, shown.top), None, "{row}");
    }
}

#[test]
fn neg_the_lower_rule_of_the_box_is_no_top_rule() {
    let shown = framed(&v1(|_| ()));
    assert_eq!(task_block_above(&shown.texts, shown.top + 2), None);
}

#[test]
fn neg_no_rows_above_the_rule_give_no_block() {
    assert_eq!(task_block_above(&[], 0), None);
    assert_eq!(task_block_above(&[full()], 0), None);
    assert_eq!(task_block_above(&lines(&["", &full()]), 1), None);
}

#[test]
fn neg_a_block_under_a_mode_line_or_with_no_box_is_not_above_a_box() {
    let under = join(
        &lines(&[
            "transcript line",
            &full(),
            "\u{276f} ",
            &full(),
            "  \u{23f8} manual mode on",
            "",
        ]),
        &v1(|_| ()),
    );
    let no_box = join(
        &join(&lines(&["transcript line", ""]), &v1(|_| ())),
        &lines(&[""]),
    );
    for texts in [under, no_box] {
        for top in 0..=texts.len() {
            assert_eq!(task_block_above(&texts, top), None, "{top}");
        }
    }
}
