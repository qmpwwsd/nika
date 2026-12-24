//! M20: the Claude 2.1.326 form of the task list. The `dialogCapture` assertions of the JS cases
//! move with the dialog reader to Task 6.

use super::builders::Tasks;
use super::task_list::{prompt, screens};
use super::{footer_of, join, lines, window};
use crate::footer::{footer_end, prompt_parts};
use crate::text::mentions_bypass;

/// A readable question dialog (made-up text; two tabs, three options).
fn question() -> Vec<String> {
    let rule = "\u{2500}".repeat(120);
    lines(&[
        "\u{23fa} I have a question first.",
        "",
        &rule,
        "\u{2190}  \u{2610} Project   \u{2610} Tools   \u{2714} Submit  \u{2192}",
        "",
        "Which project should I open?",
        "",
        "\u{276f} 1. acme-api",
        "     Open the acme-api project.",
        "  2. web-shop",
        "     Open the web-shop project.",
        "  3. Type something.",
        &rule,
        "  4. Chat about this",
        "",
        "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} Esc to cancel",
    ])
}

pub(super) fn dialogs() -> Vec<(&'static str, Vec<String>)> {
    let mut all = screens();
    all.push(("readable question", question()));
    all
}

/// The 2.1.326 block: the rows shown (`doing`, `done`, `open`), the hidden tasks, and overrides.
#[derive(Clone)]
pub(super) struct V2 {
    pub doing: usize,
    pub open: usize,
    pub done: usize,
    pub hid: (usize, usize, usize),
    pub claim: (Option<usize>, Option<usize>, Option<usize>),
    pub head: Option<&'static str>,
    pub more: Option<&'static str>,
    pub rest: Tasks,
}

impl Default for V2 {
    fn default() -> Self {
        Self {
            doing: 1,
            open: 1,
            done: 2,
            hid: (0, 0, 0),
            claim: (None, None, None),
            head: None,
            more: None,
            rest: Tasks::default(),
        }
    }
}

pub(super) fn shown(doing: usize, open: usize, done: usize) -> V2 {
    V2 {
        doing,
        open,
        done,
        ..V2::default()
    }
}

impl V2 {
    pub(super) fn hiding(mut self, doing: usize, open: usize, done: usize) -> Self {
        self.hid = (doing, open, done);
        self
    }

    /// Header numbers `total`, `done` and `doing` in place of the true ones.
    pub(super) fn claiming(
        mut self,
        total: Option<usize>,
        done: Option<usize>,
        doing: Option<usize>,
    ) -> Self {
        self.claim = (total, done, doing);
        self
    }

    pub(super) fn head(mut self, head: &'static str) -> Self {
        self.head = Some(head);
        self
    }

    pub(super) fn more(mut self, more: &'static str) -> Self {
        self.more = Some(more);
        self
    }

    fn header(&self) -> String {
        if let Some(head) = self.head {
            return head.to_owned();
        }
        let (hd, ho, hx) = self.hid;
        let total = self
            .claim
            .0
            .unwrap_or(self.doing + self.open + self.done + hd + ho + hx);
        let done = self.claim.1.unwrap_or(self.done + hx);
        let doing = self.claim.2.unwrap_or(self.doing + hd);
        let word = if total == 1 { "task" } else { "tasks" };
        let doing = if doing > 0 {
            format!(" \u{b7} {doing} in progress")
        } else {
            String::new()
        };
        format!("  {done}/{total} {word} done{doing}")
    }

    fn overflow(&self) -> Option<String> {
        if let Some(more) = self.more {
            return Some(more.to_owned());
        }
        let (hd, ho, hx) = self.hid;
        let sum = hd + ho + hx;
        let parts: Vec<String> = [(hd, "in progress"), (ho, "open"), (hx, "done")]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, word)| format!("{n} {word}"))
            .collect();
        let word = if sum == 1 { "task" } else { "tasks" };
        (sum > 0).then(|| format!("  \u{2026} +{sum} {word} ({})", parts.join(", ")))
    }

    pub(super) fn rows(&self) -> Vec<String> {
        let mut rows = Tasks {
            doing: self.doing,
            open: self.open,
            shown_done: self.done,
            hidden_done: 0,
            head: Some(self.header()),
            ..self.rest.clone()
        }
        .rows();
        rows.extend(self.overflow());
        rows
    }

    pub(super) fn named(&self, named: bool) -> Self {
        let mut v2 = self.clone();
        v2.rest.rule = Tasks::named(named).rule;
        v2
    }

    /// The block of a named and of an unnamed session.
    pub(super) fn forms(&self) -> [Vec<String>; 2] {
        [self.named(true).rows(), self.named(false).rows()]
    }
}

