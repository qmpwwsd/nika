//! D2, D4 and D7: ghost text, dim runs beside real text and the ghost flag.

use super::support::{
    At, Claude, bold, boxed, boxed_spans, dim, empty_box, faint, fg, ghost_box, open, read, reason,
    reverse, said, styled, text_of, txt,
};
use crate::draft::{DraftText, Unreadable, draft};
use crate::screen::Style;

fn plain() -> Style {
    Style::default()
}

fn at_x(claude: Claude, x: u16) -> Claude {
    Claude {
        at: At {
            x: Some(x),
            ..At::default()
        },
        ..claude
    }
}

fn after(ghost: &str, dx: i16) -> Claude {
    Claude {
        ghost: Some(ghost.to_owned()),
        at: At {
            dx,
            ..At::default()
        },
        ..boxed(&["hello"])
    }
}

// D2: empty box and ghost text.

#[test]
fn pos_the_glyph_and_a_no_break_space_alone_is_empty() {
    assert_eq!(open(&boxed(&[""])), empty_box(None, false, false));
}

#[test]
fn pos_the_glyph_alone_and_a_row_of_spaces_are_empty_too() {
    let mut drawn = boxed(&[""]).drawn();
    drawn.rows[1] = txt("\u{276f}");
    assert_eq!(
        draft(&drawn.screen()).expect("a box").text,
        DraftText::Empty
    );
    let spaces = at_x(boxed(&["   "]), 2);
    assert_eq!(open(&spaces).text, DraftText::Empty);
    assert_eq!(reason(&boxed(&["   "])), Unreadable::Trailing);
}

#[test]
fn pos_the_dim_try_placeholder_is_empty_and_no_suggestion() {
    let shown = open(&ghost_box("Try \"fix typecheck errors\""));
    assert_eq!(shown, empty_box(None, false, true));
}

#[test]
fn pos_a_dim_word_in_an_empty_box_is_returned_as_the_suggestion() {
    assert_eq!(open(&ghost_box("yes")), empty_box(Some("yes"), false, true));
    let cleaned = open(&ghost_box("  run the tests in\tacme-api  "));
    assert_eq!(
        cleaned.suggestion.as_deref(),
        Some("run the tests in acme-api")
    );
    let long = open(&ghost_box(&"z".repeat(300)));
    assert_eq!(long.suggestion.map(|s| s.len()), Some(200));
}

#[test]
fn pos_a_reverse_first_character_over_a_dim_rest_is_the_placeholder_under_the_cursor() {
    let yes = at_x(
        boxed_spans(vec![styled(&[("y", reverse()), ("es", dim())])]),
        2,
    );
    let shown = open(&yes);
    assert_eq!(shown.text, DraftText::Empty);
    assert_eq!(shown.suggestion.as_deref(), Some("yes"));
    let try_it = styled(&[("T", reverse()), ("ry \"fix lint errors\"", dim())]);
    let shown = open(&at_x(boxed_spans(vec![try_it]), 2));
    assert_eq!(shown.text, DraftText::Empty);
    assert_eq!(shown.suggestion, None);
}

#[test]
fn pos_a_suggestion_that_wraps_onto_a_ghost_only_row_is_one_suggestion() {
    let claude = boxed_spans(vec![
        faint("add a test for the retry loop and"),
        faint("check the backoff"),
    ]);
    let shown = open(&claude);
    assert_eq!(shown.text, DraftText::Empty);
    assert_eq!(
        shown.suggestion.as_deref(),
        Some("add a test for the retry loop and check the backoff")
    );
}

#[test]
fn pos_ghost_text_after_real_text_is_dropped_and_there_is_no_suggestion() {
    let shown = open(&after(" world", 0));
    assert_eq!(said(&shown), "hello");
    assert_eq!(shown.suggestion, None);
    assert!(shown.cursor_at_end);
}

#[test]
fn neg_text_that_looks_like_the_placeholder_but_is_not_dim_is_a_draft() {
    let shown = open(&boxed(&["Try \"edit foo\""]));
    assert_eq!(said(&shown), "Try \"edit foo\"");
    assert_eq!(shown.suggestion, None);
}

#[test]
fn neg_a_reverse_character_with_real_text_after_it_is_real_text() {
    let claude = boxed_spans(vec![styled(&[("a", reverse()), ("bc", plain())])]);
    assert_eq!(text_of(&claude), "abc");
    let only = boxed_spans(vec![styled(&[("T", reverse())])]);
    assert_eq!(text_of(&only), "T");
}

#[test]
fn neg_a_bold_coloured_or_underlined_run_is_real_text() {
    let underlined = Style {
        underline: true,
        ..fg(39)
    };
    let claude = boxed_spans(vec![styled(&[("see ", bold()), ("web-shop", underlined)])]);
    assert_eq!(text_of(&claude), "see web-shop");
}

// D4: dim runs and real text.

fn layout(claude: &Claude) {
    let shown = open(claude);
    assert_eq!(shown.text, DraftText::Unreadable(Unreadable::Layout));
    assert_eq!(shown.sig, None);
}

#[test]
fn pos_a_box_with_no_real_text_has_every_dim_run_as_ghost() {
    let claude = boxed_spans(vec![
        faint("first half of a long suggestion"),
        faint("second half"),
    ]);
    let shown = open(&claude);
    assert_eq!(shown.text, DraftText::Empty);
    assert_eq!(
        shown.suggestion.as_deref(),
        Some("first half of a long suggestion second half")
    );
    assert_eq!(
        open(&ghost_box("Try \"fix lint errors\"")).text,
        DraftText::Empty
    );
}

