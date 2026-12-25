//! "Needs you" on the wire: an agent at a start dialog, before any hook of its own.

use std::time::Instant;

use nika_kernel::view::{RowState, SessionRow, Snapshot};
use serde_json::from_value;

use super::{Agents, WAIT, type_as_person};
use crate::compose::index_tests::Wire;

/// Reads `agents` events until the row of the agent is `wanted`, for [`WAIT`] at most.
pub(super) fn pushed(app: &mut Wire, wanted: impl Fn(&SessionRow) -> bool) -> bool {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let Some(event) = app.event(left) else {
            return false;
        };
        let snapshot: Snapshot = from_value(event.data).unwrap();
        let mut rows = snapshot.groups.iter().flat_map(|group| &group.sessions);
        if rows.any(|row| row.agent.is_some() && wanted(row)) {
            return true;
        }
    }
}

#[test]
fn pos_the_app_sees_needs_you_for_a_trust_dialog() {
    let mut agents = Agents::start();
    agents.app.as_mut().unwrap().subscribe();
    let (_, terminal) = agents.spawn("fake trust-first now");

    let asks = pushed(agents.app.as_mut().unwrap(), |row| {
        row.state == RowState::Attention
            && row.attention.as_deref() == Some("Claude asks a question in its terminal")
    });
    assert!(asks, "no list said that the agent asks");

    type_as_person(&terminal, b"\r").unwrap();
    let answered = pushed(agents.app.as_mut().unwrap(), |row| {
        row.state != RowState::Attention && row.attention.is_none()
    });
    assert!(answered, "no list said that the dialog is gone");
}
