//! D10: the drafts that must not be written over, and the order of their reasons.

use super::support::{
    At, Claude, boxed, boxed_spans, faint, open, read, reason, refused, styled, txt,
};
use crate::draft::{BoxMode, DraftText, Unreadable, draft};

fn labelled(label: &'static str, line: &str) -> Claude {
    Claude {
        label: Some(label),
        ..boxed(&[line])
    }
}

fn moved(line: &str, dx: i16) -> Claude {
    Claude {
        at: At {
            dx,
            ..At::default()
        },
        ..boxed(&[line])
    }
}

fn numbered(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("line {i}")).collect()
}

#[test]
fn neg_a_history_rule_is_history_with_the_whole_shape() {
    let shown = open(&labelled("History 3/3", "an old prompt for acme-api"));
    assert_eq!(shown, refused(Unreadable::History, BoxMode::Prompt, 2));
    let bash = Claude {
        bash: true,
        ..labelled("History 17/17", "ls")
    };
    assert_eq!(open(&bash), refused(Unreadable::History, BoxMode::Bash, 2));
}

#[test]
fn neg_14_and_15_box_rows_are_tall_and_13_are_readable() {
    let thirteen = open(&boxed(&numbered(13)));
    assert_eq!(thirteen.text, DraftText::Text(numbered(13).join("\n")));
    let fourteen = open(&boxed(&numbered(14)));
    assert_eq!(fourteen.text, DraftText::Unreadable(Unreadable::Tall));
    assert_eq!(fourteen.place.bottom - fourteen.place.top - 1, 14);
    assert_eq!(reason(&boxed(&numbered(15))), Unreadable::Tall);
}

#[test]
fn neg_a_pasted_placeholder_alone_or_inside_text_is_pasted() {
    let alone = open(&boxed(&["[Pasted text #4 +3 lines]"]));
    assert_eq!(alone, refused(Unreadable::Pasted, BoxMode::Prompt, 2));
    for lines in [
        vec!["[Pasted text #10]"],
        vec!["look at [Pasted text #4 +3 lines] and fix it"],
        vec!["first", "then [Pasted text #2] here"],
    ] {
        assert_eq!(reason(&boxed(&lines)), Unreadable::Pasted, "{lines:?}");
    }
    let ghost = Claude {
        ghost: Some(" x".to_owned()),
        ..boxed(&["[Pasted text #1 +10 lines]"])
    };
    assert!(matches!(open(&ghost).text, DraftText::Unreadable(_)));
}

#[test]
fn neg_text_that_only_resembles_the_placeholder_is_a_draft() {
    for line in ["[Pasted text]", "Pasted text #4", "[Pasted text #x]"] {
        assert_eq!(open(&boxed(&[line])).text, DraftText::Text(line.to_owned()));
    }
}

#[test]
fn neg_a_placeholder_broken_by_a_newline_or_a_wrap_is_still_pasted() {
    for lines in [
        ["look [Pasted text #4 +3", "lines] ok"],
        ["look [Pasted text #4", "+3 lines] ok"],
        ["[Pasted", "text #4]"],
        ["[Pasted  text", "#4  +3\n lines]"],
    ] {
        assert_eq!(reason(&boxed(&lines)), Unreadable::Pasted, "{lines:?}");
    }
    let row = format!("{} [Pasted text #4 +3", "a".repeat(10));
    let narrow = Claude {
        cols: 40,
        ..boxed(&[row.as_str(), "lines] ok"])
    };
    assert_eq!(reason(&narrow), Unreadable::Pasted);
}

#[test]
fn neg_a_dim_placeholder_is_pasted_not_an_empty_box() {
    let alone = Claude {
        ghost: Some("[Pasted text #1 +10 lines]".to_owned()),
        ..boxed(&[""])
    };
    assert_eq!(reason(&alone), Unreadable::Pasted);
    let split = boxed_spans(vec![faint("[Pasted text #4 +3"), faint("lines]")]);
    assert_eq!(reason(&split), Unreadable::Pasted);
    let after = Claude {
        ghost: Some(" [Pasted text #2]".to_owned()),
        ..boxed(&["hello"])
    };
    assert_eq!(reason(&after), Unreadable::Pasted);
}

#[test]
fn neg_an_image_placeholder_is_pasted_too() {
    for line in ["[Image #1]", "see [Image #12] above"] {
        assert_eq!(reason(&boxed(&[line])), Unreadable::Pasted, "{line}");
    }
    for line in ["[Image]", "[Image #x]"] {
        assert_eq!(open(&boxed(&[line])).text, DraftText::Text(line.to_owned()));
    }
}

#[test]
fn neg_a_history_label_with_other_spacing_is_still_history() {
    for label in ["History  3/3", "History 3 / 3", "History\u{a0}3/3"] {
        assert_eq!(
            reason(&labelled(label, "old")),
            Unreadable::History,
            "{label:?}"
        );
    }
    let other = open(&labelled("Histories 3/3", "old"));
    assert_eq!(other.text, DraftText::Text("old".to_owned()));
}

#[test]
fn neg_a_cursor_past_the_end_of_the_text_is_trailing() {
    let shown = open(&moved("abc", 3));
    assert_eq!(shown, refused(Unreadable::Trailing, BoxMode::Prompt, 2));
    assert_eq!(reason(&moved("abc", 1)), Unreadable::Trailing);
    let mut empty = boxed(&[""]);
    empty.at.x = Some(5);
    assert_eq!(reason(&empty), Unreadable::Trailing);
    assert_eq!(
        open(&moved("abc", 0)).text,
        DraftText::Text("abc".to_owned())
    );
}

#[test]
fn neg_a_row_with_one_leading_space_or_none_under_the_first_is_a_layout() {
    let mut drawn = boxed(&["first", "second"]).drawn();
    drawn.rows[2] = txt(" second");
    let shown = draft(&drawn.screen());
    assert_eq!(shown, Some(refused(Unreadable::Layout, BoxMode::Prompt, 3)));
    drawn.rows[2] = txt("second");
    let shown = draft(&drawn.screen()).expect("a box");
    assert_eq!(shown.text, DraftText::Unreadable(Unreadable::Layout));
}

#[test]
fn neg_the_reasons_keep_their_order() {
    let many: Vec<String> = vec!["[Pasted text #1]".to_owned(); 14];
    let history = Claude {
        label: Some("History 1/2"),
        ..boxed(&many)
    };
    assert_eq!(reason(&history), Unreadable::History);
    let mut drawn = boxed(&["[Pasted text #1]", "x"]).drawn();
    drawn.rows[2] = txt("x");
    let shown = draft(&drawn.screen()).expect("a box");
    assert_eq!(shown.text, DraftText::Unreadable(Unreadable::Layout));
    assert_eq!(reason(&boxed(&many)), Unreadable::Tall);
    let mut pasted = boxed(&["[Pasted text #1]"]);
    pasted.at.dx = 4;
    assert_eq!(reason(&pasted), Unreadable::Pasted);
    assert!(read(&boxed_spans(vec![styled(&[])])).is_some());
}
