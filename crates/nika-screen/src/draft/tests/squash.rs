//! D20: what the box really holds, white space removed.

use super::support::{At, Claude, boxed, boxed_spans, faint, open, styled, txt, wrap};
use crate::draft::{DraftText, Squashed, Unreadable, draft, squashed};
use crate::screen::Style;

fn squash_of(claude: &Claude) -> Option<Squashed> {
    squashed(&claude.screen())
}

fn squash(claude: &Claude) -> String {
    squash_of(claude).expect("a box with rows").text
}

fn ghost_flag(claude: &Claude) -> bool {
    squash_of(claude).expect("a box with rows").ghost
}

fn ghost(line: &str, ghost: &str) -> Claude {
    Claude {
        ghost: Some(ghost.to_owned()),
        ..boxed(&[line])
    }
}

fn rows(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("row {i}")).collect()
}

#[test]
fn pos_a_text_box_gives_its_text_without_white_space() {
    let claude = boxed(&["look at these"]);
    assert_eq!(squash(&claude), "lookatthese");
    let shown = draft(&claude.screen()).expect("a box");
    assert_eq!(shown, open(&claude));
    assert_eq!(squash(&boxed(&["a\tb  c"])), "abc");
}

#[test]
fn pos_an_empty_box_and_ghost_text_give_an_empty_squash() {
    assert_eq!(squash(&boxed(&[""])), "");
    assert_eq!(squash(&ghost("", "Try \"fix lint errors\"")), "");
    assert_eq!(squash(&ghost("", "run the tests")), "");
    assert_eq!(squash(&ghost("hello", " world")), "hello");
}

#[test]
fn pos_an_image_box_gives_its_squash_although_the_draft_is_pasted() {
    let claude = boxed(&["look at these[Image #1] /srv/nika/x.pdf"]);
    assert_eq!(
        open(&claude).text,
        DraftText::Unreadable(Unreadable::Pasted)
    );
    assert_eq!(squash(&claude), "lookatthese[Image#1]/srv/nika/x.pdf");
    assert_eq!(
        squash(&boxed(&["[Image #1] [Image #2]"])),
        "[Image#1][Image#2]"
    );
    let pasted = boxed(&["x [Pasted text #3 +4 lines]"]);
    assert_eq!(
        open(&pasted).text,
        DraftText::Unreadable(Unreadable::Pasted)
    );
}

#[test]
fn pos_a_trailing_space_box_is_unreadable_with_its_squash() {
    let claude = Claude {
        at: At {
            dx: 3,
            ..At::default()
        },
        ..boxed(&["abc"])
    };
    assert_eq!(
        open(&claude).text,
        DraftText::Unreadable(Unreadable::Trailing)
    );
    assert_eq!(squash(&claude), "abc");
}

#[test]
fn pos_a_wrap_that_reads_two_ways_keeps_its_squash() {
    let rows = [
        format!("{} {}", "x".repeat(55), "y".repeat(60)),
        "z".repeat(60),
    ];
    let claude = boxed(&rows);
    assert_eq!(
        open(&claude).text,
        DraftText::Unreadable(Unreadable::Layout)
    );
    let want = format!("{}{}{}", "x".repeat(55), "y".repeat(60), "z".repeat(60));
    assert_eq!(squash(&claude), want);
}

#[test]
fn pos_a_wrap_anywhere_gives_the_squash_of_the_unwrapped_text() {
    let text = "look at these[Image #5] \
                /srv/nika/attachments/0123456789abcdef/1111111111111111.pdf \
                /srv/nika/attachments/0123456789abcdef/2222222222222222.py";
    let flat = squash(&Claude {
        cols: 400,
        ..boxed(&[text])
    });
    for cols in [40, 60, 100] {
        let claude = Claude {
            cols,
            ..boxed(&wrap(text, usize::from(cols) - 4))
        };
        assert_eq!(squash(&claude), flat, "at {cols} columns");
    }
}

#[test]
fn pos_padded_rows_give_the_same_squash() {
    let drawn = boxed(&["alpha bravo"]).drawn();
    let shown = squashed(&drawn.padded()).expect("a box with rows");
    assert_eq!(shown.text, "alphabravo");
}

#[test]
fn pos_there_is_a_squash_only_where_there_is_a_draft() {
    let cursor = Claude {
        at: At {
            dx: 2,
            ..At::default()
        },
        ..boxed(&["abc"])
    };
    let history = Claude {
        label: Some("History 3/3"),
        ..boxed(&["old"])
    };
    let hidden = boxed_spans(vec![txt("one"), faint("hidden"), txt("three")]);
    let unreadable = DraftText::Unreadable;
    for (claude, state, squash) in [
        (boxed(&[""]), DraftText::Empty, true),
        (boxed(&["hi"]), DraftText::Text("hi".to_owned()), true),
        (boxed(&["[Image #1]"]), unreadable(Unreadable::Pasted), true),
        (cursor, unreadable(Unreadable::Trailing), true),
        (history, unreadable(Unreadable::History), false),
        (hidden, unreadable(Unreadable::Layout), false),
        (boxed(&rows(15)), unreadable(Unreadable::Tall), false),
    ] {
        let shown = draft(&claude.screen()).expect("a box");
        assert_eq!(shown.text, state);
        assert_eq!(squash_of(&claude).is_some(), squash, "{state:?}");
    }
}