/// The block hangs under every dialog and is cut.
fn cut_under(name: &str, tail: &[String]) {
    for (label, dialog) in dialogs() {
        let rows = join(&dialog, tail);
        assert_eq!(footer_end(&rows), dialog.len(), "{name} / {label}");
    }
}

/// The block is not cut under any dialog.
pub(super) fn kept_under(name: &str, tail: &[String]) {
    for (label, dialog) in dialogs() {
        let rows = join(&dialog, tail);
        assert_eq!(footer_end(&rows), rows.len(), "{name} / {label}");
    }
}

pub(super) fn cut_both(name: &str, v2: &V2) {
    for tail in v2.forms() {
        cut_under(name, &tail);
    }
}

pub(super) fn kept_both(name: &str, v2: &V2) {
    for tail in v2.forms() {
        kept_under(name, &tail);
    }
}

#[test]
fn pos_the_builder_draws_the_shapes_of_the_spike() {
    let shown_rows = |v2: V2| -> Vec<String> {
        v2.named(false)
            .rows()
            .into_iter()
            .filter(|row| !row.is_empty())
            .collect()
    };
    assert_eq!(
        shown_rows(shown(2, 1, 2).hiding(0, 3, 3)),
        [
            "  5/11 tasks done \u{b7} 2 in progress",
            "  \u{25fc} Draft the outline",
            "  \u{25fc} Check the sample data",
            "  \u{2714} Write the summary",
            "  \u{2714} Review the notes",
            "  \u{25fb} Tidy the folders",
            "  \u{2026} +6 tasks (3 open, 3 done)",
        ]
    );
    let first = shown_rows(shown(0, 2, 3).hiding(0, 3, 0));
    assert_eq!(first[0], "  3/8 tasks done");
    assert_eq!(
        shown_rows(shown(0, 1, 0)),
        ["  0/1 task done", "  \u{25fb} Draft the outline"]
    );
    let one = shown(2, 1, 2).hiding(0, 0, 1).rows();
    assert_eq!(
        one.last().map(String::as_str),
        Some("  \u{2026} +1 task (1 done)")
    );
}

#[test]
fn pos_five_rows_and_the_overflow_row_are_cut() {
    cut_both("with in progress", &shown(2, 1, 2).hiding(0, 3, 3));
    cut_both("without in progress", &shown(0, 2, 3).hiding(0, 3, 0));
}

#[test]
fn pos_every_overflow_row_of_the_spike_is_cut() {
    for (name, hid) in [
        ("(1 in progress)", (1, 0, 0)),
        ("(3 open)", (0, 3, 0)),
        ("(3 done)", (0, 0, 3)),
        ("(1 open, 3 done)", (0, 1, 3)),
        ("(1 in progress, 4 done)", (1, 0, 4)),
        ("(1 in progress, 2 open, 3 done)", (1, 2, 3)),
        ("+1 task (1 done)", (0, 0, 1)),
        ("+1 task (1 open)", (0, 1, 0)),
        ("(2 in progress, 2 open)", (2, 2, 0)),
        ("four-digit counts", (1, 1234, 4321)),
    ] {
        cut_both(name, &shown(2, 1, 2).hiding(hid.0, hid.1, hid.2));
    }
}

