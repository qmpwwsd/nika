//! What the screen of an agent adds to its owned session.

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::ids::{AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};

use super::super::Sessions;
use super::super::terminal::{Terminal, Waits};
use crate::features::sessions::domain::agent::AgentRecord;
use crate::features::sessions::domain::status::{AgentEvent, AgentState};
use crate::features::sessions::domain::terminal::TerminalSink;
use crate::features::sessions::domain::terminal::fake::FakeScreen;
use crate::shared::caller::AgentRole;
use crate::shared::clock::SystemClock;

/// The longest a test waits for something that must happen.
const WAIT: Duration = Duration::from_secs(5);

fn id() -> AgentId {
    AgentId::from_bytes([0x11; 8])
}

/// A table with one started agent.
fn table() -> Arc<Sessions> {
    let sessions = Arc::new(Sessions::new());
    sessions
        .insert(AgentRecord {
            id: id(),
            project: ProjectKey::parse("2222222222222222").unwrap(),
            name: AgentName::parse("demo").unwrap(),
            model: ModelId::parse("claude-haiku-5-5").unwrap(),
            role: AgentRole::Agent,
            session: SessionId::from_random([0x33; 16]),
            process: None,
            agent_token: AgentToken::from_bytes([0x44; 32]),
            hook_token: HookToken::from_bytes([0x55; 32]),
            state: AgentState::started(1_000),
        })
        .unwrap();
    sessions
}

/// A terminal of the agent over `screen`, filed in `sessions`. The table's drop ends it.
fn terminal(sessions: &Sessions, screen: FakeScreen) -> Arc<Terminal> {
    let waits = Waits {
        // Longer than a test waits: no look ends the screen of a model that hangs.
        hang: Duration::from_secs(60),
        // Claims apply at once.
        size_every: Duration::ZERO,
        ..Waits::default()
    };
    let terminal = Terminal::start(&id(), Box::new(screen), waits).unwrap();
    sessions.add_terminal(id(), Arc::clone(&terminal), Arc::new(SystemClock));
    terminal
}

fn needs_you(sessions: &Sessions) -> bool {
    sessions.owned()[0].needs_you
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "never: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn neg_after_the_first_hook_the_screen_no_longer_decides() {
    let sessions = table();
    let terminal = terminal(&sessions, FakeScreen::default());
    assert!(!needs_you(&sessions), "a screen that asks nothing");
    terminal.feed(b"?");
    until("the dialog is seen", || needs_you(&sessions));

    let hook = Some("UserPromptSubmit");
    sessions
        .apply(&id(), AgentEvent::PromptSubmitted, hook, 2_000)
        .unwrap();

    assert!(!needs_you(&sessions));
    assert!(terminal.last().unwrap().asks(), "the screen still asks");
}

/// The list shows a resumed session from this answer and the registry: no dialog of the ended
/// process may stay in it.
#[test]
fn neg_an_ended_agent_whose_screen_still_asks_does_not_need_you() {
    let sessions = table();
    let terminal = terminal(&sessions, FakeScreen::default());
    terminal.feed(b"?");
    until("the dialog is seen", || needs_you(&sessions));

    let exit = AgentEvent::Exited { code: Some(0) };
    sessions.apply(&id(), exit, None, 2_000).unwrap();

    assert!(!needs_you(&sessions));
    assert!(terminal.last().unwrap().asks(), "the screen still asks");
}

#[test]
fn neg_an_unknown_or_unavailable_screen_does_not_need_you() {
    let sessions = table();
    assert!(!needs_you(&sessions), "no terminal");
    let terminal = terminal(&sessions, FakeScreen::default().panic_on(b"BREAK"));
    terminal.feed(b"?");
    until("the dialog is seen", || needs_you(&sessions));

    terminal.feed(b"BREAK");

    until("the screen is lost", || terminal.is_lost());
    assert!(!needs_you(&sessions));
}

#[test]
fn neg_owned_does_not_wait_for_a_hanging_model() {
    let sessions = table();
    let (entered, inside) = mpsc::channel();
    let (gate, held) = mpsc::channel();
    let screen = FakeScreen::default()
        .on_feed(move |bytes| {
            if bytes.ends_with(b"HANG") {
                let _ = entered.send(());
            }
        })
        .block_on(b"HANG", held);
    let terminal = terminal(&sessions, screen);
    terminal.feed(b"?");
    until("the dialog is seen", || needs_you(&sessions));
    terminal.feed(b"HANG");
    inside.recv_timeout(WAIT).unwrap();

    let (send, receive) = mpsc::channel();
    let table = Arc::clone(&sessions);
    thread::spawn(move || send.send(needs_you(&table)));

    // The model is still inside its call: the answer is what was read last.
    let answered = receive.recv_timeout(WAIT);
    drop(gate);
    assert_eq!(answered, Ok(true));
}
