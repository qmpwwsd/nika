//! The read back of what was typed, before Enter.

use super::*;

#[test]
fn neg_a_wrong_echo_is_left_and_no_enter_goes() {
    let rig = quirky(Setup::default(), vec![then(2, typed("x"))]);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    // `/exitx` is no start of nika's own text, so it is not removed.
    assert_eq!(log(&rig), keys(&[SLASH, EXIT]));
}

#[test]
fn neg_a_part_echo_is_removed_and_no_enter_goes() {
    let rig = quirky(Setup::default(), vec![swallow(2)]);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT, CU]));
}

#[test]
fn neg_a_slash_that_never_shows_gets_nothing_more() {
    let rig = quirky(Setup::default(), vec![swallow(1)]);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[SLASH]));
}

#[test]
fn neg_a_second_row_after_the_command_is_left() {
    let rig = quirky(Setup::default(), vec![then(2, typed("\nmore"))]);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT]));
}

#[test]
fn neg_ghost_text_after_the_command_stops_the_enter() {
    let rig = tweaked(Vec::new(), |reading| {
        let whole = reading.box_reads("/exit");
        reading.input.iter_mut().for_each(|b| b.ghost |= whole);
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT, CU]));
}

#[test]
fn neg_a_last_look_that_refuses_removes_the_text() {
    let rig = Rig::idle();

    let answer = run_with(&rig, "/exit", no);

    assert_eq!(answer, untyped(ConflictReason::PromptOpen, false));
    assert_eq!(log(&rig), keys(&[SLASH, EXIT, CU]));
}

#[test]
fn pos_a_command_settles_the_same_way_as_exit() {
    let rig = quirky(Setup::default(), vec![Quirk::Late { nth: 2 }]);
    at_reading(&rig, |n, rig| {
        if n == 5 {
            rig.late();
        }
    });

    assert_eq!(run_with(&rig, "/compact", any), Ok(()));

    assert_eq!(log(&rig), keys(&[SLASH, b"compact", ENTER]));
}

#[test]
fn neg_a_box_of_typed_spaces_cannot_be_read_and_gets_nothing() {
    let rig = Rig::new(draft("  "));

    assert_eq!(run(&rig), untyped(ConflictReason::InputUnreadable, false));

    assert_eq!(log(&rig), keys(&[]));
}

#[test]
fn neg_an_unknown_screen_after_the_slash_gets_no_rest() {
    let rig = quirky(Setup::default(), vec![then(1, typed("x something else"))]);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH]));
}

#[test]
fn neg_a_screen_lost_after_the_slash_ends_the_typing() {
    let rig = Rig::breaks_on(Setup::default(), b"\xe2\x9d\xaf\xc2\xa0/");

    let lost = Err(Untyped {
        why: Refused::Unavailable,
        left: true,
    });
    assert_eq!(run(&rig), lost);

    assert_eq!(log(&rig), keys(&[SLASH]));
}
