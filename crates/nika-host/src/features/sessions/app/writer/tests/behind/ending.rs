//! What a send answers when the agent ends, or the parser hangs, while it catches up.

use super::*;

/// A send that waits for a parser which stays in its call.
fn catching_up() -> (Stuck, Answer) {
    let stuck = Stuck::new();
    let (go, answer) = read_now_send_later(&stuck.rig, ENTER);
    stuck.stop();
    stuck.rig.show(NOTHING);
    stuck.wait_inside();
    go.send(()).unwrap();
    assert!(answer.recv_timeout(NOT_YET * 3).is_err(), "it waits");
    (stuck, answer)
}

/// The send's answer is `why`, and the program got no byte.
fn gave_up(stuck: &Stuck, answer: &Answer, why: Result<(), Refused>) {
    assert_eq!(answer.recv_timeout(WAIT).unwrap(), why);
    assert_eq!(stuck.rig.log(), Vec::<Vec<u8>>::new());
    stuck.parser.set(false);
}

#[test]
fn neg_an_agent_that_ends_while_a_send_catches_up_gets_nothing() {
    let (stuck, answer) = catching_up();

    stuck.rig.terminal.end();

    gave_up(&stuck, &answer, refused(ConflictReason::Ended));
}

#[test]
fn neg_a_parser_that_hangs_while_a_send_catches_up_is_unavailable() {
    let (stuck, answer) = catching_up();

    gave_up(&stuck, &answer, Err(Refused::Unavailable));
}
