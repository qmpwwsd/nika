//! What `session.view` and `session.resize` refuse, and the places that views hold and give back.

use std::thread;
use std::time::{Duration, Instant};

use nika_claude::testing::S1;
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use nika_kernel::proto::ClientKind;
use nika_kernel::stream::Up;
use serde_json::{Value, json};

use super::control_view::{Client, a_drawn_view, sized};
use super::{Agents, WAIT, type_as_person, wait_for, watch_until};
use crate::compose::index_tests::{Wire, agent_facts, app_facts, user_facts};
use crate::features::sessions::{PeerFacts, TermSize, Terminal, View};

/// A second and a third agent of the demo project, beside `worker`.
fn spawn_as(agents: &mut Agents, name: &str) -> (AgentId, std::sync::Arc<Terminal>) {
    let data = agents.ask_spawn_as(name, "fake tui now").unwrap();
    let id = AgentId::parse(data["id"].as_str().unwrap()).unwrap();
    let terminal = agents.host().sessions.terminal(&id).expect("a terminal");
    (id, terminal)
}

/// `count` views of `id` at the default size.
fn open_views(agents: &Agents, id: &AgentId, count: usize) -> Vec<Client> {
    (0..count)
        .map(|_| Client::open(agents, id, 120, 40).unwrap())
        .collect()
}

fn limit(refused: &ErrorBody, scope: &str, max: u32) {
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert_eq!(refused.reason.as_deref(), Some("limit"));
    assert_eq!(refused.detail, Some(json!({"scope": scope, "max": max})));
}

#[test]
fn pos_a_resize_repaints_every_open_view() {
    let mut agents = Agents::start_for(3);
    let (id, terminal) = agents.spawn("fake tui now");
    let (mut first, _) = a_drawn_view(&agents, &id);
    let (mut second, _) = a_drawn_view(&agents, &id);

    let app = agents.app.as_mut().unwrap();
    let data = app.call(OpName::SessionResize, sized(&id, 80, 24));

    assert_eq!(data, Ok(json!({})));
    assert_eq!(first.repaint(), (80, 24));
    assert_eq!(second.repaint(), (80, 24));
    assert_eq!(terminal.size(), TermSize::new(80, 24).unwrap());
}

#[test]
fn pos_the_smallest_and_the_largest_size_are_taken() {
    let mut agents = Agents::start_for(2);
    let (id, terminal) = agents.spawn("fake tui now");
    let _open = a_drawn_view(&agents, &id);

    for (cols, rows) in [(40, 10), (400, 200)] {
        let app = agents.app.as_mut().unwrap();
        let data = app.call(OpName::SessionResize, sized(&id, cols, rows));

        assert_eq!(data, Ok(json!({})), "{cols}x{rows}");
        // The answer may come before the pace has let the size in.
        let asked = TermSize::new(cols, rows).unwrap();
        wait_for(WAIT, || terminal.size() == asked);
        assert_eq!(terminal.size(), asked);
    }
}

/// Arguments that are refused, with the field and the reason the answer names.
fn bad_arguments(id: &AgentId) -> Vec<(Value, &'static str, &'static str)> {
    const COLS: &str = "must be an integer from 40 to 400";
    const ROWS: &str = "must be an integer from 10 to 200";
    const AGENT: &str = "must be an agent id";
    const ARGS: &str = "must be an object of agent, cols and rows";
    let id = id.as_str();
    let with = |cols: Value, rows: Value| json!({"agent": id, "cols": cols, "rows": rows});
    vec![
        (with(json!(39), json!(40)), "cols", COLS),
        (with(json!(401), json!(40)), "cols", COLS),
        (with(json!(120), json!(9)), "rows", ROWS),
        (with(json!(120), json!(201)), "rows", ROWS),
        (with(json!(20), json!(5)), "cols", COLS),
        (with(json!(500), json!(300)), "cols", COLS),
        (with(json!("120"), json!(40)), "cols", COLS),
        (with(json!(70_000), json!(40)), "cols", COLS),
        (with(json!(80.5), json!(40)), "cols", COLS),
        (with(json!(120), json!(null)), "rows", ROWS),
        (json!({"agent": id, "rows": 40}), "cols", COLS),
        (json!({"agent": id, "cols": 120}), "rows", ROWS),
        (json!({"cols": 120, "rows": 40}), "agent", AGENT),
        (json!({"agent": 7, "cols": 120, "rows": 40}), "agent", AGENT),
        (
            json!({"agent": "../x", "cols": 120, "rows": 40}),
            "agent",
            AGENT,
        ),
        (
            json!({"agent": id, "cols": 120, "rows": 40, "open": true}),
            "args",
            ARGS,
        ),
        (json!([id, 120, 40]), "args", ARGS),
    ]
}

