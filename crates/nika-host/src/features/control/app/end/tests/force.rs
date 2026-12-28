//! Force end: when it is refused, and that it ends the program without typing anything.

use std::sync::atomic::{AtomicUsize, Ordering};

use nika_kernel::error::ErrorCode;

use super::*;
use crate::features::sessions::{ProgramEnd, TermIoError, TerminalSink};

/// A program's end that counts the calls and then does what the test says.
struct FakeEnd {
    calls: AtomicUsize,
    then: Box<dyn Fn() -> Result<(), TermIoError> + Send + Sync>,
}

impl ProgramEnd for FakeEnd {
    fn end(&self) -> Result<(), TermIoError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        (self.then)()
    }
}

impl FakeEnd {
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

/// Gives the agent's terminal an end that does `then`.
fn end_that(
    agent: &Agent,
    then: impl Fn() -> Result<(), TermIoError> + Send + Sync + 'static,
) -> Arc<FakeEnd> {
    let end = Arc::new(FakeEnd {
        calls: AtomicUsize::new(0),
        then: Box::new(then),
    });
    agent.rig.terminal.program(end.clone());
    end
}

/// Gives the agent an end that ends its process.
fn killable(agent: &Agent) -> Arc<FakeEnd> {
    let (sessions, id) = (Arc::clone(&agent.service.sessions), agent.id.clone());
    end_that(agent, move || {
        sessions.apply(&id, AgentEvent::Exited { code: None }, None, 2_000);
        Ok(())
    })
}

/// An agent whose `/exit` went out ten seconds ago and that still lives.
fn due() -> Agent {
    let agent = idle();
    writer(&agent).exit_typed();
    agent.rig.advance(10_000);
    agent
}

fn force(agent: &Agent) -> Result<Value, ErrorBody> {
    drive(agent, |service, id| service.force_end(id, EndBy::App))
}

fn reason(answer: Result<Value, ErrorBody>) -> String {
    refused(answer).0
}

#[test]
fn pos_force_ends_the_program_and_says_that_it_ended() {
    let agent = due();
    let end = killable(&agent);

    assert_eq!(force(&agent), ended(true));

    assert_eq!(end.calls(), 1);
    assert_eq!(log(&agent), "");
}

#[test]
fn neg_force_before_an_exit_was_typed_is_refused() {
    let agent = idle();
    let end = killable(&agent);
    agent.rig.advance(60_000);

    assert_eq!(reason(force(&agent)), "not-ended-yet");

    assert_eq!(end.calls(), 0);
}

#[test]
fn neg_force_before_10_seconds_is_refused_and_at_10_seconds_passes() {
    let agent = idle();
    let end = killable(&agent);
    writer(&agent).exit_typed();
    agent.rig.advance(9_999);

    // Asked at once: `drive` would move the clock.
    let early = agent.service.force_end(&agent.id, EndBy::App);
    assert_eq!(reason(early), "not-ended-yet");
    assert_eq!(end.calls(), 0);

    agent.rig.advance(1);
    assert_eq!(force(&agent), ended(true));
    assert_eq!(end.calls(), 1);
}

#[test]
fn neg_the_10_seconds_count_from_the_last_exit() {
    let agent = idle();
    let end = killable(&agent);
    writer(&agent).exit_typed();
    agent.rig.advance(8_000);
    writer(&agent).exit_typed();
    agent.rig.advance(9_999);

    let early = agent.service.force_end(&agent.id, EndBy::App);

    assert_eq!(reason(early), "not-ended-yet");
    assert_eq!(end.calls(), 0);
}

#[test]
fn neg_force_from_the_command_line_is_forbidden() {
    let agent = due();
    let end = killable(&agent);

    let answer = drive(&agent, |service, id| service.force_end(id, EndBy::Command));

    assert_eq!(answer.expect_err("refused").code, ErrorCode::Forbidden);
    assert_eq!(end.calls(), 0);
}

#[test]
fn neg_force_of_an_agent_that_has_ended_is_ended() {
    let agent = due();
    let end = killable(&agent);
    // The table knows of the exit while the terminal is still filed.
    let exit = AgentEvent::Exited { code: Some(0) };
    agent.service.sessions.apply(&agent.id, exit, None, 2_000);

    assert_eq!(reason(force(&agent)), "ended");

    assert_eq!(end.calls(), 0);
}

#[test]
fn neg_force_of_an_unknown_agent_is_not_found() {
    let agent = due();
    let unknown = AgentId::from_bytes([0x77; 8]);

    let answer = agent.service.force_end(&unknown, EndBy::App);

    assert_eq!(answer.expect_err("refused").code, ErrorCode::NotFound);
}

#[test]
fn neg_ended_is_false_while_the_process_lives() {
    let agent = due();
    let end = end_that(&agent, || Ok(()));

    assert_eq!(force(&agent), ended(false));

    assert_eq!(end.calls(), 1);
}

#[test]
fn neg_an_end_that_cannot_signal_is_an_error() {
    let agent = due();
    let end = end_that(&agent, || Err(TermIoError::Closed));

    let answer = force(&agent).expect_err("refused");

    assert_eq!(answer.code, ErrorCode::Unavailable);
    assert_eq!(end.calls(), 1);
}

#[test]
fn neg_force_of_a_program_with_nothing_to_end_it_is_an_error() {
    let agent = due();

    let answer = force(&agent).expect_err("refused");

    assert_eq!(answer.code, ErrorCode::Unavailable);
}

#[test]
fn pos_force_takes_neither_the_lock_nor_the_interrupt_slot() {
    let agent = due();
    let end = killable(&agent);
    let writer = writer(&agent);
    let _held = writer.hold(Wait::No).unwrap();
    let _interrupt = writer.interrupt().unwrap();

    assert_eq!(force(&agent), ended(true));

    assert_eq!(end.calls(), 1);
}

/// The whole road: End types `/exit`, the process stays, and ten seconds later Force ends it.
#[test]
fn pos_force_after_an_end_that_did_not_end_types_nothing() {
    let agent = idle();
    let end = killable(&agent);
    assert_eq!(end_that_stays(&agent), ended(false));
    let typed = log(&agent);
    assert!(typed.ends_with("/exit\r"), "{typed:?}");
    agent.rig.advance(7_000);

    let service = Arc::clone(&agent.service);
    assert_eq!(service.force_end(&agent.id, EndBy::App), ended(true));

    assert_eq!(end.calls(), 1);
    assert_eq!(log(&agent), typed);
}

/// [`by_app`] when the table never learns of an exit.
fn end_that_stays(agent: &Agent) -> Result<Value, ErrorBody> {
    let (done, answer) = mpsc::channel();
    let (service, id) = (Arc::clone(&agent.service), agent.id.clone());
    thread::spawn(move || done.send(service.end(&id, EndBy::App)));
    let since = Instant::now();
    loop {
        if let Ok(answer) = answer.recv_timeout(Duration::from_millis(5)) {
            return answer;
        }
        assert!(since.elapsed() < WAIT, "no answer");
        agent.rig.advance(10);
    }
}
