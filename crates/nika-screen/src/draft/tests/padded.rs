//! D9: rows padded with spaces to the pane width. `read` compares every screen with its padded
//! form, so these cases also pin that trailing spaces come from the cells.

use super::support::{
    At, Claude, PROMPT, W, boxed, boxed_spans, fg, ghost_box, open, sentence, sig_of, styled,
    text_of, txt, wrap,
};
use crate::draft::{DraftText, Unreadable, draft};
use crate::screen::{Row, Style};

#[test]
fn pos_the_padded_screen_has_every_row_to_the_width() {
    let drawn = boxed(&["hello world"]).drawn();
    let texts = drawn.screen().texts();
    assert_eq!(texts[1].chars().count(), 13);
    for row in drawn.padded().rows {
        assert_eq!(row.cells().len(), 120);
        assert!(
            row.cells()
                .iter()
                .all(|cell| !cell.text.is_empty() || cell.wide != crate::screen::Wide::No)
        );
    }
}

#[test]
fn pos_a_live_one_line_draft_reads_without_the_padding() {
    let mut drawn = boxed(&["hello world"]).drawn();
    drawn.rows[1] = txt(&format!("{PROMPT}hello world{}", " ".repeat(120 - 13)));
    let screen = drawn.screen();
    assert_eq!(screen.rows[1].cells().len(), 120);
    assert_eq!(drawn.cursor, (13, 1));
    let shown = draft(&screen).expect("a box");
    assert_eq!(shown.text, DraftText::Text("hello world".to_owned()));
    assert!(shown.cursor_at_end);
    assert_eq!(shown.sig, Some(sig_of("text", "prompt", "hello world")));
}

#[test]
fn pos_a_live_empty_box_with_padding_is_empty_with_the_cursor_at_the_end() {
    let shown = open(&ghost_box("Try \"fix typecheck errors\""));
    assert_eq!(shown.text, DraftText::Empty);
    assert!(shown.cursor_at_end);
    assert_eq!(shown.suggestion, None);
    let yes = open(&ghost_box("yes"));
    assert_eq!(yes.suggestion.as_deref(), Some("yes"));
    assert!(yes.cursor_at_end);
}

#[test]
fn pos_padding_behind_a_ghost_is_dropped_and_the_users_space_before_a_hint_stays() {
    let completion = Claude {
        ghost: Some(" world".to_owned()),
        ..boxed(&["hello"])
    };
    let shown = open(&completion);
    assert_eq!(shown.text, DraftText::Text("hello".to_owned()));
    assert!(shown.cursor_at_end);
    let slash = styled(&[
        ("/compact", fg(153)),
        (" ", Style::default()),
        ("<optional custom summarization instructions>", fg(246)),
    ]);
    let shown = open(&boxed_spans(vec![slash]));
    assert_eq!(shown.text, DraftText::Text("/compact ".to_owned()));
    assert!(shown.cursor_at_end);
    // The row's text ends at the hint, so the space is not one that `Row::text` cuts.
    let row = Row::new(crate::fixture::span("a ", Style::default()));
    assert_eq!(row.text(), "a");
}

#[test]
fn pos_padding_on_every_row_of_a_wrapped_multi_line_draft() {
    let text = sentence(212);
    assert_eq!(text_of(&boxed(&wrap(&text, W))), text);
    assert_eq!(text_of(&boxed(&["first", "", "third"])), "first\n\nthird");
    assert_eq!(text_of(&boxed(&["first", ""])), "first\n");
    assert!(open(&boxed(&["first", ""])).cursor_at_end);
}

#[test]
fn neg_typed_trailing_spaces_are_seen_through_the_cursor_padded_or_not() {
    let at = |line: &str, x: Option<u16>, dx: i16| Claude {
        at: At { x, y: None, dx },
        ..boxed(&[line])
    };
    let trailing = DraftText::Unreadable(Unreadable::Trailing);
    assert_eq!(open(&at("abc", None, 3)).text, trailing);
    assert_eq!(open(&at("", Some(5), 0)).text, trailing);
    assert_eq!(
        open(&at("abc", None, 0)).text,
        DraftText::Text("abc".to_owned())
    );
}
