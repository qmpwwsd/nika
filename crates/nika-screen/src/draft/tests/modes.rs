//! D5, D6 and D8: bash mode, slash commands and their hint, the cursor and the sig.

use super::support::{
    At, Claude, bold, boxed, boxed_spans, fg, ghost_box, open, read, said, sig_of, styled, text_of,
    txt,
};
use crate::draft::{BoxMode, DraftText};
use crate::screen::Style;

fn bash(line: &str) -> Claude {
    Claude {
        bash: true,
        ..boxed(&[line])
    }
}

fn plain() -> Style {
    Style::default()
}

fn hinted(rows: Vec<(&str, Style)>) -> Claude {
    let spans = rows
        .into_iter()
        .map(|(text, style)| (text.to_owned(), style));
    boxed_spans(vec![spans.collect()])
}

fn at(mut claude: Claude, x: Option<u16>, y: Option<u16>, dx: i16) -> Claude {
    claude.at = At { x, y, dx };
    claude
}

// D5: bash mode.

#[test]
fn pos_a_bash_box_is_bash_mode_and_its_text_has_no_mark() {
    let claude = bash("ls -la");
    let shown = open(&claude);
    assert_eq!(shown.mode, BoxMode::Bash);
    assert_eq!(said(&shown), "ls -la");
    assert_eq!(shown.sig, Some(sig_of("text", "bash", "ls -la")));
    assert!(shown.cursor_at_end);
    let insert = Claude {
        insert: true,
        ..claude
    };
    assert_eq!(text_of(&insert), "ls -la");
}

#[test]
fn pos_the_dim_bash_placeholder_is_an_empty_bash_box() {
    let claude = Claude {
        ghost: Some("Try \"npm test\"".to_owned()),
        ..bash("")
    };
    let shown = open(&claude);
    assert_eq!(shown.text, DraftText::Empty);
    assert_eq!(shown.mode, BoxMode::Bash);
    assert_eq!(shown.suggestion, None);
}

#[test]
fn pos_the_sig_differs_by_mode_for_the_same_text() {
    assert_ne!(open(&boxed(&["ls"])).sig, open(&bash("ls")).sig);
}

#[test]
fn pos_a_bash_box_with_a_permission_mode_footer_is_read_too() {
    let claude = Claude {
        footer: Some("\u{23f5}\u{23f5} auto mode on"),
        ..bash("ls")
    };
    let shown = open(&claude);
    assert_eq!(shown.mode, BoxMode::Bash);
    assert_eq!(said(&shown), "ls");
}

#[test]
fn neg_the_shell_footer_does_not_open_a_prompt_box_nor_an_unknown_one_a_bash_box() {
    let shell = Claude {
        footer: Some("! for shell mode"),
        ..boxed(&["ls"])
    };
    assert_eq!(read(&shell), None);
    let unknown = Claude {
        footer: Some("some footer nobody recognises"),
        ..bash("ls")
    };
    assert_eq!(read(&unknown), None);
}

// D6: slash commands and the argument hint.

#[test]
fn pos_a_typed_command_is_text() {
    assert_eq!(text_of(&boxed(&["/com"])), "/com");
}

#[test]
fn pos_the_command_word_is_real_and_the_hint_at_the_cursor_is_ghost() {
    let claude = hinted(vec![
        ("/compact", fg(153)),
        (" ", plain()),
        ("<optional custom summarization instructions>", fg(246)),
    ]);
    let shown = open(&claude);
    assert_eq!(said(&shown), "/compact ");
    assert!(shown.cursor_at_end);
    assert_eq!(shown.suggestion, None);
}

#[test]
fn pos_the_column_of_the_hint_counts_wide_characters_as_two_cells() {
    let claude = hinted(vec![
        ("\u{65e5}\u{672c}\u{8a9e} ", plain()),
        ("<hint>", fg(246)),
    ]);
    let shown = open(&claude);
    assert_eq!(said(&shown), "\u{65e5}\u{672c}\u{8a9e} ");
    assert!(shown.cursor_at_end);
}

