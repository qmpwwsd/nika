//! Map row M15 (`pillShown`) and X1, the `scrolled` cases of `test/mirror.test.js`.

use crate::fixture::{row, screen, spans};
use crate::marks::scrolled_up;
use crate::screen::{Color, Row, Screen, Style};

const JUMP: &str = "Jump to bottom: fn+\u{2193} to scroll";
const NEW_ONE: &str = "1 new message: fn+\u{2193} to scroll";
const NEW_MANY: &str = "2 new messages: fn+\u{2193} to scroll";

fn style(fg: Color, bg: Color) -> Style {
    Style {
        fg,
        bg,
        ..Style::default()
    }
}

fn pill_style() -> Style {
    style(Color::Index(231), Color::Index(237))
}

/// A row of parts: `true` is drawn in the pill's colours.
fn parts(list: &[(&str, bool)]) -> Row {
    let cells: Vec<(&str, Style)> = list
        .iter()
        .map(|&(text, pill)| (text, if pill { pill_style() } else { Style::default() }))
        .collect();
    spans(&cells)
}

/// Claude's pill row: what the row holds left of the pill, then the words with a pad space.
fn pill(words: &str, left: &str) -> Row {
    parts(&[(left, false), (&format!(" {words} "), true)])
}

fn alt(rows: Vec<Row>) -> Screen {
    let mut shown = screen(120, rows, None);
    shown.alt = true;
    shown
}

fn up(rows: Vec<Row>) -> bool {
    scrolled_up(&alt(rows))
}

fn styled(text: &str) -> bool {
    up(vec![parts(&[(text, true)])])
}

fn blank_left() -> String {
    " ".repeat(40)
}

#[test]
fn neg_the_pill_text_without_its_colours_is_no_pill() {
    let on_default = style(Color::Index(231), Color::Default);
    assert!(!up(vec![spans(&[(JUMP, on_default)])]));
}

/// A view scrolled up, with its pill, for the hostile corpus.
pub(crate) fn corpus_screens() -> Vec<Screen> {
    vec![alt(vec![
        row("older output"),
        pill(JUMP, &blank_left()),
        row("  input"),
    ])]
}

// M15.

#[test]
fn pos_both_pill_texts_match_in_any_row() {
    let left = blank_left();
    assert!(up(vec![
        row("older output"),
        pill(JUMP, &left),
        row(""),
        row("  input")
    ]));
    assert!(up(vec![pill("Jump to bottom (click) \u{2193}", &left)]));
    assert!(up(vec![pill(JUMP, &left), row("a"), row("b"), row("c")]));
    assert!(up(vec![row("a"), row("b"), pill(JUMP, &left)]));
}

#[test]
fn pos_only_the_cell_of_the_first_letter_is_checked() {
    assert!(styled("Jump to bottom"));
    assert!(up(vec![parts(&[("Jump to ", true), ("bottom: x", false)])]));
    assert!(up(vec![parts(&[
        (" ", false),
        ("J", true),
        ("ump to bottom", false)
    ])]));
    let other = style(Color::Index(1), Color::Index(2));
    assert!(up(vec![spans(&[
        ("  ", Style::default()),
        ("Jump to bottom", pill_style()),
        (" ", other)
    ])]));
}

#[test]
fn neg_the_right_words_without_the_right_colours_are_no_pill() {
    let index = Color::Index;
    for style in [
        style(index(231), Color::Default),
        style(Color::Default, index(237)),
        style(index(231), index(236)),
        style(index(230), index(237)),
        style(Color::Rgb(255, 255, 255), index(237)),
        Style::default(),
    ] {
        let text = format!(" {JUMP} ");
        let rows = vec![spans(&[(" ", Style::default()), (&text, style)])];
        assert!(!up(rows), "{style:?}");
    }
    assert!(!up(vec![parts(&[("J", false), ("ump to bottom", true)])]));
}

#[test]
fn neg_other_words_and_plain_text_are_no_pill() {
    for text in [
        "Jump to bottomless",
        "xJump to bottom",
        "jump to bottom",
        "Jump  to bottom",
        "Jump to top",
        "",
    ] {
        assert!(!styled(text), "{text}");
    }
    assert!(!up(vec![row(JUMP)]));
}

#[test]
fn pos_the_pill_after_text_on_the_same_row_matches() {
    let left = format!("  14{}", blank_left());
    assert!(up(vec![
        row("older output"),
        pill(JUMP, &left),
        row(""),
        row("  input")
    ]));
    assert!(up(vec![pill(
        JUMP,
        "a transcript line that ends well before the pill"
    )]));
    assert!(up(vec![pill("Jump to bottom (click) \u{2193}", "  151 ")]));
    assert!(up(vec![pill(JUMP, "")]));
}

#[test]
fn pos_the_new_message_pill_matches_singular_and_plural() {
    let long = format!("  13{}", " ".repeat(41));
    for words in [
        NEW_ONE,
        NEW_MANY,
        "12 new messages: fn+\u{2193} to scroll",
        "999 new messages: fn+\u{2193} to scroll",
        "1 new message (click) \u{2193}",
    ] {
        for left in ["", blank_left().as_str(), &long, "text "] {
            let rows = vec![row("older output"), pill(words, left), row("  input")];
            assert!(up(rows), "{left:?} {words}");
        }
    }
}

