//! What `session.stop` sends and when it sends nothing. The agent is the one of the
//! `session.keys` tests; time is the test clock, which goes on while a Stop runs.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use fake_claude::machine::{Act, Quirk, Scene, Setup, Vim};
use nika_kernel::error::ErrorBody;
use serde_json::{Value, json};

use crate::features::control::app::keys::tests::{Agent, refusal};
use crate::features::sessions::{GuardedWriter, Rig, TerminalSink, Wait, Waits, read};

mod moves;
mod screens;
mod typing;

const WAIT: Duration = Duration::from_secs(5);
const ESC: &[u8] = b"\x1b";

fn busy() -> Setup {
    Setup {
        busy: true,
        ..Setup::default()
    }
}

/// A busy Claude in vim insert mode.
fn insert() -> Setup {
    Setup {
        vim: Vim::Insert,
        ..busy()
    }
}

fn quirky(setup: Setup, quirks: Vec<Quirk>) -> Agent {
    Agent::over(Rig::build(setup, quirks, Waits::default(), None))
}

/// Stops the agent on a thread of its own, while the test clock goes on in small steps.
fn stop(agent: &Agent) -> Result<Value, ErrorBody> {
    let (done, answer) = mpsc::channel();
    let (service, id) = (agent.service.clone(), agent.id.clone());
    thread::spawn(move || done.send(service.stop(&id)));
    let since = Instant::now();
    loop {
        if let Ok(answer) = answer.recv_timeout(Duration::from_millis(5)) {
            return answer;
        }
        assert!(since.elapsed() < WAIT, "no answer");
        agent.rig.advance(5);
    }
}

#[expect(clippy::unnecessary_wraps, reason = "compared with the op's answer")]
fn stopped(presses: u8) -> Result<Value, ErrorBody> {
    Ok(json!({"stopped": true, "presses": presses}))
}

/// The reason of a refusal that says of no Escape.
fn reason(answer: Result<Value, ErrorBody>) -> String {
    let error = answer.as_ref().expect_err("a refusal");
    assert_eq!(error.detail, None, "{error:?}");
    refusal(answer).0
}

/// The reason of a refusal that says that one Escape went out.
fn reason_after_one(answer: Result<Value, ErrorBody>) -> String {
    let error = answer.as_ref().expect_err("a refusal");
    assert_eq!(error.detail, Some(json!({"presses": 1})), "{error:?}");
    refusal(answer).0
}

/// Every byte the program got.
fn log(agent: &Agent) -> Vec<u8> {
    agent.rig.log().concat()
}

/// The writer that the service uses for the agent.
fn writer(agent: &Agent) -> std::sync::Arc<GuardedWriter> {
    agent.service.sessions.writer(&agent.id).unwrap()
}

fn typed(text: &str) -> Act {
    Act::Type(text.to_owned())
}

fn prompt() -> Act {
    Act::Scene(Scene::Prompt {
        question: "Do you want to proceed?".to_owned(),
        options: vec!["Yes".to_owned(), "No".to_owned()],
    })
}

#[test]
fn pos_a_busy_agent_gets_one_escape() {
    let agent = Agent::with(busy());

    assert_eq!(stop(&agent), stopped(1));

    assert_eq!(agent.rig.log(), [ESC.to_vec()]);
    agent.rig.shows("the turn has ended", |r| !r.busy);
}

#[test]
fn pos_vim_insert_gets_a_second_escape_after_the_marker_went() {
    let agent = Agent::with(insert());

    assert_eq!(stop(&agent), stopped(2));

    assert_eq!(agent.rig.log(), [ESC.to_vec(), ESC.to_vec()]);
    agent.rig.shows("the turn has ended", |r| !r.busy);
}