#[test]
fn pos_a_trailing_dim_run_at_the_cursor_on_its_row_is_a_completion_ghost() {
    let shown = open(&after(" world", 0));
    assert_eq!(said(&shown), "hello");
    assert!(shown.cursor_at_end);
    assert_eq!(shown.suggestion, None);
    let two = Claude {
        ghost: Some(" three".to_owned()),
        ..boxed(&["one", "two"])
    };
    assert_eq!(text_of(&two), "one\ntwo");
    let insert = Claude {
        insert: true,
        ..after(" world", 0)
    };
    assert_eq!(text_of(&insert), "hello");
    let blank = boxed_spans(vec![txt("hello"), faint("more")]);
    assert_eq!(text_of(&blank), "hello\n");
}

#[test]
fn neg_a_dim_row_between_two_rows_of_real_text_is_a_layout() {
    layout(&boxed_spans(vec![
        txt("one"),
        faint("hidden"),
        txt("three"),
    ]));
}

#[test]
fn neg_dim_text_before_or_in_the_middle_of_real_text_is_a_layout() {
    layout(&boxed_spans(vec![styled(&[
        ("ab ", dim()),
        ("cd", plain()),
    ])]));
    layout(&boxed_spans(vec![styled(&[
        ("abc ", plain()),
        ("HIDDEN ", dim()),
        ("def", plain()),
    ])]));
    let split = styled(&[("ab", plain()), ("XX", dim()), ("cd", plain())]);
    layout(&at_x(boxed_spans(vec![split]), 4));
}

#[test]
fn neg_a_trailing_dim_run_away_from_the_cursor_is_a_layout() {
    layout(&after(" world", -1));
    layout(&after(" world", 1));
    let other = styled(&[("one", plain()), (" x", dim())]);
    layout(&boxed_spans(vec![other, txt("two")]));
    let mut claude = Claude {
        ghost: Some(" world".to_owned()),
        ..boxed(&["first", "hello"])
    };
    claude.at = At {
        x: Some(2),
        y: Some(1),
        dx: 0,
    };
    layout(&claude);
    let mut top = after(" world", 0);
    top.at.y = Some(0);
    assert_eq!(read(&top), None);
}

#[test]
fn neg_two_dim_runs_next_to_real_text_are_a_layout_even_with_one_at_the_cursor() {
    let ends = styled(&[("x", dim()), ("abc", plain()), (" tail", dim())]);
    layout(&at_x(boxed_spans(vec![ends]), 5));
    let apart = styled(&[
        ("abc", plain()),
        (" one", dim()),
        (" ", plain()),
        ("two", dim()),
    ]);
    layout(&at_x(boxed_spans(vec![apart]), 5));
}

#[test]
fn neg_a_reverse_first_character_is_ghost_only_over_a_dim_rest_on_the_first_row() {
    let some = styled(&[("a", reverse()), ("b", plain()), ("c", dim())]);
    assert_eq!(text_of(&boxed_spans(vec![some])), "ab");
    let second = styled(&[("d", reverse()), ("ef", dim())]);
    assert_eq!(text_of(&boxed_spans(vec![txt("abc"), second])), "abc\nd");
    let all = styled(&[("a", reverse()), ("b", plain())]);
    assert_eq!(text_of(&boxed_spans(vec![all])), "ab");
}

// D7: the ghost flag.

#[test]
fn pos_plain_typed_text_and_an_empty_box_have_no_ghost() {
    let cursor_on_text = styled(&[("a", reverse()), ("bc", plain())]);
    let coloured = styled(&[("note ", plain()), ("<x>", fg(246))]);
    let bash = Claude {
        bash: true,
        ..boxed(&["x"])
    };
    for claude in [
        boxed(&["hello"]),
        boxed(&["one", "two"]),
        boxed(&[""]),
        boxed_spans(vec![cursor_on_text]),
        at_x(boxed_spans(vec![coloured]), 10),
        bash,
    ] {
        assert!(!open(&claude).ghost);
    }
}

#[test]
fn pos_a_suggestion_the_placeholder_and_a_completion_are_ghost() {
    let suggestion = open(&ghost_box("run the tests in acme-api"));
    assert!(suggestion.ghost);
    assert_eq!(
        suggestion.suggestion.as_deref(),
        Some("run the tests in acme-api")
    );
    assert!(open(&ghost_box("Try \"fix lint errors\"")).ghost);
    let completion = open(&after(" world", 0));
    assert!(completion.ghost);
    assert_eq!(said(&completion), "hello");
    let wrapped = boxed_spans(vec![
        faint("first half of a long suggestion"),
        faint("second half"),
    ]);
    assert!(open(&wrapped).ghost);
}

#[test]
fn pos_the_argument_hint_and_a_reverse_cursor_over_the_placeholder_are_ghost() {
    let hint = styled(&[
        ("/compact", fg(153)),
        (" ", plain()),
        ("<optional custom summarization instructions>", fg(246)),
    ]);
    let shown = open(&boxed_spans(vec![hint]));
    assert!(shown.ghost);
    assert_eq!(said(&shown), "/compact ");
    let yes = styled(&[("y", reverse()), ("es", dim())]);
    assert!(open(&at_x(boxed_spans(vec![yes]), 2)).ghost);
}

#[test]
fn neg_an_unreadable_box_reports_no_ghost() {
    let history = Claude {
        label: Some("History 3/3"),
        ghost: Some(" x".to_owned()),
        ..boxed(&["old prompt"])
    };
    assert!(!open(&history).ghost);
    assert!(!open(&boxed(&["[Pasted text #4 +3 lines]"])).ghost);
}
