//! The roads through vim mode: `i` for INSERT, the history search and a stray `i`.

use super::*;

/// A Claude with no vim mode, of which nika believes that it has one.
fn believed_vim(quirks: Vec<Quirk>) -> Rig {
    let rig = quirky(Setup::default(), quirks);
    rig.writer.learned(Editor::Vim);
    rig
}

#[test]
fn neg_a_stray_i_is_removed_with_one_c_u() {
    let rig = believed_vim(Vec::new());

    assert_eq!(run(&rig), untyped(ConflictReason::ModeUnknown, false));

    assert_eq!(log(&rig), keys(&[I, CU]));
}

#[test]
fn neg_a_stray_i_of_a_command_is_removed_too() {
    let rig = believed_vim(Vec::new());

    let answer = run_with(&rig, "/clear", any);

    assert_eq!(answer, untyped(ConflictReason::ModeUnknown, false));
    assert_eq!(log(&rig), keys(&[I, CU]));
}

#[test]
fn neg_an_insert_box_that_holds_text_after_the_i_is_no_prompt_and_the_i_goes() {
    let rig = quirky(vim(Vim::Normal), vec![Quirk::Late { nth: 1 }]);
    rig.writer.learned(Editor::Vim);
    // A person's `i` reaches Claude before nika's, and its drawing is late.
    at_reading(&rig, |n, rig| {
        if n == 1 {
            rig.terminal.upgrade().unwrap().person_typed(I).unwrap();
            until("the i is there", || read(&rig.machine).log().len() == 1);
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[I, I, CU]));
}

#[test]
fn pos_an_i_that_lands_as_text_proves_a_plain_editor_for_the_next_command() {
    let rig = believed_vim(Vec::new());

    assert_eq!(run(&rig), untyped(ConflictReason::ModeUnknown, false));
    assert_eq!(rig.writer.editor(), Editor::Plain);
    assert_eq!(run(&rig), Ok(()));

    assert_eq!(log(&rig), keys(&[I, CU, SLASH, EXIT, ENTER]));
}

#[test]
fn neg_an_i_that_does_not_land_gets_no_c_u() {
    let rig = quirky(vim(Vim::Normal), vec![swallow(1)]);
    rig.writer.learned(Editor::Vim);

    assert_eq!(run(&rig), untyped(ConflictReason::ModeUnknown, false));

    assert_eq!(log(&rig), keys(&[I]));
}

#[test]
fn neg_a_box_that_holds_more_than_a_lone_i_gets_no_c_u() {
    let rig = believed_vim(vec![then(1, typed(" love it"))]);

    assert_eq!(run(&rig), untyped(ConflictReason::ModeUnknown, true));

    assert_eq!(log(&rig), keys(&[I]));
}

#[test]
fn pos_insert_that_shows_late_is_waited_for() {
    let rig = quirky(vim(Vim::Normal), vec![Quirk::Late { nth: 1 }]);
    rig.writer.learned(Editor::Vim);
    // 1: the first look. 2: before `i`. 3: before its stroke. 4 and 5: the wait for INSERT.
    at_reading(&rig, |n, rig| {
        if n == 4 {
            rig.late();
        }
    });

    assert_eq!(run(&rig), Ok(()));

    assert_eq!(log(&rig), keys(&[I, WHOLE, ENTER]));
}

#[test]
fn pos_both_waits_are_bounded_each_on_its_own() {
    let quirks = vec![Quirk::Late { nth: 1 }, Quirk::Late { nth: 2 }];
    let rig = quirky(vim(Vim::Normal), quirks);
    rig.writer.learned(Editor::Vim);
    let (terminal, machine) = (rig.terminal.clone(), rig.machine.clone());
    let late = thread::spawn(move || {
        for write in [1, 2] {
            until("the write is there", || read(&machine).log().len() == write);
            thread::sleep(Duration::from_millis(100));
            let drawn = read(&machine).late();
            terminal.feed(&drawn);
        }
    });

    assert_eq!(run_with(&rig, "/clear", any), Ok(()));

    late.join().unwrap();
    assert_eq!(log(&rig), keys(&[I, b"/clear", ENTER]));
}

#[test]
fn neg_a_history_search_that_does_not_close_gets_no_i() {
    let rig = quirky(vim(Vim::Normal), vec![swallow(2)]);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH, ESC]));
}

#[test]
fn neg_no_insert_after_the_history_search_types_no_command() {
    let rig = quirky(vim(Vim::Normal), vec![swallow(3)]);

    assert_eq!(run(&rig), untyped(ConflictReason::ModeUnknown, false));

    assert_eq!(log(&rig), keys(&[SLASH, ESC, I]));
}

#[test]
fn neg_the_undo_hold_keeps_the_escape_of_the_history_search() {
    let rig = Rig::new(vim(Vim::Normal));
    rig.writer.hold_undo();

    assert_eq!(run(&rig), untyped(ConflictReason::SurveyUndo, true));

    assert_eq!(log(&rig), keys(&[SLASH]));
}

// Ruling C: a hint that Claude wrapped reads as no history.

#[test]
fn neg_a_history_search_that_a_narrow_terminal_hides_gets_no_rest() {
    let rig = narrow(80, vim(Vim::Normal));

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH]));
    let last = rig.terminal.last().unwrap();
    assert!(!last.history, "the wrapped hint is not seen");
}
