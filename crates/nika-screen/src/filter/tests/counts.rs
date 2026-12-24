//! The counts of `CSI L M S T @ P X` over 400 (ruling P-1): they come out as 400, and the screen
//! of the widest and highest terminal is the same as with the count as it came.

use super::{PROFILES, run};
use crate::screen::Size;
use crate::{Filter, Profile, Term};

/// A full 400 x 200 screen with the cursor in the middle of it.
fn filled() -> Term {
    let mut term = Term::new(Size::new(400, 200).unwrap());
    for row in 1..=200 {
        let line = "abcdefgh".repeat(50);
        term.feed(format!("\x1b[{row};1H{line}").as_bytes());
    }
    term.feed(b"\x1b[100;3H");
    term
}

fn capped(last: char) {
    let raw = format!("\x1b[65535{last}");
    for profile in PROFILES {
        for count in ["65535", "401", "99999999", "000401", "401;7"] {
            let out = run(profile, &format!("a\x1b[{count}{last}z"));
            assert_eq!(out, format!("a\x1b[400{last}z"), "{count:?}");
            assert_eq!(run(profile, &out), out, "{count:?}");
        }
        for count in ["", "0", "400", "0400", "400;99999"] {
            let seq = format!("\x1b[{count}{last}");
            assert_eq!(run(profile, &seq), seq, "{seq:?}");
        }
    }
    let (mut as_sent, mut filtered) = (filled(), filled());
    let before = as_sent.screen();
    as_sent.feed(raw.as_bytes());
    filtered.feed(&Filter::new(Profile::Attach).feed(raw.as_bytes()));
    assert!(as_sent.screen() != before, "{last} changes the screen");
    assert!(as_sent.screen() == filtered.screen(), "{last}");
}

#[test]
fn neg_an_insert_line_count_over_400_becomes_400() {
    capped('L');
}

#[test]
fn neg_a_delete_line_count_over_400_becomes_400() {
    capped('M');
}

#[test]
fn neg_a_scroll_up_count_over_400_becomes_400() {
    capped('S');
}

#[test]
fn neg_a_scroll_down_count_over_400_becomes_400() {
    capped('T');
}

#[test]
fn neg_an_insert_character_count_over_400_becomes_400() {
    capped('@');
}

#[test]
fn neg_a_delete_character_count_over_400_becomes_400() {
    capped('P');
}

#[test]
fn neg_an_erase_character_count_over_400_becomes_400() {
    capped('X');
}
