//! A start and the closing of the door, in both orders. A hook holds one of the two inside the
//! table's lock while the other one is tried.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, PoisonError};
use std::thread;
use std::time::Duration;

use nika_kernel::ids::{AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};

use super::Step;
use crate::features::sessions::app::Sessions;
use crate::features::sessions::domain::agent::AgentRecord;
use crate::features::sessions::domain::refused::Refused;
use crate::features::sessions::domain::status::AgentState;
use crate::shared::caller::AgentRole;

/// The longest a test waits for something that must happen.
const WAIT: Duration = Duration::from_secs(5);

/// How long a call is watched that must not return.
const NOT_YET: Duration = Duration::from_millis(100);

fn record(n: u8) -> AgentRecord {
    AgentRecord {
        id: AgentId::from_bytes([n; 8]),
        project: ProjectKey::parse("2222222222222222").unwrap(),
        name: AgentName::parse(&format!("demo-{n}")).unwrap(),
        model: ModelId::parse("claude-haiku-5-5").unwrap(),
        role: AgentRole::Agent,
        session: SessionId::from_random([n; 16]),
        process: None,
        agent_token: AgentToken::from_bytes([n; 32]),
        hook_token: HookToken::from_bytes([n; 32]),
        state: AgentState::started(1_000),
    }
}

/// Holds the call that reaches `at` until [`Sender::send`]; the receiver hears that it is there.
fn pause_at(sessions: &Sessions, at: Step) -> (Receiver<()>, Sender<()>) {
    let (there, reached) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let hook = move |step| {
        if step == at {
            let _ = there.send(());
            let _ = released.recv_timeout(WAIT);
        }
    };
    *sessions.hook.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(hook));
    (reached, release)
}

/// `call` on a thread of its own.
fn later<T: Send + 'static>(
    sessions: &Arc<Sessions>,
    call: impl FnOnce(&Sessions) -> T + Send + 'static,
) -> Receiver<T> {
    let (done, answer) = mpsc::channel();
    let sessions = Arc::clone(sessions);
    thread::spawn(move || done.send(call(&sessions)));
    answer
}

#[test]
fn pos_a_start_that_passed_the_door_is_counted() {
    let sessions = Arc::new(Sessions::new());
    let (reached, release) = pause_at(&sessions, Step::Start);
    let started = later(&sessions, |sessions| sessions.insert(record(1)));
    reached.recv_timeout(WAIT).expect("the start at the door");

    let closed = later(&sessions, |sessions| sessions.close_door(false));

    assert!(closed.recv_timeout(NOT_YET).is_err(), "it did not wait");
    release.send(()).unwrap();
    assert_eq!(started.recv_timeout(WAIT), Ok(Ok(())));
    assert_eq!(closed.recv_timeout(WAIT), Ok(1));
}

#[test]
fn neg_a_start_that_comes_while_the_door_closes_is_refused() {
    let sessions = Arc::new(Sessions::new());
    let (reached, release) = pause_at(&sessions, Step::Close);
    let closed = later(&sessions, |sessions| sessions.close_door(false));
    reached.recv_timeout(WAIT).expect("the door closing");

    let started = later(&sessions, |sessions| sessions.insert(record(1)));

    assert!(started.recv_timeout(NOT_YET).is_err(), "it did not wait");
    release.send(()).unwrap();
    assert_eq!(closed.recv_timeout(WAIT), Ok(0));
    assert_eq!(started.recv_timeout(WAIT), Ok(Err(Refused::Unavailable)));
}

#[test]
fn neg_a_door_stays_open_while_agents_live_and_may_not_be_ended() {
    let sessions = Sessions::new();
    sessions.insert(record(1)).unwrap();

    assert_eq!(sessions.close_door(false), 1);

    assert_eq!(sessions.insert(record(2)), Ok(()));
}

#[test]
fn neg_a_door_closed_to_end_the_agents_takes_no_other() {
    let sessions = Sessions::new();
    sessions.insert(record(1)).unwrap();

    assert_eq!(sessions.close_door(true), 1);

    assert_eq!(sessions.insert(record(2)), Err(Refused::Unavailable));
    assert_eq!(sessions.agent_count(), 1);
}
