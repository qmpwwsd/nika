//! `session.attach` on the wire: who may, what the user's terminal types and gets, and how the
//! attach ends.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nika_claude::testing::S1;
use nika_kernel::error::ErrorCode;
#[cfg(unix)]
use nika_kernel::frame::write_frame;
use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::ClientKind;
#[cfg(unix)]
use nika_kernel::stream::END_INPUT_BLOCKED;
use nika_kernel::stream::{Down, END_DETACHED, IN_MAX, Up};
use nika_platform::procinfo::start_time;
use nika_screen::Term;
use nika_screen::screen::Size;
use serde_json::json;
#[cfg(unix)]
use serde_json::to_vec;

use super::control_view::{Client, sized};
use super::{Agents, WAIT, shows, wait_for, watch_until};
use crate::compose::hooks::tests::{agent, record};
use crate::compose::index_tests::{Wire, agent_facts, app_facts, user_facts};
use crate::features::sessions::{
    AgentRecord, AgentRole, ChainResult, PeerFacts, TermSize, Terminal, View,
};

/// The user's command line as the host reads it: the test's own process, which the recheck of
/// `session.attach` finds running.
fn this_user() -> PeerFacts {
    let pid = std::process::id();
    PeerFacts {
        pid,
        start: start_time(pid).ok(),
        accepted_at: ProcStart(u64::MAX),
        ..user_facts()
    }
}

/// A host that reads its app's connection and then `attaches` of the user's.
fn host_for(attaches: usize) -> Agents {
    let mut clients = vec![app_facts()];
    clients.resize(1 + attaches, this_user());
    Agents::start_as(clients)
}

/// An attach of `id`, drawn until the agent's input box shows.
fn a_drawn_attach(agents: &Agents, id: &AgentId) -> (Client, Term) {
    let wire = Wire::open(&agents.host().endpoint, ClientKind::Cli, false);
    let mut client = Client::over(wire, OpName::SessionAttach, sized(id, 120, 40)).unwrap();
    let mut term = Term::new(Size::DEFAULT);
    let end = client.draw_until(&mut term, |term| shows(term, "accept edits on"));
    assert_eq!(end, None);
    (client, term)
}

fn type_in(client: &mut Client, bytes: &[u8]) {
    client.send(&Up::In {
        data: bytes.to_vec(),
    });
}

/// Whether the terminal has no attach left within `within`.
fn detached(terminal: &Arc<Terminal>, within: Duration) -> bool {
    wait_for(within, || terminal.attached() == 0)
}

#[cfg(unix)]
fn holds(bytes: &[u8], text: &str) -> bool {
    String::from_utf8_lossy(bytes).contains(text)
}

#[test]
fn pos_typed_input_reaches_the_agent_as_it_is() {
    let mut agents = host_for(1);
    let (id, _) = agents.spawn("fake tui now");
    let (mut client, mut term) = a_drawn_attach(&agents, &id);

    type_in(&mut client, b"hello\r");
    let end = client.draw_until(&mut term, |term| shows(term, "you typed: hello"));
    assert_eq!(end, None);

    type_in(&mut client, b"\x1b[200~pasted\x1b[201~\r");
    let end = client.draw_until(&mut term, |term| shows(term, "pasted"));
    assert_eq!(end, None);
    // A Unix terminal echoes each escape character it was given as two printed ones.
    #[cfg(unix)]
    assert!(
        holds(&client.bytes, "^[[200~pasted^[[201~"),
        "{:?}",
        String::from_utf8_lossy(&client.bytes)
    );
}

#[test]
fn pos_a_detach_ends_the_stream_and_not_the_agent() {
    let mut agents = host_for(2);
    let (id, terminal) = agents.spawn("fake tui now");
    let (mut client, mut term) = a_drawn_attach(&agents, &id);
    assert_eq!(terminal.attached(), 1);

    client.send(&Up::Detach);
    let end = client.draw_until(&mut term, |_| false);

    assert_eq!(end.as_deref(), Some(END_DETACHED));
    assert!(client.is_closed());
    assert!(detached(&terminal, WAIT));
    assert!(agents.host().sessions.is_live(&id));
    let (_again, term) = a_drawn_attach(&agents, &id);
    assert!(shows(&term, "accept edits on"));
}

#[test]
fn pos_a_detach_is_answered_before_the_close() {
    let mut agents = host_for(1);
    let (id, _) = agents.spawn("fake tui now");
    let (mut client, _) = a_drawn_attach(&agents, &id);
    let asked = Instant::now();

    client.send(&Up::Detach);
    let reason = loop {
        match client.read().expect("closed with no end frame") {
            Down::End { reason } => break reason,
            Down::Repaint { .. } | Down::Out { .. } => {}
        }
    };

    assert_eq!(reason, END_DETACHED);
    assert!(asked.elapsed() < Duration::from_secs(1));
}

