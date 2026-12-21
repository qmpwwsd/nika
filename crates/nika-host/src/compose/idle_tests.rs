//! Tests of what keeps the host up: an agent that runs counts like a client that is connected, and
//! the time the host waits to leave starts again when the last of them is gone.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::ids::{AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};
use nika_kernel::proto::PROTO;
use nika_platform::user::Owner;

use super::{Event, assemble, os_identity, wait};
use crate::RunOutcome;
use crate::features::sessions::{AgentEvent, AgentRecord, AgentRole, AgentState, Sessions};
use crate::shared::clock::SystemClock;

/// How long the host waits with nothing to keep it.
const LIMIT: Duration = Duration::from_millis(150);

/// How long a test waits for the wait to end before it fails instead of hanging.
const GIVE_UP: Duration = Duration::from_secs(10);

fn agent() -> AgentId {
    AgentId::from_bytes([1; 8])
}

/// A running agent as the table keeps it.
fn running() -> AgentRecord {
    AgentRecord {
        id: agent(),
        project: ProjectKey::parse("2222222222222222").unwrap(),
        name: AgentName::parse("worker").unwrap(),
        model: ModelId::parse("claude-haiku-5-5").unwrap(),
        role: AgentRole::Agent,
        session: SessionId::from_random([1; 16]),
        process: None,
        agent_token: AgentToken::from_bytes([1; 32]),
        hook_token: HookToken::from_bytes([1; 32]),
        state: AgentState::started(0),
    }
}

/// A `wait` on a thread of its own over `sessions`, and the sender of its events.
fn waiting(
    sessions: &Arc<Sessions>,
) -> (
    mpsc::Sender<Event>,
    thread::JoinHandle<Result<RunOutcome, crate::HostError>>,
) {
    let (events, inbox) = mpsc::channel();
    let server = Arc::new(assemble(
        Owner::Uid(1000),
        PROTO,
        os_identity(None),
        Arc::new(SystemClock),
    ));
    let sessions = Arc::clone(sessions);
    let handle = thread::spawn(move || wait(&inbox, &server, &sessions, LIMIT));
    (events, handle)
}

/// Waits until the thread is over, or fails the test.
fn finished(handle: &thread::JoinHandle<Result<RunOutcome, crate::HostError>>) {
    let deadline = Instant::now() + GIVE_UP;
    while !handle.is_finished() {
        assert!(Instant::now() < deadline, "the wait never ended");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn pos_a_live_agent_keeps_the_host_up_and_its_end_lets_the_host_idle_out() {
    let sessions = Arc::new(Sessions::new());
    sessions.insert(running()).unwrap();
    let (events, handle) = waiting(&sessions);
    events.send(Event::Agents).unwrap();

    // Several times the limit with no client: only the agent keeps the host here.
    thread::sleep(LIMIT * 4);
    assert!(!handle.is_finished(), "the host left while an agent ran");

    let ended = AgentEvent::Exited { code: Some(0) };
    sessions.apply(&agent(), ended, None, 1).unwrap();
    events.send(Event::Agents).unwrap();

    finished(&handle);
    let outcome = handle.join().unwrap();
    assert!(matches!(outcome, Ok(RunOutcome::Exited)), "{outcome:?}");
}

#[test]
fn neg_a_host_with_no_agent_and_no_client_idles_out_after_its_limit() {
    let sessions = Arc::new(Sessions::new());
    let (events, handle) = waiting(&sessions);
    // An agent event that finds the table empty changes nothing.
    events.send(Event::Agents).unwrap();

    finished(&handle);
    let outcome = handle.join().unwrap();
    assert!(matches!(outcome, Ok(RunOutcome::Exited)), "{outcome:?}");
}