#[test]
fn pos_a_marker_that_goes_late_still_gets_the_second_escape() {
    let agent = quirky(insert(), vec![Quirk::Late { nth: 1 }]);
    let (terminal, machine) = (agent.rig.terminal.clone(), agent.rig.machine.clone());
    let late = thread::spawn(move || {
        let since = Instant::now();
        while since.elapsed() < WAIT {
            let drawn = read(&machine).late();
            if !drawn.is_empty() {
                // The first look still finds the marker.
                thread::sleep(Duration::from_millis(100));
                terminal.feed(&drawn);
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
    });

    assert_eq!(stop(&agent), stopped(2));

    late.join().unwrap();
    assert_eq!(agent.rig.log(), [ESC.to_vec(), ESC.to_vec()]);
}

#[test]
fn neg_an_idle_agent_gets_nothing() {
    for vim in [Vim::Off, Vim::Insert, Vim::Normal] {
        let agent = Agent::with(Setup {
            vim,
            ..Setup::default()
        });
        assert_eq!(reason(stop(&agent)), "not-busy", "{vim:?}");
        assert_eq!(log(&agent), b"", "{vim:?}");
    }
}

#[test]
fn neg_the_marker_stays_so_no_second_escape_goes() {
    let agent = quirky(insert(), vec![Quirk::Swallow { nth: 1 }]);

    assert_eq!(reason_after_one(stop(&agent)), "mode-unknown");
    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_prompt_that_opens_after_the_first_escape_gets_no_second() {
    let act = prompt();
    let agent = quirky(insert(), vec![Quirk::Then { nth: 1, act }]);

    assert_eq!(stop(&agent), stopped(1));

    assert_eq!(log(&agent), ESC);
}

#[test]
fn pos_a_turn_that_ends_with_the_first_escape_gets_no_second() {
    let act = Act::Busy(false);
    let agent = quirky(insert(), vec![Quirk::Then { nth: 1, act }]);

    assert_eq!(stop(&agent), stopped(1));

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_stop_beside_a_stop_is_stopping() {
    let agent = Agent::with(busy());
    let writer = writer(&agent);
    let other = writer.interrupt().unwrap();

    assert_eq!(reason(stop(&agent)), "stopping");
    assert_eq!(log(&agent), b"");

    // Another agent has a slot of its own.
    assert_eq!(stop(&Agent::with(busy())), stopped(1));
    drop(other);
    assert_eq!(stop(&agent), stopped(1));
}

#[test]
fn pos_the_slot_is_free_after_a_stop_and_after_a_refusal() {
    let agent = Agent::with(busy());

    assert_eq!(stop(&agent), stopped(1));
    for _ in 0..2 {
        assert_eq!(reason(stop(&agent)), "not-busy");
    }

    assert!(writer(&agent).interrupt().is_ok());
    assert_eq!(log(&agent), ESC);
}

#[test]
fn pos_stop_works_while_another_op_holds_the_lock() {
    let agent = Agent::with(busy());
    let writer = writer(&agent);
    let _held = writer.hold(Wait::No).unwrap();

    assert_eq!(stop(&agent), stopped(1));

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_stop_in_the_undo_hold_sends_nothing() {
    let agent = Agent::with(busy());
    writer(&agent).hold_undo();

    assert_eq!(reason(stop(&agent)), "survey-undo");
    assert_eq!(log(&agent), b"");

    agent.rig.advance(4000);
    assert_eq!(stop(&agent), stopped(1));
}

#[test]
fn neg_the_21st_request_in_a_second_is_refused_also_while_an_interrupt_runs() {
    let agent = Agent::with(busy());
    let writer = writer(&agent);
    let _other = writer.interrupt().unwrap();
    for _ in 0..20 {
        let answer = agent.service.stop(&agent.id);
        assert_eq!(reason(answer), "stopping");
    }

    assert_eq!(reason(agent.service.stop(&agent.id)), "rate_limited");
    assert_eq!(log(&agent), b"");
}

// The screen moves between the reading and the gate.

#[test]
fn neg_a_prompt_that_arrives_after_the_reading_gets_no_escape() {
    let agent = Agent::with(busy());
    agent
        .rig
        .after_readings(&writer(&agent), |n| (n == 1).then(prompt));

    assert_eq!(reason(stop(&agent)), "prompt-open");

    assert_eq!(log(&agent), b"");
}

#[test]
fn pos_a_screen_that_changes_once_after_the_reading_still_gets_its_escape() {
    let agent = Agent::with(busy());
    agent
        .rig
        .after_readings(&writer(&agent), |n| (n == 1).then(|| typed("x")));

    assert_eq!(stop(&agent), stopped(1));

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_screen_that_changes_after_every_reading_ends_after_5_rounds() {
    let agent = Agent::with(busy());
    agent
        .rig
        .after_readings(&writer(&agent), |_| Some(typed("x")));

    assert_eq!(reason(stop(&agent)), "screen-changed");

    assert_eq!(log(&agent), b"");
    agent.rig.shows(
        "one change for each of 5 readings",
        |r| matches!(&r.input, Some(input) if format!("{input:?}").contains("Text(5 chars)")),
    );
}

#[test]
fn pos_a_screen_that_changes_once_before_the_second_escape_still_gets_it() {
    let agent = Agent::with(insert());
    agent
        .rig
        .after_readings(&writer(&agent), |n| (n == 2).then(|| typed("x")));

    assert_eq!(stop(&agent), stopped(2));

    assert_eq!(log(&agent), b"\x1b\x1b");
}

#[test]
fn neg_a_screen_that_changes_before_the_second_escape_for_ever_gets_none() {
    let agent = Agent::with(insert());
    agent
        .rig
        .after_readings(&writer(&agent), |n| (n > 1).then(|| typed("x")));

    assert_eq!(reason_after_one(stop(&agent)), "screen-changed");

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_prompt_that_arrives_before_the_second_escape_gets_none() {
    let agent = Agent::with(insert());
    agent
        .rig
        .after_readings(&writer(&agent), |n| (n == 2).then(prompt));

    assert_eq!(stop(&agent), stopped(1));

    assert_eq!(log(&agent), ESC);
}

// No terminal, or no screen.

#[test]
fn neg_an_agent_that_is_unknown_or_has_ended_gets_nothing() {
    let agent = Agent::with(busy());
    let unknown = nika_kernel::ids::AgentId::from_bytes([0x44; 8]);
    assert_eq!(reason(agent.service.stop(&unknown)), "not_found");

    agent.rig.terminal.end();
    assert_eq!(reason(stop(&agent)), "ended");
    assert_eq!(log(&agent), b"");
}
