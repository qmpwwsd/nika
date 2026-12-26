//! What changes under an End while it works: a turn that starts, one that ends, a dialog that
//! opens, a Stop of the user and an agent that goes.

use std::sync::atomic::{AtomicUsize, Ordering};

use fake_claude::machine::Act;

use super::*;
use crate::features::control::app::drawn_tests::unread;
use crate::features::sessions::{TerminalSink, Wait};

/// How many readings an End of an idle agent takes; the last one is that of its Enter.
fn readings_of_an_end() -> usize {
    let agent = idle();
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    agent.rig.after_readings(&writer(&agent), move |n| {
        seen.store(n, Ordering::SeqCst);
        None
    });
    assert_eq!(by_app(&agent), ended(true));
    count.load(Ordering::SeqCst)
}

#[test]
fn neg_a_turn_that_starts_after_the_second_look_gets_no_enter() {
    let enter = readings_of_an_end();
    assert!(enter > 4, "{enter}");
    // Reading 3 is the second look. A turn after the reading of Enter is not seen.
    for start in 3..enter {
        let agent = idle();
        agent.rig.after_readings(&writer(&agent), move |n| {
            (n == start).then_some(Act::Busy(true))
        });

        assert_eq!(refused(by_app(&agent)), untouched("not-idle"), "{start}");

        assert_eq!(log(&agent), "/exit\x15", "{start}");
        assert_eq!(writer(&agent).exit_typed_at(), None, "{start}");
    }
}

#[test]
fn pos_a_dialog_that_opens_before_the_escape_of_a_turn_is_declined() {
    let agent = with(busy());
    let (_, rows) = &unread()[0];
    let drawn = format!("\x1b[2J\x1b[H{}", rows.join("\r\n"));
    let terminal = Arc::clone(&agent.rig.terminal);
    agent.rig.after_readings(&writer(&agent), move |n| {
        if n == 1 {
            terminal.feed(drawn.as_bytes());
        }
        None
    });

    assert_eq!(by_app(&agent), ended(true));

    assert_eq!(log(&agent), "\x1b/exit\r");
}

#[test]
fn pos_a_turn_that_ends_before_its_escape_is_looked_at_again() {
    let agent = with(busy());
    agent
        .rig
        .after_readings(&writer(&agent), |n| (n == 1).then_some(Act::Busy(false)));

    assert_eq!(by_app(&agent), ended(true));

    assert_eq!(log(&agent), "/exit\r");
}

#[test]
fn neg_a_stop_of_the_user_that_did_not_end_the_turn_leaves_end_nothing_to_type() {
    let agent = quirky(busy(), vec![Quirk::Swallow { nth: 1 }]);
    let writer = writer(&agent);

    let answer = drive(&agent, move |service, id| {
        let held = writer.hold(Wait::No).unwrap();
        service.stop(id).unwrap();
        service.end_held(id, &writer, held, EndBy::App)
    });

    // End's own Escape ends the turn; the user's one takes the typing away.
    assert_eq!(refused(answer), pressed("not-idle", 1));
    assert_eq!(log(&agent), "\x1b\x1b");
}

#[test]
fn neg_an_agent_that_goes_after_the_escape_says_of_the_escape() {
    let agent = with(busy());
    let (terminal, machine) = (
        Arc::clone(&agent.rig.terminal),
        Arc::clone(&agent.rig.machine),
    );
    // The first reading after the Escape is the one of the wait: the agent goes right after it.
    agent.rig.after_readings(&writer(&agent), move |_| {
        if !read(&machine).log().is_empty() {
            terminal.end();
        }
        None
    });

    assert_eq!(refused(by_app(&agent)), pressed("ended", 1));

    assert_eq!(log(&agent), ESC);
}