#[test]
fn pos_the_other_shapes_of_the_block_are_cut() {
    let header = |total, done, doing| shown(0, 0, 0).claiming(Some(total), Some(done), doing);
    let labelled = V2 {
        rest: Tasks {
            labels: vec![
                "3/9 tasks done",
                "\u{2026} +3 tasks (3 done)",
                "Tidy the folders (@robin)",
                "Review the notes \u{203a} blocked by #1",
                "A label cut by Claude\u{2026}",
            ],
            ..Tasks::default()
        },
        ..V2::default()
    };
    for (name, v2) in [
        ("all done, overflow", shown(0, 0, 5).hiding(0, 0, 3)),
        ("all done, no overflow", shown(0, 0, 4)),
        ("1/1 task done", shown(0, 0, 1)),
        ("0/1 task done, open", shown(0, 1, 0)),
        ("0/1 task done, in progress", shown(1, 0, 0)),
        (
            "3 rows, in progress only",
            shown(3, 0, 0).claiming(Some(9), Some(3), Some(4)),
        ),
        (
            "3 rows, mixed",
            shown(1, 1, 1).claiming(Some(10), Some(4), Some(2)),
        ),
        (
            "3 rows, no in-progress part",
            shown(0, 3, 0).claiming(Some(9), Some(3), None),
        ),
        ("header only", header(9, 3, Some(4))),
        ("header only, no in progress", header(9, 3, None)),
        ("header only, all done", header(6, 6, None)),
        ("header only, one task", header(1, 0, None)),
        ("no hidden tasks", V2::default()),
        ("labels like block rows", labelled.hiding(0, 0, 3)),
    ] {
        cut_both(name, &v2);
    }
}

#[test]
fn pos_blank_rows_and_padding_around_the_block_change_nothing() {
    let v2 = shown(2, 1, 2).hiding(0, 0, 3);
    for (named, blank) in [
        (true, 3),
        (true, 11),
        (true, 20),
        (false, 1),
        (false, 3),
        (false, 11),
    ] {
        let mut tall = v2.named(named);
        tall.rest.blank = Some(blank);
        cut_under("blank rows", &tall.rows());
    }
    let mut narrow = v2;
    narrow.rest.cols = 64;
    for (name, dialog) in dialogs() {
        let rows = join(&dialog, &narrow.rows());
        let padded: Vec<String> = rows.iter().map(|row| format!("{row:<120}")).collect();
        assert_eq!(footer_end(&padded), dialog.len(), "{name}");
        for tail in [lines(&["", ""]), lines(&[&" ".repeat(64)])] {
            assert_eq!(footer_end(&join(&rows, &tail)), dialog.len(), "{name}");
        }
    }
}

#[test]
fn pos_the_older_form_is_read_next_to_the_new_one() {
    let older = [
        Tasks::default(),
        Tasks::named(false),
        Tasks {
            doing: 1,
            open: 0,
            shown_done: 4,
            hidden_done: 12,
            ..Tasks::default()
        },
        Tasks {
            hidden_open: 2,
            hidden_done: 0,
            ..Tasks::default()
        },
        Tasks {
            head: Some("  5 tasks (3 done, 2 open)".to_owned()),
            ..Tasks::bare()
        },
    ];
    for tasks in older {
        cut_under("2.1.325 block", &tasks.rows());
    }
}

#[test]
fn pos_every_reader_sees_the_dialog_as_without_the_block() {
    let v2 = shown(2, 1, 2).hiding(0, 1, 3);
    for (name, dialog) in dialogs() {
        for tail in v2.forms() {
            let rows = join(&dialog, &tail);
            assert_eq!(window(&rows), window(&dialog), "{name}");
            assert_eq!(footer_of(&rows), footer_of(&dialog), "{name}");
        }
    }
    assert!(prompt_parts(&window(&prompt())).is_some());
    let mut labelled = V2::default();
    labelled.rest.labels = vec!["Check the bypass settings"];
    let rows = join(&prompt(), &labelled.rows());
    assert_eq!(footer_end(&rows), prompt().len());
    assert!(!mentions_bypass(&window(&rows).join(" ")));
}

#[test]
fn neg_a_block_that_mixes_the_two_forms_is_not_cut() {
    for (name, hid, more) in [
        (
            "old overflow row",
            (0, 1, 3),
            "   \u{2026} +1 pending, 3 completed",
        ),
        ("completed only", (0, 0, 3), "   \u{2026} +3 completed"),
        ("in progress only", (1, 0, 0), "   \u{2026} +1 in progress"),
    ] {
        kept_both(name, &V2::default().hiding(hid.0, hid.1, hid.2).more(more));
    }
    for more in [
        "  \u{2026} +3 tasks (3 done)",
        "  \u{2026} +3 tasks (3 completed)",
        "   \u{2026} +1 open, 3 done",
        "   \u{2026} +3 done",
        "  \u{2026} +3 completed",
    ] {
        for named in [true, false] {
            let mut rows = Tasks::named(named).rows();
            if let Some(last) = rows.last_mut() {
                more.clone_into(last);
            }
            kept_under(more, &rows);
        }
    }
}