#[test]
fn neg_a_size_outside_the_bounds_is_invalid() {
    let mut agents = Agents::start_for(40);
    let (id, terminal) = agents.spawn("fake tui now");
    let _open = a_drawn_view(&agents, &id);
    for (args, field, why) in bad_arguments(&id) {
        for op in [OpName::SessionView, OpName::SessionResize] {
            // A refused `session.view` leaves its connection usable.
            let app = agents.app.as_mut().unwrap();
            let refused = app.answer(op, args.clone()).unwrap_err();

            assert_eq!(refused.code, ErrorCode::Invalid, "{args}");
            assert_eq!(
                refused.detail,
                Some(json!({"field": field, "why": why})),
                "{args}"
            );
        }
        assert_eq!(terminal.size(), TermSize::DEFAULT, "{args}");
    }
}

#[test]
fn neg_a_resize_without_a_view_is_refused() {
    let mut agents = Agents::start_for(2);
    let (id, terminal) = agents.spawn("fake tui now");
    let _attached = terminal.watch(View::Attach, TermSize::DEFAULT).unwrap();

    let app = agents.app.as_mut().unwrap();
    let refused = app
        .answer(OpName::SessionResize, sized(&id, 80, 24))
        .unwrap_err();

    assert_eq!(refused.code, ErrorCode::Conflict);
    assert_eq!(refused.reason.as_deref(), Some("no-view"));
    assert_eq!(terminal.size(), TermSize::DEFAULT);
}

/// Whether the app has no view of `id` any more within [`WAIT`]. It asks with the size the view
/// has: another one would repaint, and a send that fails ends a view by itself.
fn view_goes(agents: &mut Agents, id: &AgentId) -> bool {
    let app = agents.app.as_mut().unwrap();
    wait_for(WAIT, || {
        match app.answer(OpName::SessionResize, sized(id, 120, 40)) {
            Ok(_) => {
                // Paced, so that the app stays under its rate limit.
                thread::sleep(Duration::from_millis(100));
                false
            }
            Err(refused) => {
                assert_eq!(refused.reason.as_deref(), Some("no-view"));
                true
            }
        }
    })
}

/// A view of a quiet agent whose client sends 200 frames of `sizes` in turn and leaves.
fn leaves_with_queued_sizes(sizes: [(u16, u16); 2]) {
    let mut agents = Agents::start_for(2);
    let (id, _) = agents.spawn("fake tui now");
    let (mut client, _) = a_drawn_view(&agents, &id);
    for (cols, rows) in sizes.into_iter().cycle().take(200) {
        client.send(&Up::Size { cols, rows });
    }

    drop(client);

    assert!(view_goes(&mut agents, &id), "the view stayed");
}

#[test]
fn neg_a_client_that_leaves_behind_equal_sizes_loses_its_view() {
    leaves_with_queued_sizes([(120, 40), (120, 40)]);
}

#[test]
fn neg_a_client_that_leaves_behind_sizes_in_turn_loses_its_view() {
    leaves_with_queued_sizes([(90, 30), (120, 40)]);
}

/// Nothing is sent to the client of a quiet agent, so only the pump's look at the reading side
/// ends its view.
#[test]
fn neg_a_detached_view_of_a_quiet_agent_is_gone() {
    let mut agents = Agents::start_for(2);
    let (id, _) = agents.spawn("fake tui now");
    let (mut client, _) = a_drawn_view(&agents, &id);

    client.send(&Up::Detach);

    assert!(view_goes(&mut agents, &id), "the view stayed");
}

#[test]
fn neg_a_ninth_view_of_one_agent_is_refused() {
    let mut agents = Agents::start_for(24);
    let (id, terminal) = agents.spawn("fake tui now");
    let (other, _) = spawn_as(&mut agents, "second");
    let _views = open_views(&agents, &id, 8);

    let refused = Client::open(&agents, &id, 80, 24).err().unwrap();

    limit(&refused, "viewers", 8);
    assert_eq!(terminal.size(), TermSize::DEFAULT);
    // The refused view gave its stream place back: 8 more make 16.
    let _others = open_views(&agents, &other, 8);
}

#[test]
fn neg_a_view_over_the_hosts_limit_changes_no_size() {
    let mut agents = Agents::start_for(24);
    let (first, _) = agents.spawn("fake tui now");
    let (second, _) = spawn_as(&mut agents, "second");
    let (third, terminal) = spawn_as(&mut agents, "third");
    let _views = open_views(&agents, &first, 8);
    let _more = open_views(&agents, &second, 8);

    let refused = Client::open(&agents, &third, 80, 24).err().unwrap();

    limit(&refused, "streams", 16);
    assert_eq!(terminal.size(), TermSize::DEFAULT);
}