#[test]
fn neg_a_client_that_reads_nothing_does_not_hold_the_end() {
    let mut agents = host_for(1);
    let (id, terminal) = agents.spawn("fake tui now");
    let (mut client, _) = a_drawn_attach(&agents, &id);
    // Each line is drawn with the 19 before it: far more than the channel holds.
    let watcher = terminal.watch(View::Attach, TermSize::new(400, 200).unwrap());
    let watcher = watcher.unwrap();
    let mut line = vec![b'x'; 500];
    for n in 0..100 {
        line.truncate(500);
        line.extend(format!("-{n}\r").bytes());
        terminal.type_raw(&line).unwrap();
    }
    let mut term = Term::new(Size::DEFAULT);
    // Only the setup, and slow on a loaded host in a debug build: several `WAIT`s.
    let drawn = wait_for(WAIT * 6, || {
        watch_until(&watcher, &mut term, |term| shows(term, "x-99")).0
    });
    assert!(drawn, "the last line never showed");
    drop(watcher);

    client.send(&Up::Detach);

    assert!(
        detached(&terminal, Duration::from_secs(3)),
        "the attach stayed"
    );
}

#[test]
fn pos_a_detach_does_not_wait_behind_sizes() {
    let mut agents = host_for(1);
    let (id, _) = agents.spawn("fake tui now");
    let (mut client, _) = a_drawn_attach(&agents, &id);
    let asked = Instant::now();

    for cols in 80..180 {
        client.send(&Up::Size { cols, rows: 24 });
    }
    client.send(&Up::Detach);
    let reason = loop {
        match client.read().expect("closed with no end frame") {
            Down::End { reason } => break reason,
            Down::Repaint { .. } | Down::Out { .. } => {}
        }
    };

    assert_eq!(reason, END_DETACHED);
    let took = asked.elapsed();
    assert!(took < Duration::from_secs(1), "{took:?}");
}

#[test]
fn neg_only_the_user_may_attach() {
    let outside = PeerFacts {
        outside_claude: true,
        ..this_user()
    };
    // A process that runs, so that the cap alone refuses it, not the recheck.
    let orchestrator_facts = PeerFacts {
        chain: ChainResult::Agent(agent(2)),
        ..this_user()
    };
    let callers = [
        ("app", ClientKind::App, app_facts()),
        ("agent", ClientKind::Cli, agent_facts()),
        ("orchestrator", ClientKind::Cli, orchestrator_facts),
        ("outside agent", ClientKind::Cli, outside),
        ("hook", ClientKind::Hook, agent_facts()),
    ];
    let mut facts = vec![app_facts()];
    facts.extend(callers.iter().map(|(_, _, facts)| facts.clone()));
    let mut agents = Agents::start_as(facts);
    agents.host().run_agent(1, S1);
    agents
        .host()
        .sessions
        .insert(AgentRecord {
            project: agents.host().project.clone(),
            role: AgentRole::Orchestrator,
            ..record(2, 0)
        })
        .unwrap();
    let (id, terminal) = agents.spawn("fake tui now");

    for (caller, client, _) in callers {
        let mut other = Wire::open(&agents.host().endpoint, client, false);
        let refused = other
            .answer(OpName::SessionAttach, sized(&id, 80, 24))
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Forbidden, "{caller}");
    }
    assert_eq!(terminal.size(), TermSize::DEFAULT);
    assert_eq!(terminal.attached(), 0);
}

#[test]
fn neg_an_attach_by_a_process_that_has_changed_is_refused() {
    let changed = PeerFacts {
        start: Some(ProcStart(1)),
        ..this_user()
    };
    let mut agents = Agents::start_as(vec![app_facts(), changed]);
    let (id, terminal) = agents.spawn("fake tui now");
    let mut user = Wire::open(&agents.host().endpoint, ClientKind::Cli, false);

    let refused = user
        .answer(OpName::SessionAttach, sized(&id, 80, 24))
        .unwrap_err();

    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert_eq!(terminal.size(), TermSize::DEFAULT);
    assert_eq!(terminal.attached(), 0);
    // The connection is not taken over, and an op without the rule is not asked.
    assert!(user.call(OpName::Status, json!({})).is_ok());
}

