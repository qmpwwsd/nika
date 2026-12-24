//! D11 and D12: screens with no plain box, and the cursor that decides.

use super::support::{
    AUTO, Claude, Drawn, PROMPT, Spans, boxed, open, read, rule, said, styled, txt,
};
use crate::draft::{DraftText, draft};
use crate::screen::Style;

fn mode_row() -> Spans {
    txt(&format!("  {AUTO}"))
}

fn screen_at(cols: u16, rows: Vec<Spans>, cursor: (u16, u16)) -> Option<crate::draft::Draft> {
    draft(&Drawn { cols, rows, cursor }.screen())
}

/// The box of `hello` with a status row and its own rule under Claude's lower rule.
fn with_status(row: Spans) -> Drawn {
    let mut drawn = boxed(&["hello"]).drawn();
    drawn.rows.splice(3..3, [row, rule(drawn.cols)]);
    drawn
}

// D11: no plain box.

#[test]
fn neg_an_unknown_footer_is_none_even_with_a_box_shaped_middle() {
    for footer in ["some footer nobody recognises", ""] {
        let claude = Claude {
            footer: Some(footer),
            ..boxed(&["hello"])
        };
        assert_eq!(read(&claude), None, "{footer:?}");
    }
}

#[test]
fn neg_a_permission_prompt_between_two_rules_is_none() {
    let prompt = vec![
        rule(40),
        txt("\u{276f} 1. Yes"),
        txt("  2. No"),
        rule(40),
        txt("  Esc to cancel"),
    ];
    assert_eq!(screen_at(40, prompt.clone(), (9, 1)), None);
    let footed = vec![
        rule(40),
        txt(&format!("{PROMPT}1. Yes")),
        txt("  2. No"),
        rule(40),
        mode_row(),
    ];
    let shown = screen_at(40, footed, (7, 2)).expect("the control is a draft");
    assert_eq!(said(&shown), "1. Yes\n2. No");
    let mut plain = prompt[..4].to_vec();
    plain.push(mode_row());
    assert_eq!(screen_at(40, plain, (7, 2)), None);
}

#[test]
fn neg_a_status_line_with_the_glyph_and_a_plain_space_is_not_the_box() {
    for (glyph, label) in [("\u{276f}", "main"), ("!", "3 warnings")] {
        let mut plain = with_status(txt(&format!("{glyph} {label}")));
        assert_eq!(draft(&plain.screen()), None, "{glyph} {label}");
        let end = u16::try_from(2 + label.len()).expect("short");
        plain.cursor = (end, 3);
        assert_eq!(draft(&plain.screen()), None, "{glyph} {label}, on it");
        let mut under = with_status(txt(&format!("{glyph}\u{a0}{label}")));
        under.cursor = (end, 3);
        let shown = draft(&under.screen()).expect("the control is a box");
        assert_eq!(said(&shown), label);
        let spaced = with_status(txt(&format!("{glyph}\u{a0}{label}")));
        assert_eq!(
            draft(&spaced.screen()),
            None,
            "the cursor is in the real box"
        );
    }
}

#[test]
fn pos_the_real_box_reads_with_text_or_empty_prompt_and_bash() {
    assert_eq!(
        open(&boxed(&["hello"])).text,
        DraftText::Text("hello".into())
    );
    assert_eq!(open(&boxed(&[""])).text, DraftText::Empty);
    let bash = |line: &str| Claude {
        bash: true,
        ..boxed(&[line])
    };
    assert_eq!(open(&bash("")).text, DraftText::Empty);
    assert_eq!(said(&open(&bash("echo hi"))), "echo hi");
    let mut drawn = boxed(&[""]).drawn();
    for glyph in [PROMPT, "\u{276f} "] {
        drawn.rows[1] = styled(&[
            (glyph, Style::default()),
            (&" ".repeat(118), Style::default()),
        ]);
        let shown = draft(&drawn.screen()).expect("a box");
        assert_eq!(shown.text, DraftText::Empty, "{glyph:?}");
    }
}

#[test]
fn neg_fewer_than_two_rules_or_nothing_between_them_is_none() {
    let box_row = txt(&format!("{PROMPT}hello"));
    for rows in [
        vec![txt("hello"), mode_row()],
        vec![rule(40), box_row, mode_row()],
        vec![rule(40), rule(40), mode_row()],
        vec![txt("hello"), rule(40), txt("x"), mode_row()],
    ] {
        assert_eq!(screen_at(40, rows, (2, 1)), None);
    }
}

#[test]
fn neg_a_first_row_that_is_no_prompt_row_is_none() {
    let first = |row: Spans| {
        let mut drawn = boxed(&["x"]).drawn();
        drawn.rows[1] = row;
        draft(&drawn.screen())
    };
    for row in [
        "\u{2315} Filter history\u{2026}",
        "plain text",
        "\u{276f}x",
        "!x",
        "   \u{276f}\u{a0}x",
        "",
    ] {
        assert_eq!(first(txt(row)), None, "{row:?}");
    }
    assert!(first(txt(&format!("{PROMPT}x"))).is_some());
}

// D12: the cursor decides.

#[test]
fn neg_a_status_line_under_the_rule_with_the_cursor_in_the_real_box_is_none() {
    let drawn = with_status(txt(&format!("{PROMPT}main")));
    assert_eq!(drawn.cursor.1, 1);
    assert_eq!(draft(&drawn.screen()), None);
    let mut hidden = drawn.screen();
    hidden.cursor.visible = false;
    assert_eq!(draft(&hidden), None, "an invisible cursor still has a row");
}

#[test]
fn neg_a_status_line_of_the_glyph_and_padding_gives_the_same_result() {
    let drawn = with_status(txt(&format!("\u{276f}{}", " ".repeat(119))));
    let mut under = drawn.clone();
    under.cursor = (2, 3);
    let shown = draft(&under.screen()).expect("the control is an empty box");
    assert_eq!(shown.text, DraftText::Empty);
    assert_eq!(draft(&drawn.screen()), None);
}

#[test]
fn neg_a_cursor_on_a_rule_or_outside_the_box_is_none() {
    let mut drawn = boxed(&["a", "b", "c"]).drawn();
    for y in [u16::MAX, 0, 4, 5, 6, 40] {
        drawn.cursor = (2, y);
        assert_eq!(draft(&drawn.screen()), None, "y {y}");
    }
}

#[test]
fn pos_a_normal_box_reads_with_the_cursor_on_any_of_its_rows() {
    let mut drawn = boxed(&["a", "b", "c"]).drawn();
    for y in [1, 2, 3] {
        drawn.cursor = (3, y);
        let shown = draft(&drawn.screen()).expect("a box");
        assert_eq!(shown.text, DraftText::Text("a\nb\nc".into()), "row {y}");
    }
}

#[test]
fn neg_only_the_row_of_the_cursor_counts_not_its_column() {
    let mut drawn = boxed(&["hello"]).drawn();
    for x in [0, 1, 7, u16::MAX] {
        drawn.cursor = (x, 1);
        assert!(draft(&drawn.screen()).is_some(), "x {x}");
    }
}