#[test]
fn neg_a_client_that_stays_loses_its_place_after_the_end() {
    // Every try for a place is one connection, and the tries last as long as the wait does.
    let mut agents = Agents::start_for(200);
    let (first, terminal) = agents.spawn("fake tui now");
    let (second, _) = spawn_as(&mut agents, "second");
    let (third, _) = spawn_as(&mut agents, "third");
    let stay = open_views(&agents, &first, 8);
    let _more = open_views(&agents, &second, 8);
    let refused = Client::open(&agents, &third, 120, 40).err().unwrap();
    limit(&refused, "streams", 16);

    type_as_person(&terminal, b"/exit\r").unwrap();

    // These clients neither read nor close; the host takes their places back all the same.
    let mut taken = Vec::new();
    assert!(
        wait_for(WAIT * 2, || {
            match Client::open(&agents, &third, 120, 40) {
                Ok(client) => taken.push(client),
                Err(refused) => {
                    limit(&refused, "streams", 16);
                    // Two requests a try: paced, so that the app stays under its rate limit.
                    thread::sleep(Duration::from_millis(100));
                }
            }
            taken.len() == 8
        }),
        "{} places came back",
        taken.len()
    );
    // On Unix what a client had not read is still there for it after the host's close: the `end`
    // frame last. A Windows pipe drops it (`nika_platform::channel`), so there is nothing to read.
    #[cfg(unix)]
    for mut client in stay {
        let mut last = None;
        while let Ok(frame) = client.read() {
            last = Some(frame);
        }
        assert!(
            matches!(last, Some(nika_kernel::stream::Down::End { .. })),
            "{last:?}"
        );
    }
    // Held until here, so that the host took their places while they stayed.
    #[cfg(not(unix))]
    drop(stay);
}

#[test]
fn neg_a_client_that_does_not_read_leaves_at_once() {
    let mut agents = Agents::start_for(64);
    let (id, terminal) = agents.spawn("fake tui now");
    let mut stuck: Vec<Client> = (0..7)
        .map(|_| Client::open(&agents, &id, 400, 200).unwrap())
        .collect();
    // Each line is drawn with the 19 before it: far more than the channel holds.
    let watcher = terminal.watch(View::Attach, TermSize::new(400, 200).unwrap());
    let watcher = watcher.unwrap();
    let mut line = vec![b'x'; 500];
    for n in 0..100 {
        line.truncate(500);
        line.extend(format!("-{n}\r").bytes());
        type_as_person(&terminal, &line).unwrap();
    }
    let mut term = nika_screen::Term::new(nika_screen::screen::Size::DEFAULT);
    // Only the setup, and slow on a loaded host in a debug build: several `WAIT`s.
    let drawn = wait_for(WAIT * 6, || {
        watch_until(&watcher, &mut term, |term| {
            term.screen().texts().iter().any(|row| row.contains("x-99"))
        })
        .0
    });
    assert!(drawn, "the last line never showed");
    drop(watcher);
    let started = Instant::now();

    for client in &mut stuck {
        client.send(&Up::Detach);
    }

    // The 8 places of the agent are free again.
    let mut taken = Vec::new();
    assert!(
        wait_for(WAIT, || {
            if let Ok(client) = Client::open(&agents, &id, 120, 40) {
                taken.push(client);
            }
            taken.len() == 8
        }),
        "{} places came back after {:?}",
        taken.len(),
        started.elapsed()
    );
    assert!(started.elapsed() < WAIT + Duration::from_secs(1));
}

/// Every caller but the app: the user's command line, an agent's, a claude nika does not own and
/// an agent's hook.
#[test]
fn neg_only_the_app_may_view_or_resize() {
    let outside = PeerFacts {
        outside_claude: true,
        ..user_facts()
    };
    let callers = [
        ("user", ClientKind::Cli, user_facts()),
        ("agent", ClientKind::Cli, agent_facts()),
        ("outside agent", ClientKind::Cli, outside),
        ("hook", ClientKind::Hook, agent_facts()),
    ];
    let mut facts = vec![app_facts()];
    facts.extend(callers.iter().map(|(_, _, facts)| facts.clone()));
    let mut agents = Agents::start_as(facts);
    agents.host().run_agent(1, S1);
    let (id, terminal) = agents.spawn("fake tui now");

    for (caller, client, _) in callers {
        let mut other = Wire::open(&agents.host().endpoint, client, false);
        for op in [OpName::SessionView, OpName::SessionResize] {
            let refused = other.answer(op, sized(&id, 80, 24)).unwrap_err();
            assert_eq!(refused.code, ErrorCode::Forbidden, "{caller} {op:?}");
        }
    }
    assert_eq!(terminal.size(), TermSize::DEFAULT);
}
