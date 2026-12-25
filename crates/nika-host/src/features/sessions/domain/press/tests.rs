//! The press table: which strokes need a fresh reading, and what the screen refuses.

use nika_kernel::error::ConflictReason;
use nika_kernel::ids::PermissionMode;

use super::*;
use crate::features::sessions::domain::reading::{Ask, FooterRead, Reading, idle_reading};

const UNAVAILABLE: Result<(), Refused> = Err(Refused::Unavailable);
const BYPASS: Result<(), Refused> = Err(Refused::Why(ConflictReason::BypassPrompt));
const UNCLEAR: Result<(), Refused> = Err(Refused::Why(ConflictReason::ScreenUnclear));

/// The strokes that can answer a question. Claude takes a full-width digit as a digit.
fn answers() -> [Stroke<'static>; 8] {
    [
        Stroke::RawPaste("a"),
        Stroke::Key(NamedKey::Enter),
        Stroke::Key(NamedKey::BTab),
        Stroke::Digit(1),
        Stroke::Text("a1"),
        Stroke::Text("\u{ff11}"),
        Stroke::Text("a\u{ff11}"),
        Stroke::Paste("a"),
    ]
}

fn asked(ask: Ask, bypass_window: bool) -> Reading {
    Reading {
        footer: FooterRead::Unknown,
        ask: Some(ask),
        bypass_window,
        input: None,
        ..idle_reading()
    }
}

fn all_refused(reading: &Reading, refusal: Result<(), Refused>) {
    for stroke in answers() {
        assert_eq!(may_press(&stroke, Some(reading)), refusal, "{stroke:?}");
    }
}

#[test]
fn pos_each_named_key_stands_in_one_row_of_the_press_table() {
    assert_eq!(PLAIN.len(), 22);
    for key in NamedKey::ALL {
        let answers = matches!(key, NamedKey::Enter | NamedKey::BTab);
        assert_eq!(PLAIN.contains(&key), !answers, "{}", key.as_str());
        assert_eq!(
            needs_reading(&Stroke::Key(key)),
            answers,
            "{}",
            key.as_str()
        );
    }
}

#[test]
fn neg_an_input_that_no_row_names_counts_as_enter() {
    let without: Vec<NamedKey> = PLAIN
        .iter()
        .copied()
        .filter(|&key| key != NamedKey::Tab)
        .collect();
    let tab = Stroke::Key(NamedKey::Tab);
    let enter = Stroke::Key(NamedKey::Enter);
    assert!(needs_reading_by(&without, &tab));
    let prompt = asked(Ask::Prompt { bypass: true }, false);
    for reading in [None, Some(&prompt)] {
        let refused = may_press_by(&without, &tab, reading);
        assert!(refused.is_err());
        assert_eq!(refused, may_press_by(&without, &enter, reading));
    }
}

#[test]
fn neg_an_answer_without_a_reading_is_unavailable() {
    for stroke in answers() {
        assert_eq!(may_press(&stroke, None), UNAVAILABLE, "{stroke:?}");
    }
}

#[test]
fn neg_shift_tab_at_a_bypass_prompt_is_refused() {
    all_refused(&asked(Ask::Prompt { bypass: true }, false), BYPASS);
}

#[test]
fn neg_a_prompt_with_bypass_in_the_window_is_refused() {
    all_refused(&asked(Ask::Prompt { bypass: false }, true), BYPASS);
}

#[test]
fn neg_a_confirm_that_mentions_bypass_is_refused() {
    all_refused(&asked(Ask::Confirm, true), UNCLEAR);
}

#[test]
fn neg_a_dialog_that_mentions_bypass_is_refused() {
    let ask = Ask::Dialog {
        notes_open: false,
        bypass: false,
    };
    all_refused(&asked(ask, true), UNCLEAR);
    // Also under a mode line: the question takes the keys, not the box.
    let under = Reading {
        footer: FooterRead::Mode(PermissionMode::AcceptEdits),
        ..asked(ask, true)
    };
    all_refused(&under, UNCLEAR);
}

/// A dialog taller than the window says it itself: the word is above the last 15 rows.
#[test]
fn neg_a_dialog_with_its_own_bypass_flag_is_refused_whatever_the_window_says() {
    let ask = Ask::Dialog {
        notes_open: false,
        bypass: true,
    };
    for window in [false, true] {
        all_refused(&asked(ask, window), UNCLEAR);
    }
    for stroke in PLAIN.iter().map(|&key| Stroke::Key(key)) {
        let reading = asked(ask, false);
        assert_eq!(may_press(&stroke, Some(&reading)), Ok(()), "{stroke:?}");
    }
}

#[test]
fn neg_an_unread_dialog_that_mentions_bypass_is_refused() {
    all_refused(&asked(Ask::Unread { notes_open: false }, true), UNCLEAR);
}