#[test]
fn neg_the_hint_one_column_left_of_the_cursor_is_real_text() {
    let claude = hinted(vec![
        ("/compact", fg(153)),
        (" ", plain()),
        ("<optional>", fg(246)),
    ]);
    let shown = open(&at(claude, None, None, 1));
    assert_eq!(said(&shown), "/compact <optional>");
    assert!(!shown.cursor_at_end);
}

#[test]
fn neg_a_246_run_away_from_the_cursor_row_or_before_it_is_real_text() {
    let claude = hinted(vec![("note ", plain()), ("<x>", fg(246))]);
    for col in [8, 10] {
        let shown = open(&at(claude.clone(), Some(col), None, 0));
        assert_eq!(said(&shown), "note <x>", "cursor at {col}");
    }
    assert_eq!(read(&at(claude, None, Some(0), 0)), None);
    let two = boxed_spans(vec![
        txt("first"),
        styled(&[("note ", plain()), ("<x>", fg(246))]),
    ]);
    let shown = open(&at(two.clone(), Some(7), Some(1), 0));
    assert_eq!(said(&shown), "first\nnote <x>");
}

#[test]
fn neg_only_fg_246_is_the_hint_and_dim_246_is_ghost_by_the_dim_rule() {
    let other = hinted(vec![("/compact ", plain()), ("<optional>", fg(39))]);
    assert_eq!(
        text_of(&at(other, Some(11), None, 0)),
        "/compact <optional>"
    );
    let faded = Style {
        dim: true,
        ..fg(246)
    };
    let claude = hinted(vec![("/compact ", plain()), ("<optional>", faded)]);
    assert_eq!(text_of(&at(claude, Some(11), None, 0)), "/compact ");
}

#[test]
fn neg_a_246_run_before_the_cursor_is_real_text() {
    let claude = hinted(vec![("see ", fg(246)), ("web-shop", plain())]);
    assert_eq!(text_of(&at(claude, Some(14), None, 0)), "see web-shop");
}

// D8: cursor and sig.

#[test]
fn pos_cursor_at_end_is_true_at_the_end_and_false_left_of_it() {
    let line = boxed(&["hello world"]);
    assert!(open(&line).cursor_at_end);
    assert_eq!(line.drawn().cursor, (13, 1));
    let insert = Claude {
        insert: true,
        ..line.clone()
    };
    assert!(open(&insert).cursor_at_end);
    let normal = open(&at(line.clone(), None, None, -1));
    assert!(!normal.cursor_at_end);
    assert_eq!(said(&normal), "hello world");
    assert!(!open(&at(line.clone(), None, None, -6)).cursor_at_end);
    assert!(!open(&at(line, Some(2), None, 0)).cursor_at_end);
}

#[test]
fn neg_cursor_at_end_is_false_when_the_cursor_is_on_another_row() {
    assert!(!open(&at(boxed(&["a", "b"]), None, Some(1), 0)).cursor_at_end);
    assert!(!open(&at(boxed(&["hello", "x"]), Some(7), Some(1), 0)).cursor_at_end);
}

#[test]
fn pos_an_empty_box_has_the_cursor_at_column_2_at_the_end() {
    assert!(open(&boxed(&[""])).cursor_at_end);
    assert!(open(&ghost_box("yes")).cursor_at_end);
}

#[test]
fn pos_the_sig_is_stable_across_styles_and_cursors_and_differs_by_text() {
    let first = open(&boxed(&["fix the build"]));
    let styled_box = at(
        hinted(vec![("fix ", fg(153)), ("the build", bold())]),
        None,
        None,
        -3,
    );
    let second = open(&styled_box);
    assert_eq!(second.text, first.text);
    assert_eq!(second.sig, first.sig);
    assert_ne!(open(&boxed(&["fix the builds"])).sig, first.sig);
    assert_ne!(open(&boxed(&["fix  the build"])).sig, first.sig);
}
