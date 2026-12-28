//! The ops a host serves, each with who may ask it and whether the client's process is read
//! again before it runs. A task that serves a new op writes its line in [`SERVED`] first.

use std::sync::{Arc, mpsc};

use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use nika_platform::testing::TempDir;

use super::tests::temp_config;
use super::*;
use crate::features::sessions::{AgentRole, Caller, allowed};

/// Op name; the callers that may ask it, as letters in the order `A` app, `U` user, `G` agent,
/// `O` outside agent, `H` hook; whether the client is looked at again. Sorted by name.
const SERVED: &[(&str, &str, bool)] = &[
    ("agent.spawn", "AU", false),
    ("commands.list", "A", false),
    ("group.remove", "A", false),
    ("group.unhide", "A", false),
    ("hello", "AUGOH", false),
    ("hidden.list", "A", false),
    ("history.page", "A", false),
    ("hook.deliver", "H", false),
    ("image.get", "A", false),
    ("item.set", "A", false),
    ("kinds.list", "A", false),
    ("kinds.save", "A", false),
    ("models.list", "A", false),
    ("modes.list", "A", false),
    ("notices.seen", "A", false),
    ("ping", "AU", false),
    ("plugins.info", "A", false),
    ("plugins.list", "A", false),
    ("projects.add", "AU", false),
    ("projects.list", "AU", false),
    ("projects.remove", "AU", false),
    ("projects.settings.get", "AU", false),
    ("projects.settings.set", "AU", false),
    ("report.get", "A", false),
    ("session.attach", "U", true),
    ("session.end", "AU", true),
    ("session.input", "A", false),
    ("session.keys", "A", false),
    ("session.remove", "A", false),
    ("session.resize", "A", false),
    ("session.stop", "AU", true),
    ("session.unhide", "A", false),
    ("session.view", "A", false),
    ("settings.get", "A", false),
    ("settings.set", "A", false),
    ("shutdown", "A", false),
    ("skills.apply", "A", false),
    ("skills.info", "A", false),
    ("skills.list", "A", false),
    ("skills.preview", "A", false),
    ("snapshot.get", "A", false),
    ("status", "AUGO", false),
    ("subagent.page", "A", false),
    ("subscribe", "A", false),
    ("templates.list", "A", false),
    ("unsubscribe", "A", false),
    ("usage.summary", "A", false),
];

/// The ops of [`OpName`] that reach an agent: its terminal, its questions and what goes into them.
const CONTROL: [&str; 5] = ["session.", "prompt.", "dialog.", "trust.", "attachment."];

/// The ops with which the command line types into a terminal.
const TYPED: [&str; 4] = [
    "session.attach",
    "session.send",
    "session.stop",
    "session.end",
];

/// The letters of the callers that may ask `op`. An agent stands when any of its roles may.
fn letters(op: OpName) -> String {
    let id = AgentId::from_bytes([0x11; 8]);
    let agents = [
        AgentRole::Orchestrator,
        AgentRole::SubOrchestrator,
        AgentRole::Agent,
    ]
    .map(|role| Caller::Agent {
        id: id.clone(),
        role,
    });
    let classes: [(char, &[Caller]); 5] = [
        ('A', &[Caller::VerifiedApp]),
        ('U', &[Caller::User]),
        ('G', &agents),
        ('O', &[Caller::OutsideAgent]),
        ('H', &[Caller::Hook { agent: id }]),
    ];
    classes
        .iter()
        .filter(|(_, callers)| callers.iter().any(|caller| allowed(caller, op)))
        .map(|(letter, _)| *letter)
        .collect()
}

/// The rows of the table of a host over temp folders that has all its features, sorted by name.
fn rows() -> Vec<(&'static str, String, bool)> {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    let (owner, log) = open_folders(&config.paths).unwrap();
    let sessions = Arc::new(Sessions::new());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let parts = features(&config, &sessions, &clock, &owner, &log).unwrap();
    let limiter = limiter_over(Arc::clone(&clock));
    let hooks = Hooks::start(
        Arc::clone(&sessions),
        Arc::clone(&clock),
        Arc::clone(&log),
        config.hold_timeout,
        H1Listener::bind(),
    )
    .unwrap_or_else(|error| panic!("the hooks did not start: {error}"));
    let (events, _inbox) = mpsc::channel();
    let spawner = Spawning {
        config: &config,
        sessions: &sessions,
        peers: &OsPeerIdentity::default(),
        hooks: &hooks,
        limiter: &limiter,
        log: &log,
        clock: &clock,
        events: &events,
        owner: &owner,
        projects: &parts.projects,
    }
    .spawner();
    let spawner = Arc::new(spawner);
    let control = terminal::control(&sessions, &parts.views.bus, &clock);
    let extras = Extras::of_the_host(
        &spawner,
        hooks.channel(),
        &parts.projects,
        &parts.settings,
        &parts.lists,
    )
    .showing(&parts.views.service)
    .controlling(&control)
    .with_reading(parts.reading.as_ref());
    let table = op_table(&sessions, PROTO, extras);
    let mut rows: Vec<_> = table
        .ops()
        .into_iter()
        .map(|op| {
            let again = table.get(op).unwrap().rule.recheck_peer;
            (op.as_str(), letters(op), again)
        })
        .collect();
    rows.sort_unstable();
    rows
}

#[test]
fn pos_every_served_op_stands_in_the_table_with_its_callers_and_second_look() {
    let expected: Vec<_> = SERVED
        .iter()
        .map(|&(name, callers, again)| (name, callers.to_owned(), again))
        .collect();

    assert_eq!(rows(), expected);
}

#[test]
fn neg_no_control_op_is_open_to_an_agent_a_hook_or_an_outside_agent() {
    let control: Vec<_> = rows()
        .into_iter()
        .filter(|(name, ..)| CONTROL.iter().any(|start| name.starts_with(start)))
        .collect();

    assert!(!control.is_empty(), "no control op is served");
    for (name, callers, _) in control {
        assert!(!callers.contains(['G', 'O', 'H']), "{name}: {callers}");
    }
}

#[test]
fn neg_an_op_for_the_command_line_that_types_is_looked_at_twice() {
    let typed: Vec<_> = rows()
        .into_iter()
        .filter(|(name, ..)| TYPED.contains(name))
        .collect();

    assert!(!typed.is_empty(), "no typing op is served");
    for (name, _, again) in typed {
        assert!(again, "{name}");
    }
}
