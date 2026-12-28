//! What `session.end` types and when it types nothing. The agent is the one of the
//! `session.keys` tests with a record in the table; its process exits when the machine says so.

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use fake_claude::machine::{Quirk, Setup, Vim};
use nika_kernel::error::ErrorBody;
use nika_kernel::ids::{AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};
use serde_json::{Value, json};

use super::EndBy;
use crate::features::control::app::ControlService;
use crate::features::control::app::keys::tests::{Agent, refusal};
use crate::features::sessions::{
    AgentEvent, AgentRecord, AgentRole, AgentState, GuardedWriter, Rig, Wait, Waits, read,
};

mod force;
mod refused;
mod road;
mod turns;

const WAIT: Duration = Duration::from_secs(5);
const ESC: &str = "\x1b";

/// Puts the record of a running agent in the table, so that its exit can be seen.
fn recorded(agent: Agent) -> Agent {
    let record = AgentRecord {
        id: agent.id.clone(),
        project: ProjectKey::parse("2222222222222222").unwrap(),
        name: AgentName::parse("demo").unwrap(),
        model: ModelId::parse("claude-haiku-5-5").unwrap(),
        role: AgentRole::Agent,
        session: SessionId::from_random([7; 16]),
        process: None,
        agent_token: AgentToken::parse(&"44".repeat(32)).unwrap(),
        hook_token: HookToken::parse(&"55".repeat(32)).unwrap(),
        state: AgentState::started(1_000),
    };
    agent.service.sessions.insert(record).unwrap();
    agent
}

fn with(setup: Setup) -> Agent {
    recorded(Agent::with(setup))
}

fn quirky(setup: Setup, quirks: Vec<Quirk>) -> Agent {
    recorded(Agent::over(Rig::build(
        setup,
        quirks,
        Waits::default(),
        None,
    )))
}

fn idle() -> Agent {
    with(Setup::default())
}

fn busy() -> Setup {
    Setup {
        busy: true,
        ..Setup::default()
    }
}

fn busy_insert() -> Setup {
    Setup {
        vim: Vim::Insert,
        ..busy()
    }
}

/// Runs `call` on a thread of its own, while the test clock goes on in small steps and the table
/// learns of the exit of the machine.
fn drive<T: Send + 'static>(
    agent: &Agent,
    call: impl FnOnce(&ControlService, &AgentId) -> T + Send + 'static,
) -> T {
    drive_with(agent, || {}, call)
}

/// [`drive`] with `step`, which runs before each step of the clock.
fn drive_with<T: Send + 'static>(
    agent: &Agent,
    mut step: impl FnMut(),
    call: impl FnOnce(&ControlService, &AgentId) -> T + Send + 'static,
) -> T {
    let (done, answer) = mpsc::channel();
    let (service, id) = (Arc::clone(&agent.service), agent.id.clone());
    thread::spawn(move || done.send(call(&service, &id)));
    let since = Instant::now();
    loop {
        if let Ok(answer) = answer.recv_timeout(Duration::from_millis(5)) {
            return answer;
        }
        assert!(since.elapsed() < WAIT, "no answer");
        if read(&agent.rig.machine).exited() {
            let exit = AgentEvent::Exited { code: Some(0) };
            agent.service.sessions.apply(&agent.id, exit, None, 2_000);
        }
        step();
        // Twice real time: the longest End, with its 1 s and 3 s waits, stays within [`WAIT`].
        agent.rig.advance(10);
    }
}

fn end(agent: &Agent, by: EndBy) -> Result<Value, ErrorBody> {
    drive(agent, move |service, id| service.end(id, by))
}

fn by_app(agent: &Agent) -> Result<Value, ErrorBody> {
    end(agent, EndBy::App)
}

fn by_command(agent: &Agent) -> Result<Value, ErrorBody> {
    end(agent, EndBy::Command)
}

#[expect(clippy::unnecessary_wraps, reason = "compared with the op's answer")]
fn ended(ended: bool) -> Result<Value, ErrorBody> {
    Ok(json!({"ended": ended}))
}

/// Every byte the program got.
fn log(agent: &Agent) -> String {
    String::from_utf8(agent.rig.log().concat()).unwrap()
}

/// The reason of a refusal and its whole detail.
fn refused(answer: Result<Value, ErrorBody>) -> (String, Option<Value>) {
    let detail = answer.as_ref().expect_err("a refusal").detail.clone();
    (refusal(answer).0, detail)
}

/// A refusal before any Escape of End.
fn untouched(reason: &str) -> (String, Option<Value>) {
    (reason.to_owned(), None)
}

/// A refusal after `presses` Escapes of End.
fn pressed(reason: &str, presses: u8) -> (String, Option<Value>) {
    (reason.to_owned(), Some(json!({"presses": presses})))
}

/// The writer that the service uses for the agent.
fn writer(agent: &Agent) -> Arc<GuardedWriter> {
    agent.service.sessions.writer(&agent.id).unwrap()
}