#[test]
fn neg_an_unknown_footer_with_bypass_in_the_window_is_refused() {
    let reading = Reading {
        footer: FooterRead::Unknown,
        bypass_window: true,
        ..idle_reading()
    };
    all_refused(&reading, UNCLEAR);
}

#[test]
fn pos_an_answer_goes_on_a_screen_that_does_not_mention_bypass() {
    let screens = [
        idle_reading(),
        asked(Ask::Prompt { bypass: false }, false),
        asked(Ask::Confirm, false),
    ];
    for reading in screens {
        for stroke in answers() {
            assert_eq!(may_press(&stroke, Some(&reading)), Ok(()), "{reading:?}");
        }
    }
}

#[test]
fn pos_shift_tab_goes_with_a_readable_bypass_footer() {
    let reading = Reading {
        footer: FooterRead::Bypass,
        bypass_window: true,
        ..idle_reading()
    };
    let stroke = Stroke::Key(NamedKey::BTab);
    assert_eq!(may_press(&stroke, Some(&reading)), Ok(()));
}

#[test]
fn pos_a_plain_key_goes_at_a_bypass_prompt() {
    let prompt = asked(Ask::Prompt { bypass: true }, true);
    let plain = PLAIN.iter().map(|&key| Stroke::Key(key));
    for stroke in plain.chain([Stroke::Text("ab")]) {
        for reading in [None, Some(&prompt)] {
            assert_eq!(may_press(&stroke, reading), Ok(()), "{stroke:?}");
        }
    }
}

/// A text with a control character would be Enter or Shift-Tab on the terminal.
#[test]
fn neg_a_text_that_holds_a_key_is_never_pressed() {
    let long = "a".repeat(CHUNK_CHARS + 1);
    let reading = idle_reading();
    let hidden = ["\r", "a\n", "\x1b[Z", "\t", "\x7f", "\u{9b}Z", "", &long];
    for text in hidden {
        let stroke = Stroke::Text(text);
        assert!(needs_reading(&stroke), "{text:?}");
        assert_eq!(may_press(&stroke, Some(&reading)), UNAVAILABLE, "{text:?}");
        assert_eq!(stroke.bytes(), None, "{text:?}");
    }
}

#[test]
fn neg_a_paste_that_paste_text_did_not_leave_is_never_pressed() {
    let long = "a".repeat(16 * 1024 + 1);
    let reading = idle_reading();
    for text in ["a\r\nb", "a\x1b[201~\r", "", &long] {
        let stroke = Stroke::Paste(text);
        assert_eq!(may_press(&stroke, Some(&reading)), UNAVAILABLE);
        assert_eq!(stroke.bytes(), None);
    }
}

/// A paste with no marks is for a program that takes no paste: one line only, as `paste_text`
/// leaves it, and an answer like every paste.
#[test]
fn neg_a_raw_paste_of_more_than_one_line_is_never_pressed() {
    let long = "a".repeat(16 * 1024 + 1);
    let reading = idle_reading();
    for text in ["a\nb", "a\n", "a\tb", "a\rb", "a\x1bb", "", &long] {
        let stroke = Stroke::RawPaste(text);
        assert_eq!(may_press(&stroke, Some(&reading)), UNAVAILABLE);
        assert_eq!(stroke.bytes(), None);
    }
}

#[test]
fn pos_a_raw_paste_is_its_text_alone_and_shows_none_of_it() {
    let stroke = Stroke::RawPaste("canary");
    assert_eq!(stroke.bytes().as_deref(), Some(b"canary".as_slice()));
    assert_eq!(format!("{stroke:?}"), "RawPaste(6 chars)");
}

#[test]
fn neg_a_digit_past_nine_is_never_pressed() {
    let reading = idle_reading();
    for digit in [10, b'1', u8::MAX] {
        let stroke = Stroke::Digit(digit);
        assert_eq!(may_press(&stroke, Some(&reading)), UNAVAILABLE);
    }
}

#[test]
fn pos_each_stroke_has_its_bytes() {
    let full = "a".repeat(CHUNK_CHARS);
    let cases: [(Stroke<'_>, &[u8]); 5] = [
        (Stroke::Key(NamedKey::Up), b"\x1b[A"),
        (Stroke::Digit(2), b"2"),
        (Stroke::Text("ab"), b"ab"),
        (Stroke::Text(&full), full.as_bytes()),
        (Stroke::Paste("a\nb"), b"\x1b[200~a\nb\x1b[201~"),
    ];
    for (stroke, bytes) in cases {
        assert_eq!(stroke.bytes().as_deref(), Some(bytes), "{stroke:?}");
    }
}

#[test]
fn neg_debug_of_a_stroke_shows_no_key_or_text() {
    let shown = format!(
        "{:?}{:?}{:?}{:?}",
        Stroke::Key(NamedKey::Enter),
        Stroke::Digit(7),
        Stroke::Text("canary"),
        Stroke::Paste("canary"),
    );
    for secret in ["Enter", "7", "canary"] {
        assert!(!shown.contains(secret), "{shown}");
    }
}