#[test]
fn neg_an_input_frame_over_the_limit_ends_the_attach_and_types_nothing() {
    let mut agents = host_for(1);
    let (id, terminal) = agents.spawn("fake tui now");
    let (mut client, _) = a_drawn_attach(&agents, &id);
    let mut data = vec![b'y'; IN_MAX];
    data.push(b'\r');

    client.send(&Up::In { data });

    assert!(client.is_closed(), "the attach stayed");
    // What the frame held would be on the screen before this marker.
    terminal.type_raw(b"marker\r").unwrap();
    let viewer = terminal.watch(View::Attach, TermSize::DEFAULT).unwrap();
    let mut term = Term::new(Size::DEFAULT);
    let (marked, _) = watch_until(&viewer, &mut term, |term| shows(term, "you typed: marker"));
    assert!(marked, "rows: {:?}", term.screen().texts());
    assert!(!shows(&term, "yyyy"));
}

/// Unix only: `ConPTY` may take all input, whether the program reads it or not.
#[cfg(unix)]
#[test]
fn neg_an_agent_that_reads_nothing_ends_the_attach_and_not_the_agent() {
    let mut agents = host_for(2);
    let (id, _) = agents.spawn("fake exit-after 60000 ms");
    let wire = Wire::open(&agents.host().endpoint, ClientKind::Cli, false);
    let mut client = Client::over(wire, OpName::SessionAttach, sized(&id, 120, 40)).unwrap();
    let mut line = vec![b'x'; 63];
    line.push(b'\r');
    let typed = line.repeat(1024);
    assert_eq!(typed.len(), IN_MAX);
    let started = Instant::now();

    let mut input = client.input();
    let sender = std::thread::spawn(move || {
        let frame = to_vec(&Up::In { data: typed }).unwrap();
        // Ends when the host has closed the connection.
        for _ in 0..16 {
            if write_frame(&mut input, &frame).is_err() {
                break;
            }
        }
    });
    let reason = loop {
        match client.read().expect("closed with no end frame") {
            Down::End { reason } => break reason,
            Down::Repaint { .. } | Down::Out { .. } => {}
        }
    };

    assert_eq!(reason, END_INPUT_BLOCKED);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(client.is_closed());
    sender.join().unwrap();
    assert!(agents.host().sessions.is_live(&id));
    let wire = Wire::open(&agents.host().endpoint, ClientKind::Cli, false);
    let mut again = Client::over(wire, OpName::SessionAttach, sized(&id, 120, 40)).unwrap();
    assert_eq!(again.repaint(), (120, 40));
}

#[test]
fn pos_attach_output_keeps_mouse_modes_and_drops_s9() {
    let mut agents = host_for(1);
    let (id, _) = agents.spawn("fake escapes now");
    let (mut client, mut term) = a_drawn_attach(&agents, &id);

    // The fake prints a typed line as it got it, so its output holds these.
    type_in(&mut client, b"\x1b[?1003h\x1b]52;c;aGk=\x07mouse-on\r");
    let end = client.draw_until(&mut term, |term| shows(term, "you typed: mouse-on"));
    assert_eq!(end, None);

    let text = String::from_utf8_lossy(&client.bytes);
    assert!(
        text.contains("before") && text.contains("after"),
        "{text:?}"
    );
    assert!(text.contains("\x1b[?1003h"), "{text:?}");
    for dropped in ["\x1b]52", "\x1b]1337", "\x1bP", "[21t"] {
        assert!(!text.contains(dropped), "{dropped:?} in {text:?}");
    }
}

/// Every file below `folder`.
fn files_below(folder: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_below(&path, found);
        } else {
            found.push(path);
        }
    }
}

#[test]
fn neg_typed_text_reaches_no_log() {
    let mut agents = host_for(1);
    let (id, _) = agents.spawn("fake tui now");
    let (mut client, mut term) = a_drawn_attach(&agents, &id);
    type_in(&mut client, b"canary-typed-5102\r");
    let end = client.draw_until(&mut term, |term| {
        shows(term, "you typed: canary-typed-5102")
    });
    assert_eq!(end, None);
    client.send(&Up::Detach);
    assert!(client.draw_until(&mut term, |_| false).is_some());

    let mut files = Vec::new();
    files_below(&agents.host().temp.path().join("s"), &mut files);

    assert!(files.iter().any(|path| path.ends_with("host.log")));
    // `run/bin` holds the program the host runs, here the test binary with the texts below in it.
    let own = agents.host().temp.path().join("s").join("run").join("bin");
    for path in files.iter().filter(|path| !path.starts_with(&own)) {
        // A file that cannot be read, as a held lock on Windows, holds no log line.
        let Ok(bytes) = fs::read(path) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        for hidden in ["canary-typed", "Y2FuYXJ5"] {
            assert!(!text.contains(hidden), "{} holds it", path.display());
        }
    }
}
