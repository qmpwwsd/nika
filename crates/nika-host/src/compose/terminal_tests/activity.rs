//! The badge and the activity items on the wire: the terminals on an agent's row, and what the
//! app is told when one comes or goes.

use std::time::Instant;

use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{ActivityItem, ActivityKind, ActivityWindow, ClientKind};
use nika_kernel::stream::{END_DETACHED, Up};
use nika_kernel::view::{SessionRow, Snapshot};
use serde_json::{Value, from_value, json};

use super::control_attach::{a_drawn_attach, this_user};
use super::control_view::{a_drawn_view, sized};
use super::needs_you::pushed;
use super::{Agents, WAIT};
use crate::compose::index_tests::{Wire, agent_facts, app_facts};
use crate::features::sessions::{TermSize, View};

/// A host that reads `apps` connections of the app's and then `attaches` of the user's.
fn host(apps: usize, attaches: usize) -> Agents {
    let mut clients = vec![app_facts(); apps];
    clients.resize(apps + attaches, this_user());
    Agents::start_as(clients)
}

fn subscribed_to_activity(app: &mut Wire) {
    let answer = app.call(OpName::Subscribe, json!({"topics": ["activity"]}));
    assert_eq!(answer, Ok(json!({"topics": ["activity"]})));
}

/// The first window that holds `len` items or more, and the event data it came in.
fn window(app: &mut Wire, len: usize) -> (Vec<ActivityItem>, Value) {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "no window of {len}");
        let event = app.event(left).expect("no activity event");
        assert_eq!(event.ev, "activity");
        let window: ActivityWindow = from_value(event.data.clone()).unwrap();
        if window.items.len() >= len {
            return (window.items, event.data);
        }
    }
}

fn told(items: &[ActivityItem]) -> Vec<(u64, ActivityKind, &AgentId)> {
    items
        .iter()
        .map(|item| (item.seq, item.kind, &item.agent))
        .collect()
}

#[test]
fn pos_attach_and_detach_are_two_items_in_order() {
    let mut agents = host(1, 1);
    subscribed_to_activity(agents.app.as_mut().unwrap());
    let (id, _) = agents.spawn("fake tui now");
    let (mut client, mut term) = a_drawn_attach(&agents, &id);

    client.send(&Up::Detach);
    let end = client.draw_until(&mut term, |_| false);
    assert_eq!(end.as_deref(), Some(END_DETACHED));

    let (items, data) = window(agents.app.as_mut().unwrap(), 2);
    assert_eq!(
        told(&items),
        [
            (1, ActivityKind::Attached, &id),
            (2, ActivityKind::Detached, &id)
        ]
    );
    assert_eq!(items[0].name.as_str(), "worker");
    assert_eq!(items[0].project, agents.host().project);
    assert!(items[0].at > 0);
    assert_eq!(data["items"][0]["kind"], "attached");
    let mut fields: Vec<&String> = data["items"][0].as_object().unwrap().keys().collect();
    fields.sort();
    assert_eq!(fields, ["agent", "at", "kind", "name", "project", "seq"]);
}

#[test]
fn pos_a_lost_connection_is_a_detach() {
    let mut agents = host(1, 1);
    subscribed_to_activity(agents.app.as_mut().unwrap());
    let (id, _) = agents.spawn("fake tui now");
    let (client, _) = a_drawn_attach(&agents, &id);

    drop(client);

    let (items, _) = window(agents.app.as_mut().unwrap(), 2);
    assert_eq!(
        told(&items)[1],
        (2, ActivityKind::Detached, &id),
        "{items:?}"
    );
}

