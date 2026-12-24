//! D15: Claude's task list pinned above the box.

use super::support::{Claude, Drawn, boxed, ghost_box, open, txt};
use crate::draft::{Draft, DraftText, draft, squashed, survey_box};
use crate::fixture::tasks::{Claim, Tasks};

fn v1() -> Tasks {
    Tasks {
        blank: Some(0),
        ..Tasks::named(false)
    }
}

fn v2() -> Vec<String> {
    let mut rows = Tasks {
        doing: 1,
        open: 2,
        shown_done: 2,
        hidden_done: 0,
        head: Some("  6/9 tasks done \u{b7} 1 in progress".to_owned()),
        ..v1()
    }
    .rows();
    rows.push("  \u{2026} +4 tasks (4 done)".to_owned());
    rows
}

fn convo(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("transcript line {i}")).collect()
}

/// `before` rows of talk, the block and `gap` blank rows: what Claude draws above its box.
fn pinned(block: &[String], before: usize, gap: usize) -> Vec<String> {
    let mut rows = convo(before);
    rows.extend_from_slice(block);
    rows.extend(vec![String::new(); gap]);
    rows
}

fn under(above: &[String], claude: &Claude) -> Drawn {
    let mut drawn = claude.drawn();
    let mut rows: Vec<_> = above.iter().map(|row| txt(row)).collect();
    rows.append(&mut drawn.rows);
    drawn.rows = rows;
    let by = u16::try_from(above.len()).unwrap_or(u16::MAX);
    drawn.cursor.1 = drawn.cursor.1.saturating_add(by);
    drawn
}

/// The draft of that screen, read as drawn and padded: both must give one draft.
fn read_under(above: &[String], claude: &Claude) -> Draft {
    let drawn = under(above, claude);
    let shown = draft(&drawn.screen()).expect("a box");
    assert_eq!(draft(&drawn.padded()).as_ref(), Some(&shown));
    shown
}

/// The same draft as without the block: the box rows moved down, nothing else changed.
fn same_as_bare(shown: &Draft, above: &[String], claude: &Claude) {
    let mut bare = open(claude);
    bare.place.top += above.len();
    bare.place.bottom += above.len();
    bare.place.tasks = shown.place.tasks;
    assert_eq!(*shown, bare);
}

fn shapes() -> [Vec<String>; 4] {
    let overflow = Tasks {
        hidden_done: 3,
        ..v1()
    };
    let header = Tasks {
        doing: 0,
        open: 0,
        shown_done: 0,
        hidden_done: 0,
        claim: Claim {
            total: Some(5),
            done: Some(3),
            open: Some(2),
            doing: None,
        },
        ..v1()
    };
    [v1().rows(), overflow.rows(), v2(), header.rows()]
}

#[test]
fn pos_an_idle_screen_with_the_block_carries_the_row_of_its_header() {
    for (shape, block) in shapes().iter().enumerate() {
        for before in [0, 3, 30] {
            let above = pinned(block, before, 1);
            let shown = read_under(&above, &boxed(&[""]));
            let n = above.len();
            assert_eq!(
                (shown.place.top, shown.place.bottom, shown.place.tasks),
                (n, n + 2, Some(before)),
                "{shape} {before}"
            );
            assert_eq!(shown.text, DraftText::Empty);
        }
    }
}

#[test]
fn pos_every_other_field_is_what_it_is_without_the_block() {
    let overflow = Tasks {
        hidden_done: 3,
        ..v1()
    };
    let above = pinned(&overflow.rows(), 3, 1);
    let insert = Claude {
        insert: true,
        ..boxed(&["hello"])
    };
    let bash = Claude {
        bash: true,
        ..boxed(&["echo hi"])
    };
    let named = Claude {
        label: Some("demo-session"),
        ..boxed(&["hello"])
    };
    let ghost = Claude {
        ghost: Some(" there".to_owned()),
        ..boxed(&["hello"])
    };
    for claude in [
        boxed(&[""]),
        boxed(&["hello"]),
        boxed(&["line one", "line two"]),
        ghost_box("Try asking for a summary"),
        insert,
        bash,
        named,
        ghost,
    ] {
        let shown = read_under(&above, &claude);
        assert_eq!(shown.place.tasks, Some(3));
        same_as_bare(&shown, &above, &claude);
    }
}

