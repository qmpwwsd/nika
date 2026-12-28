//! Rulings A, B and D: the cleanup gets out past an interrupt, a stroke that was not sent is
//! tried again, and every stroke rests on a reading.
//!
//! The readings of the plain road: 1 the first look, 2 before `/`, 3 the wait for it, 4 before
//! the rest, 5 the wait for the echo, 6 before Enter.

use super::*;
use crate::shared::clock::Clock;

// A: the cleanup goes through the interrupt slot.

#[test]
fn pos_after_an_interrupt_the_half_command_is_still_removed() {
    let rig = Rig::idle();
    at_reading(&rig, |n, rig| {
        if n == 4 {
            rig.interrupt();
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotIdle, false));

    assert_eq!(log(&rig), keys(&[SLASH, ESC, CU]));
}

#[test]
fn neg_a_slot_that_stays_taken_leaves_the_text_and_says_so() {
    let rig = Rig::idle();
    at_reading(&rig, |n, rig| {
        if n == 4 {
            let writer = rig.writer.upgrade().unwrap();
            std::mem::forget(writer.interrupt().unwrap());
            std::mem::forget(writer);
        }
    });
    let since = rig.clock.now();

    assert_eq!(run(&rig), untyped(ConflictReason::NotIdle, true));

    assert_eq!(log(&rig), keys(&[SLASH]));
    let waited = rig.clock.now().duration_since(since);
    assert!(waited >= Duration::from_secs(1), "{waited:?}");
}

#[test]
fn pos_a_slot_that_frees_in_time_lets_the_cleanup_out() {
    let rig = Rig::idle();
    at_reading(&rig, |n, rig| {
        if n == 4 {
            let writer = rig.writer.upgrade().unwrap();
            let (taken, wait) = mpsc::channel();
            thread::spawn(move || {
                let slot = writer.interrupt().unwrap();
                taken.send(()).unwrap();
                thread::sleep(Duration::from_millis(200));
                drop(slot);
            });
            wait.recv_timeout(WAIT).unwrap();
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotIdle, false));

    assert_eq!(log(&rig), keys(&[SLASH, CU]));
}

#[test]
fn neg_an_interrupt_before_the_first_stroke_types_and_removes_nothing() {
    let rig = Rig::new(vim(Vim::Insert));
    at_reading(&rig, |n, rig| {
        if n == 2 {
            rig.interrupt();
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotIdle, false));

    assert_eq!(log(&rig), keys(&[ESC]));
}

#[test]
fn neg_the_cleanup_after_an_interrupt_leaves_a_users_text() {
    let rig = Rig::idle();
    at_reading(&rig, |n, rig| {
        if n == 4 {
            rig.interrupt();
            rig.act(typed(" my note"));
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotIdle, true));

    assert_eq!(log(&rig), keys(&[SLASH, ESC]));
}

// B: `screen-changed` is tried again, 5 times in all.

/// A person writes right after each reading in `from..=to`.
fn person_at(rig: &Rig, from: usize, to: usize) {
    at_reading(rig, move |n, rig| {
        if (from..=to).contains(&n) {
            rig.person();
        }
    });
}

#[test]
fn pos_the_fifth_try_of_a_stroke_still_goes_out_once() {
    let rig = Rig::idle();
    person_at(&rig, 4, 7);

    assert_eq!(run(&rig), Ok(()));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT, ENTER]));
}

#[test]
fn neg_a_stroke_that_is_refused_5_times_is_given_up() {
    let rig = Rig::idle();
    person_at(&rig, 4, 8);

    assert_eq!(run(&rig), untyped(ConflictReason::ScreenChanged, false));

    assert_eq!(log(&rig), keys(&[SLASH, CU]));
}

#[test]
fn pos_enter_is_tried_again_with_a_new_last_look_and_goes_once() {
    static LOOKS: AtomicUsize = AtomicUsize::new(0);
    let rig = Rig::idle();
    person_at(&rig, 6, 6);

    let answer = run_with(&rig, "/exit", |_| {
        LOOKS.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });

    assert_eq!(answer, Ok(()));
    assert_eq!(LOOKS.load(Ordering::SeqCst), 2);
    assert_eq!(log(&rig), keys(&[SLASH, EXIT, ENTER]));
}

#[test]
fn neg_an_enter_that_is_refused_5_times_removes_the_text() {
    let rig = Rig::idle();
    person_at(&rig, 6, 10);

    assert_eq!(run(&rig), untyped(ConflictReason::ScreenChanged, false));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT, CU]));
}

// D: every stroke rests on a reading with nothing asked.

#[test]
fn neg_a_question_that_opens_before_the_first_stroke_gets_no_letter() {
    let rig = Rig::idle();
    at_reading(&rig, |n, rig| {
        if n == 1 {
            rig.act(prompt());
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::InputUnreadable, false));

    assert_eq!(log(&rig), keys(&[]));
}

#[test]
fn neg_a_question_that_opens_after_the_slash_gets_no_letter() {
    let rig = quirky(Setup::default(), vec![then(1, prompt())]);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH]));
    assert_eq!(read(&rig.machine).answered(), &[] as &[Vec<u8>]);
}
