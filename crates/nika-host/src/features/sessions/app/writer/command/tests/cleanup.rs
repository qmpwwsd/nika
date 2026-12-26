//! What removes nika's own text, and only that.

use super::*;
use crate::features::sessions::domain::reading::BoxRead;

/// 80 characters in two rows of a box of 56. No space: a broken word after a space reads two ways.
const LONG: &str =
    "/model-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn holds(text: &str) -> Reading {
    let mut reading = idle_reading();
    reading.input = Some(BoxRead {
        text: BoxText::Text(text.to_owned()),
        shell: false,
        sig: String::new(),
        cursor_at_end: true,
        ghost: false,
    });
    reading
}

#[test]
fn pos_a_start_of_nikas_own_text_counts_also_when_a_wrap_drops_a_space() {
    for text in [
        "/",
        "/model aaaa",
        "/model aaaabbbb",
        "/modelaaaa",
        "/model\u{a0}aaaa",
    ] {
        assert!(own_start(&holds(text), "/model aaaa bbbb"), "{text:?}");
    }
}

#[test]
fn neg_other_text_is_no_start_of_nikas_own() {
    let own = "/model aaaabbbb";
    for text in [
        "/model zzzz",
        "my draft\nmore",
        "/model aaaa\nbbbb extra",
        "/model aaaabbbbcccc",
        "   ",
    ] {
        assert!(!own_start(&holds(text), own), "{text:?}");
    }
    let mut shell = holds("/model");
    shell.input.iter_mut().for_each(|b| b.shell = true);
    let gone = Reading {
        input: None,
        ..idle_reading()
    };
    for reading in [shell, gone, idle_reading()] {
        assert!(!own_start(&reading, own), "{reading:?}");
    }
}

#[test]
fn pos_a_wrapped_remainder_takes_one_c_u_per_row() {
    let rig = narrow(60, Setup::default());

    let answer = run_with(&rig, LONG, no);

    assert_eq!(answer, untyped(ConflictReason::PromptOpen, false));
    assert_eq!(log(&rig), keys(&[SLASH, &LONG.as_bytes()[1..], CU, CU]));
}

#[test]
fn neg_a_dim_placeholder_is_not_nikas_text() {
    let rig = quirky(
        Setup {
            ghost: Some("Try \"fix lint errors\"".to_owned()),
            ..Setup::default()
        },
        vec![swallow(1)],
    );

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[SLASH]));
}

#[test]
fn neg_a_c_u_that_clears_nothing_ends_after_6() {
    let rig = quirky(Setup::default(), (3..=8).map(swallow).collect());

    let answer = run_with(&rig, "/exit", no);

    assert_eq!(answer, untyped(ConflictReason::PromptOpen, true));
    assert_eq!(log(&rig), keys(&[SLASH, EXIT, CU, CU, CU, CU, CU, CU]));
}

#[test]
fn neg_no_box_in_the_cleanup_gets_no_key() {
    let rig = quirky(Setup::default(), vec![then(2, prompt())]);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT]));
}

#[test]
fn neg_an_agent_that_ends_in_the_cleanup_gets_no_key() {
    let rig = Rig::idle();
    // 6: before Enter, where the last look refuses. 7: the cleanup's first.
    at_reading(&rig, |n, rig| {
        if n == 7 {
            rig.terminal.upgrade().unwrap().end();
        }
    });

    let answer = run_with(&rig, "/exit", no);

    assert_eq!(answer, untyped(ConflictReason::PromptOpen, true));
    assert_eq!(log(&rig), keys(&[SLASH, EXIT]));
}

#[test]
fn pos_a_redraw_that_comes_late_is_read_once_more_and_removed() {
    let rig = quirky(Setup::default(), vec![Quirk::Late { nth: 1 }]);
    // 3 to 6: the wait for the slash. 7: the cleanup, which still finds the box empty.
    at_reading(&rig, |n, rig| {
        if n == 7 {
            rig.late();
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, false));

    assert_eq!(log(&rig), keys(&[SLASH, CU]));
}

#[test]
fn neg_a_confirming_read_that_finds_no_box_sends_nothing() {
    let rig = quirky(Setup::default(), vec![swallow(1)]);
    at_reading(&rig, |n, rig| {
        // 7 is the cleanup's first look, so the confirming one sees the prompt.
        if n == 7 {
            rig.act(prompt());
        }
    });

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH]));
}