#[test]
fn pos_an_unreadable_box_carries_it_too() {
    let above = pinned(&v2(), 3, 1);
    let history = Claude {
        label: Some("History 2/3"),
        ..boxed(&["an old prompt"])
    };
    let rows: Vec<String> = (0..14).map(|i| format!("row {i}")).collect();
    for claude in [history, boxed(&rows), boxed(&["[Pasted text #1 +3 lines]"])] {
        let shown = read_under(&above, &claude);
        assert!(matches!(shown.text, DraftText::Unreadable(_)));
        assert_eq!(shown.place.tasks, Some(3));
        assert_eq!(shown.sig, None);
    }
}

#[test]
fn pos_the_other_readers_give_it_too() {
    for before in [0, 3] {
        let drawn = under(&pinned(&v1().rows(), before, 1), &boxed(&["sync me"]));
        let screen = drawn.screen();
        let tasks = |shown: Option<Draft>| shown.and_then(|d| d.place.tasks);
        assert_eq!(tasks(draft(&screen)), Some(before));
        assert_eq!(tasks(survey_box(&screen)), Some(before));
        assert_eq!(squashed(&screen).map(|s| s.text).as_deref(), Some("syncme"));
    }
}

#[test]
fn pos_the_block_at_the_very_top_is_carried_as_row_0() {
    let shown = read_under(&pinned(&v1().rows(), 0, 1), &boxed(&[""]));
    assert_eq!(shown.place.tasks, Some(0));
}

#[test]
fn neg_no_block_or_one_not_right_above_the_rule_leaves_tasks_absent() {
    let block = v1().rows();
    let mut hint = pinned(&block, 3, 1);
    hint.push("  Esc again to clear".to_owned());
    let mut notice = pinned(&block, 3, 0);
    notice.extend(["  A notice from the shell".to_owned(), String::new()]);
    let mut header = convo(3);
    header.extend(["  3 tasks (1 done, 2 open)", "  some words", ""].map(str::to_owned));
    for above in [
        convo(3),
        pinned(&block, 3, 2),
        pinned(&block, 3, 0),
        hint,
        notice,
        header,
    ] {
        for claude in [boxed(&[""]), boxed(&["hello"])] {
            let shown = read_under(&above, &claude);
            assert_eq!(shown.place.tasks, None, "{above:?}");
            same_as_bare(&shown, &above, &claude);
        }
    }
}

#[test]
fn neg_a_block_whose_numbers_or_rows_are_wrong_is_no_block() {
    let claimed = |claim| Tasks { claim, ..v1() }.rows();
    let total = claimed(Claim {
        total: Some(8),
        ..Claim::default()
    });
    let done = claimed(Claim {
        done: Some(6),
        total: Some(8),
        ..Claim::default()
    });
    let mut state = v1().rows();
    *state.last_mut().expect("the overflow row") = "   \u{2026} +3 finished".to_owned();
    let mut glyph = v1().rows();
    glyph.insert(2, "  \u{25cf} Another thing".to_owned());
    let mut second = v1().rows();
    second.insert(2, "    rest of the label".to_owned());
    let mut mixed = v2();
    *mixed.last_mut().expect("the overflow row") = "   \u{2026} +4 completed".to_owned();
    for block in [total, done, state, glyph, second, mixed] {
        let above = pinned(&block, 3, 1);
        let claude = boxed(&["hello"]);
        let shown = read_under(&above, &claude);
        assert_eq!(shown.place.tasks, None, "{block:?}");
        same_as_bare(&shown, &above, &claude);
    }
}

#[test]
fn neg_a_block_below_the_box_is_not_the_one_above_it() {
    let claude = boxed(&["hello"]);
    let drawn = claude.drawn();
    let mut full = under(&convo(3), &claude);
    full.rows.push(txt(""));
    full.rows.extend(v1().rows().iter().map(|row| txt(row)));
    assert_eq!(draft(&full.screen()), None);
    assert_eq!(drawn.cursor.1, 1);
    assert_eq!(read_under(&convo(3), &claude).place.tasks, None);
}

#[test]
fn neg_the_gates_are_unchanged_under_a_block() {
    let above = pinned(&v1().rows(), 3, 1);
    let footed = Claude {
        footer: Some("Esc to cancel"),
        ..boxed(&["hello"])
    };
    assert_eq!(draft(&under(&above, &footed).screen()), None);
    let mut top = under(&above, &boxed(&["hello"]));
    top.cursor.1 = u16::try_from(above.len()).expect("few rows");
    assert_eq!(draft(&top.screen()), None);
    assert_eq!(read_under(&above, &boxed(&["hello"])).place.tasks, Some(3));
}
