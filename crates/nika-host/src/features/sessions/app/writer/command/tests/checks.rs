//! Each check right before a stroke: what changes between the wait and the send stops it.
//!
//! The readings of the plain road: 1 the first look, 2 before `/`, 3 the wait for it, 4 before
//! the rest, 5 the wait for the echo, 6 before Enter.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::features::sessions::domain::reading::{Ask, VimRead};

/// [`tweaked`] with a setup of its own.
fn tweaked_as(setup: Setup, tweak: fn(&mut Reading)) -> Rig {
    let screen = Box::new(Tweaked {
        inner: vt_screen(),
        tweak,
    });
    Rig::over(screen, setup, Vec::new(), Waits::default(), None)
}

/// From right after reading `n` on, `flag` is `on`, and a new reading is made to show it.
fn flip_at(rig: &Rig, n: usize, flag: &'static AtomicBool, on: bool) {
    at_reading(rig, move |reading, rig| {
        if reading == n {
            flag.store(on, Ordering::SeqCst);
            rig.act(Act::Busy(false));
        }
    });
}

/// Types `text` into the box right after reading `n`.
fn typed_after(rig: &Rig, n: usize, text: &'static str) {
    at_reading(rig, move |reading, rig| {
        if reading == n {
            rig.act(typed(text));
        }
    });
}

fn ask(reading: &mut Reading) {
    reading.ask = Some(Ask::Confirm);
}

// The box, right before the rest and before Enter.

#[test]
fn neg_a_box_that_changes_after_the_wait_for_the_echo_gets_no_enter() {
    let rig = Rig::idle();
    typed_after(&rig, 5, "x");

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT]));
}

#[test]
fn neg_a_box_that_changes_after_the_wait_for_the_slash_gets_no_rest() {
    let rig = Rig::idle();
    typed_after(&rig, 3, "x");

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH]));
}

// A question beside a box that reads right.

#[test]
fn neg_a_question_beside_the_slash_gets_no_rest() {
    let rig = tweaked_as(Setup::default(), |reading| {
        if reading.box_reads("/") {
            ask(reading);
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH]));
}

#[test]
fn neg_a_question_beside_the_command_gets_no_enter() {
    let rig = tweaked_as(Setup::default(), |reading| {
        if reading.box_reads("/exit") {
            ask(reading);
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT]));
}

#[test]
fn neg_a_question_beside_an_empty_insert_box_gets_no_command() {
    static ASK: AtomicBool = AtomicBool::new(false);
    let rig = tweaked_as(vim(Vim::Insert), |reading| {
        if ASK.load(Ordering::SeqCst) {
            ask(reading);
        }
    });
    flip_at(&rig, 1, &ASK, true);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[]));
}

#[test]
fn neg_a_question_beside_nikas_text_gets_no_c_u() {
    static ASK: AtomicBool = AtomicBool::new(false);
    let rig = tweaked_as(Setup::default(), |reading| {
        if ASK.load(Ordering::SeqCst) {
            ask(reading);
        }
    });
    flip_at(&rig, 6, &ASK, true);

    let answer = run_with(&rig, "/exit", no);

    assert_eq!(answer, untyped(ConflictReason::PromptOpen, true));
    assert_eq!(log(&rig), keys(&[SLASH, EXIT]));
}

// The history search.

#[test]
fn neg_a_history_search_that_closed_by_itself_gets_no_escape() {
    static CLOSED: AtomicBool = AtomicBool::new(false);
    let rig = tweaked_as(vim(Vim::Normal), |reading| {
        reading.history &= !CLOSED.load(Ordering::SeqCst);
    });
    flip_at(&rig, 3, &CLOSED, true);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH]));
}

#[test]
fn neg_an_empty_box_with_the_history_search_still_open_gets_no_i() {
    static OPEN: AtomicBool = AtomicBool::new(false);
    let rig = tweaked_as(vim(Vim::Normal), |reading| {
        reading.history |= OPEN.load(Ordering::SeqCst) && reading.box_reads("");
    });
    // 4: before the Escape, which draws the empty box.
    at_reading(&rig, |n, _| {
        if n == 4 {
            OPEN.store(true, Ordering::SeqCst);
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[SLASH, ESC]));
}

// `i` and the whole command.

#[test]
fn neg_text_that_comes_before_the_i_stops_it() {
    let rig = Rig::new(vim(Vim::Normal));
    rig.writer.learned(Editor::Vim);
    // 2: the look whether INSERT shows already.
    typed_after(&rig, 2, "note");

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[]));
}

#[test]
fn neg_text_in_the_insert_box_stops_the_whole_command() {
    let rig = Rig::new(vim(Vim::Insert));
    typed_after(&rig, 1, "note");

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[]));
}

#[test]
fn neg_an_insert_mode_that_is_left_stops_the_whole_command() {
    static LEFT: AtomicBool = AtomicBool::new(false);
    let rig = tweaked_as(vim(Vim::Insert), |reading| {
        if LEFT.load(Ordering::SeqCst) {
            reading.vim = Some(VimRead::Normal);
        }
    });
    flip_at(&rig, 1, &LEFT, true);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[]));
}

#[test]
fn neg_an_i_beside_a_vim_mark_proves_no_plain_editor() {
    static MARK: AtomicBool = AtomicBool::new(true);
    let rig = tweaked_as(Setup::default(), |reading| {
        if MARK.load(Ordering::SeqCst) && reading.box_reads("i") {
            reading.vim = Some(VimRead::Normal);
        }
    });
    rig.writer.learned(Editor::Vim);
    // 4 to 7: the wait for INSERT. The cleanup's readings show no mark, so they learn nothing.
    flip_at(&rig, 7, &MARK, false);

    assert_eq!(run(&rig), untyped(ConflictReason::ModeUnknown, false));

    assert_eq!(rig.writer.editor(), Editor::Vim);
}

#[test]
fn neg_an_i_that_shows_nowhere_proves_no_plain_editor() {
    let rig = quirky(Setup::default(), vec![swallow(1)]);
    rig.writer.learned(Editor::Vim);

    assert_eq!(run(&rig), untyped(ConflictReason::ModeUnknown, false));

    assert_eq!(rig.writer.editor(), Editor::Vim);
}

#[test]
fn neg_a_vim_mark_beside_the_slash_proves_no_plain_editor() {
    static MARK: AtomicBool = AtomicBool::new(true);
    let rig = tweaked_as(Setup::default(), |reading| {
        if MARK.load(Ordering::SeqCst) && reading.box_reads("/") {
            reading.vim = Some(VimRead::Insert);
        }
    });
    // Only the wait for the slash sees the mark.
    flip_at(&rig, 3, &MARK, false);

    assert_eq!(run(&rig), Ok(()));

    assert_eq!(rig.writer.editor(), Editor::Vim);
}