#[test]
fn neg_a_refused_attach_leaves_no_item() {
    let mut agents = Agents::start_as(vec![app_facts(), this_user(), agent_facts(), this_user()]);
    subscribed_to_activity(agents.app.as_mut().unwrap());
    agents.host().run_agent(1, nika_claude::testing::S1);
    let (id, _) = agents.spawn("fake tui now");
    let unknown = AgentId::from_bytes([0x77; 8]);
    for (asked, client) in [(&unknown, "user"), (&id, "agent")] {
        let mut wire = Wire::open(&agents.host().endpoint, ClientKind::Cli, false);
        let refused = wire.call(OpName::SessionAttach, sized(asked, 80, 24));
        assert!(refused.is_err(), "{client}");
    }

    let (_attached, _) = a_drawn_attach(&agents, &id);

    // The first item there is at all is that of the attach that was let in.
    let (items, _) = window(agents.app.as_mut().unwrap(), 1);
    assert_eq!(told(&items), [(1, ActivityKind::Attached, &id)]);
}

#[test]
fn neg_an_app_view_is_never_told() {
    let mut agents = host(2, 1);
    subscribed_to_activity(agents.app.as_mut().unwrap());
    let (id, _) = agents.spawn("fake tui now");
    // Drawn, and open until the end: whatever it would tell is told before the attach.
    let (_view, _) = a_drawn_view(&agents, &id);

    let (mut client, mut term) = a_drawn_attach(&agents, &id);
    client.send(&Up::Detach);
    let end = client.draw_until(&mut term, |_| false);
    assert_eq!(end.as_deref(), Some(END_DETACHED));

    // Two items, so that a window of the view's own item alone does not pass.
    let (items, _) = window(agents.app.as_mut().unwrap(), 2);
    assert_eq!(
        told(&items),
        [
            (1, ActivityKind::Attached, &id),
            (2, ActivityKind::Detached, &id)
        ]
    );
}

/// The terminals the next pushed list says the agent has, until it says `wanted`.
fn counted(app: &mut Wire, wanted: u32) -> bool {
    pushed(app, |row| row.terminals == wanted)
}

#[test]
fn pos_a_row_counts_its_attached_terminals() {
    let mut agents = host(1, 2);
    agents.app.as_mut().unwrap().subscribe();
    let (id, terminal) = agents.spawn("fake tui now");
    assert!(counted(agents.app.as_mut().unwrap(), 0));
    let _app_view = terminal.watch(View::App, TermSize::DEFAULT).unwrap();

    let (mut first, _) = a_drawn_attach(&agents, &id);
    let (second, _) = a_drawn_attach(&agents, &id);
    assert!(counted(agents.app.as_mut().unwrap(), 2), "never 2");

    first.send(&Up::Detach);
    assert!(counted(agents.app.as_mut().unwrap(), 1), "never 1");
    drop(second);
    assert!(counted(agents.app.as_mut().unwrap(), 0), "never 0 again");
}

#[test]
fn pos_an_old_client_never_sees_the_new_topic() {
    let mut agents = host(2, 1);
    agents.app.as_mut().unwrap().subscribe();
    let mut newer = agents.host().app();
    subscribed_to_activity(&mut newer);
    let (id, _) = agents.spawn("fake tui now");
    let (mut client, _) = a_drawn_attach(&agents, &id);
    client.send(&Up::Detach);
    let (items, _) = window(&mut newer, 2);
    assert_eq!(items.len(), 2);

    // Both items are published: what the old client gets from here on is after them.
    agents.ask_spawn_as("second", "fake tui now").unwrap();
    let deadline = Instant::now() + WAIT;
    let app = agents.app.as_mut().unwrap();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "no list with the second agent");
        let event = app.event(left).expect("no list with the second agent");
        assert_eq!(event.ev, "agents");
        let snapshot: Snapshot = from_value(event.data).unwrap();
        let rows: Vec<&SessionRow> = snapshot.groups.iter().flat_map(|g| &g.sessions).collect();
        let mut names = rows.iter().filter_map(|row| row.agent.as_ref());
        if names.any(|agent| agent.name.as_str() == "second") {
            break;
        }
    }
}