#[test]
fn pos_the_occurrence_in_the_pill_colours_counts() {
    let jump = format!(" {JUMP} ");
    let many = format!(" {NEW_MANY} ");
    let one = format!(" {NEW_ONE} ");
    for rows in [
        parts(&[("Jump to bottom, ", false), (&jump, true)]),
        parts(&[(&jump, true), (" and Jump to bottom", false)]),
        parts(&[("1 new message and 2 new messages ", false), (&many, true)]),
        parts(&[("Jump to bottom or ", false), (&one, true)]),
    ] {
        assert!(up(vec![rows]));
    }
}

#[test]
fn neg_two_occurrences_without_the_pill_colours_are_no_pill() {
    assert!(!up(vec![row("Jump to bottom, Jump to bottom")]));
    let fg = style(Color::Index(231), Color::Default);
    let bg = style(Color::Default, Color::Index(237));
    assert!(!up(vec![spans(&[
        ("Jump to bottom ", fg),
        ("Jump to bottom", bg)
    ])]));
    let dark = style(Color::Index(231), Color::Index(236));
    assert!(!up(vec![spans(&[
        ("1 new message ", fg),
        ("2 new messages", dark)
    ])]));
    assert!(!up(vec![parts(&[
        ("Jump to bottom", false),
        (" x ", true)
    ])]));
}

#[test]
fn neg_the_new_message_words_without_the_pill_colours_are_no_pill() {
    let index = Color::Index;
    let styles = [
        style(index(231), Color::Default),
        style(Color::Default, index(237)),
        style(index(231), index(236)),
        style(index(230), index(237)),
        style(index(246), Color::Default),
        Style::default(),
    ];
    for style in styles {
        for words in [NEW_ONE, NEW_MANY] {
            let text = format!(" {words} ");
            let rows = vec![spans(&[("  13 ", Style::default()), (&text, style)])];
            assert!(!up(rows), "{style:?}");
        }
    }
    let rule = "\u{2500}".repeat(52);
    let divider = self::style(index(246), Color::Default);
    for words in ["1 new message", "2 new messages"] {
        let text = format!("{rule} {words} {rule}");
        assert!(!up(vec![spans(&[(&text, divider)])]), "{words}");
    }
    let quoted = [row(&format!("  {NEW_ONE}")), row(&format!("  {JUMP}"))];
    assert!(!up(quoted.to_vec()));
}

#[test]
fn neg_counts_outside_1_to_999_and_split_words_are_no_pill() {
    for text in [
        "0 new messages",
        "1000 new messages",
        "01 new message",
        "new messages",
        " new message",
        "x1 new message",
        "1 new messagesx",
        "1 new  message",
        "1 New message",
        "Jump to",
    ] {
        assert!(!styled(text), "{text}");
    }
    for (first, second) in [
        (" Jump to", "bottom: fn+\u{2193} to scroll"),
        (" 1 new", "message: fn+\u{2193} to scroll"),
        (" Jump to bot", "tom"),
    ] {
        let rows = vec![parts(&[(first, true)]), parts(&[(second, true)])];
        assert!(!up(rows), "{first}");
    }
}

#[test]
fn neg_empty_rows_and_words_without_a_style_are_no_pill() {
    assert!(!up(Vec::new()));
    assert!(!up(vec![row("")]));
    assert!(!up(vec![Row::new(Vec::new())]));
    for text in ["Jump to bottom", "1 new message", "text  1 new message "] {
        assert!(!up(vec![row(text)]), "{text}");
    }
    assert!(!styled(""));
}

#[test]
fn pos_wide_text_left_of_the_pill_does_not_shift_the_colours() {
    let wide = "\u{65e5}\u{672c}\u{8a9e}\u{65e5}\u{672c}\u{8a9e} ";
    assert!(up(vec![parts(&[(wide, false), ("Jump to bottom", true)])]));
    let before = format!("{wide}Jump ");
    assert!(!up(vec![parts(&[(&before, false), ("to bottom", true)])]));
}

// X1: the two `scrolled` cases, and the pill half of the case on `alt` in the etag.

#[test]
fn pos_alt_and_the_pill_on_screen_read_as_scrolled() {
    let left = " ".repeat(8);
    assert!(up(vec![row("old output"), pill(JUMP, &left), row("input")]));
    assert!(up(vec![pill("Jump to bottom (click) \u{2193}", &left)]));
    assert!(!up(vec![row("old output"), row("input")]));
}

#[test]
fn neg_without_alt_or_without_the_style_it_is_not_scrolled() {
    let left = " ".repeat(8);
    let off = screen(120, vec![pill(JUMP, &left)], None);
    assert!(!scrolled_up(&off));
    assert!(!up(vec![row(JUMP)]));
}

#[test]
fn pos_flipping_alt_alone_flips_the_answer_and_keeps_the_pill_row() {
    let mut shown = alt(vec![pill(JUMP, &blank_left())]);
    assert!(scrolled_up(&shown));
    let rows = shown.rows.clone();
    shown.alt = false;
    assert!(!scrolled_up(&shown));
    assert_eq!(shown.rows, rows);
}
