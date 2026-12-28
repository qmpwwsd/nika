//! Output that has arrived and that no reading shows yet: nika's letters and its C-u wait for it,
//! read again and refuse.

use super::*;

/// A rig whose screen stays unread for half a second after output.
fn slow_to_read() -> Rig {
    let waits = Waits {
        quiet: Duration::from_millis(500),
        quiet_max: WAIT,
        ..Waits::default()
    };
    Rig::build(Setup::default(), Vec::new(), waits, None)
}

/// Shows `act` right after reading `n`: it is parsed and not read when the stroke comes.
fn unread_after(rig: &Rig, n: usize, act: fn() -> Act) {
    at_reading(rig, move |reading, rig| {
        if reading == n {
            rig.act(act());
            let terminal = rig.terminal.upgrade().unwrap();
            until("the output is parsed", || terminal.is_unread());
        }
    });
}

#[test]
fn neg_a_slash_waits_for_a_prompt_that_is_not_read_and_is_not_sent() {
    let rig = slow_to_read();
    unread_after(&rig, 2, prompt);

    assert_eq!(run(&rig), untyped(ConflictReason::InputUnreadable, false));

    assert_eq!(log(&rig), keys(&[]));
}

#[test]
fn neg_the_rest_waits_for_a_prompt_that_is_not_read_and_is_not_sent() {
    let rig = slow_to_read();
    unread_after(&rig, 4, prompt);

    assert_eq!(run(&rig), untyped(ConflictReason::NotAtPrompt, true));

    assert_eq!(log(&rig), keys(&[SLASH]));
}

#[test]
fn neg_a_cleanup_c_u_waits_for_a_users_draft_that_is_not_read_and_is_not_sent() {
    let rig = slow_to_read();
    // 7: the cleanup's first look, after `last` refused at 6.
    unread_after(&rig, 7, || typed(" my note"));

    let answer = run_with(&rig, "/exit", no);

    assert_eq!(answer, untyped(ConflictReason::PromptOpen, true));
    assert_eq!(log(&rig), keys(&[SLASH, EXIT]));
}