#[test]
fn neg_none_where_there_is_no_plain_box() {
    let prompt = super::support::Drawn {
        cols: 100,
        rows: vec![
            txt("Edit file notes.txt"),
            txt(" Do you want to proceed?"),
            txt(" \u{276f} 1. Yes"),
            txt("   2. No"),
            txt(" Esc to cancel"),
        ],
        cursor: (0, 0),
    };
    assert_eq!(squashed(&prompt.screen()), None);
    let dialog = Claude {
        footer: Some("Enter to select \u{b7} \u{2191}/\u{2193} to navigate"),
        ..boxed(&["hello"])
    };
    assert_eq!(squash_of(&dialog), None);
    let claude = boxed(&["hello"]);
    let mut survey = claude.drawn();
    let at = survey.rows.len() - 2;
    survey.rows.splice(
        at..at,
        [
            txt("\u{25cf} How is Claude doing this session? (optional)"),
            txt("  1: Bad    2: Fine    3: Good    0: Dismiss"),
        ],
    );
    assert_eq!(squashed(&survey.screen()), None);
    let mut drawn = claude.drawn();
    for y in [0, u16::try_from(drawn.rows.len()).expect("few rows") - 1] {
        drawn.cursor = (2, y);
        assert_eq!(squashed(&drawn.screen()), None, "y {y}");
    }
    let none = super::support::Drawn {
        cols: 100,
        rows: Vec::new(),
        cursor: (0, 0),
    };
    assert_eq!(squashed(&none.screen()), None);
}

#[test]
fn neg_none_when_the_rows_were_refused_before_they_were_split() {
    let history = Claude {
        label: Some("History 3/3"),
        ..boxed(&["old prompt"])
    };
    assert_eq!(squash_of(&history), None);
    assert_eq!(squash_of(&boxed(&rows(15))), None);
    let dim = Style {
        dim: true,
        ..Style::default()
    };
    let plain = Style::default();
    for lines in [
        vec![txt("one"), faint("hidden"), txt("three")],
        vec![styled(&[("ab ", dim), ("cd", plain)])],
        vec![styled(&[("abc ", plain), ("HIDDEN ", dim), ("def", plain)])],
    ] {
        assert_eq!(squash_of(&boxed_spans(lines)), None);
    }
}

#[test]
fn pos_the_squash_flags_ghost_text_also_when_the_draft_cannot() {
    assert!(!open(&boxed(&["look at these"])).ghost);
    assert!(!ghost_flag(&boxed(&["look at these"])));
    assert!(open(&ghost("look at these", " and more")).ghost);
    assert!(ghost_flag(&ghost("look at these", " and more")));
    let placeholder = ghost("[Image #1]", " tail");
    let unreadable = open(&placeholder);
    assert_eq!(unreadable.text, DraftText::Unreadable(Unreadable::Pasted));
    assert!(!unreadable.ghost);
    assert!(ghost_flag(&placeholder));
    assert_eq!(squash(&placeholder), "[Image#1]");
    assert!(!open(&boxed(&["[Image #1]"])).ghost);
    assert!(!ghost_flag(&boxed(&["[Image #1]"])));
}

#[test]
fn pos_a_trailing_or_two_way_box_keeps_the_ghost_flag() {
    let trailing = Claude {
        at: At {
            dx: 3,
            ..At::default()
        },
        ..ghost("", "run the tests")
    };
    assert_eq!(
        open(&trailing).text,
        DraftText::Unreadable(Unreadable::Trailing)
    );
    assert!(ghost_flag(&trailing));
    let lines = [
        format!("{} {}", "x".repeat(55), "y".repeat(60)),
        "z".repeat(60),
    ];
    let two_ways = Claude {
        ghost: Some(" tail".to_owned()),
        ..boxed(&lines)
    };
    assert_eq!(
        open(&two_ways).text,
        DraftText::Unreadable(Unreadable::Layout)
    );
    assert!(ghost_flag(&two_ways));
}

#[test]
fn pos_the_squash_removes_every_white_space_and_the_sig_is_16_lower_hex() {
    assert_eq!(squash(&boxed(&["a  b\u{a0}c"])), "abc");
    assert_eq!(squash(&boxed(&[""])), "");
    let sig = open(&boxed(&["a  b"])).sig.expect("a sig");
    assert_eq!(sig.len(), 16);
    assert!(
        sig.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
}
