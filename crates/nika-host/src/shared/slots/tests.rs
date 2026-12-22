use std::collections::HashMap;
use std::sync::{Arc, PoisonError};

use nika_kernel::ids::AgentId;

use super::{Admission, Counted, Slot, Slots};
use crate::shared::server::ServerLimits;

/// The slots of a host with the standard limits.
fn slots() -> Arc<Slots> {
    Slots::new(ServerLimits::default())
}

/// Admits `n` connections, all of them the app's or none, and gives the slots of those that are
/// served.
fn served(slots: &Arc<Slots>, n: u32, app: bool) -> Vec<Slot> {
    (0..n)
        .filter_map(|_| match slots.admit(|| app) {
            Admission::Serve(slot) => Some(slot),
            Admission::Refuse { .. } | Admission::Full => None,
        })
        .collect()
}

fn refused_with(slots: &Arc<Slots>, app: bool) -> Option<(u32, u32)> {
    match slots.admit(|| app) {
        Admission::Refuse { running, max, .. } => Some((running, max)),
        Admission::Serve(_) | Admission::Full => None,
    }
}

fn is_full(slots: &Arc<Slots>, app: bool) -> bool {
    matches!(slots.admit(|| app), Admission::Full)
}

fn agent(byte: u8) -> Counted {
    Counted::Agent(AgentId::from_bytes([byte; 8]))
}

#[test]
fn neg_a_client_that_is_not_the_app_cannot_take_more_than_30_slots() {
    let slots = slots();
    let ordinary = served(&slots, 40, false);
    assert_eq!(ordinary.len(), 30);
    assert_eq!(refused_with(&slots, false), Some((30, 30)));
}

#[test]
fn pos_the_app_has_two_slots_of_its_own_and_may_use_others() {
    let slots = slots();
    let ordinary = served(&slots, 30, false);
    let app = served(&slots, 3, true);
    assert_eq!((ordinary.len(), app.len()), (30, 2));
    drop(ordinary);
    assert_eq!(served(&slots, 40, true).len(), 30, "beyond its own two");
}

#[test]
fn neg_the_33rd_connection_gets_no_thread_and_is_not_asked_who_it_is() {
    let slots = slots();
    let _ordinary = served(&slots, 30, false);
    let _app = served(&slots, 2, true);
    assert!(is_full(&slots, false));
    assert!(matches!(
        slots.admit(|| panic!("asked for a full host")),
        Admission::Full
    ));
}

#[test]
fn neg_a_thread_that_refuses_is_one_of_the_32() {
    let slots = slots();
    let _ordinary = served(&slots, 30, false);
    let first = slots.admit(|| false);
    let second = slots.admit(|| false);
    assert!(matches!(first, Admission::Refuse { .. }));
    assert!(matches!(second, Admission::Refuse { .. }));
    assert!(is_full(&slots, false));
    drop(first);
    assert_eq!(refused_with(&slots, false), Some((30, 30)));
}

#[test]
fn pos_the_app_takes_its_slots_while_refusals_fill_the_32() {
    let slots = slots();
    let _ordinary = served(&slots, 30, false);
    let first = slots.admit(|| false);
    let _second = slots.admit(|| false);
    let app = served(&slots, 3, true);
    assert_eq!(app.len(), 2, "its own two, and never a third: 34 threads");
    assert!(is_full(&slots, true));
    drop(first);
    assert!(is_full(&slots, false), "no new refusal above 32");
}

#[test]
fn pos_a_dropped_slot_is_free_again() {
    let slots = slots();
    let mut ordinary = served(&slots, 30, false);
    assert_eq!(served(&slots, 1, false).len(), 0);
    drop(ordinary.pop());
    assert_eq!(served(&slots, 1, false).len(), 1);
}

#[test]
fn neg_an_agent_gets_two_connections_and_no_third() {
    let slots = slots();
    let first = slots.claim_counted(&agent(1));
    let second = slots.claim_counted(&agent(1));
    assert!(first.is_some() && second.is_some());
    assert!(slots.claim_counted(&agent(1)).is_none());
    assert!(slots.claim_counted(&agent(2)).is_some(), "another agent");
    drop(first);
    assert!(slots.claim_counted(&agent(1)).is_some(), "after one closed");
}

#[test]
fn neg_an_agent_has_one_thread_that_turns_it_away_at_a_time() {
    let slots = slots();
    let first = slots.claim_turnaway(&agent(1));
    assert!(first.is_some());
    assert!(slots.claim_turnaway(&agent(1)).is_none());
    assert!(slots.claim_turnaway(&agent(2)).is_some(), "another agent");
    drop(first);
    assert!(slots.claim_turnaway(&agent(1)).is_some(), "after it ended");
}

#[test]
fn pos_an_agent_with_no_connection_left_is_not_counted() {
    let slots = slots();
    let counted = |slots: &Slots| {
        let held = slots.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.counted.clone()
    };
    let slot = slots.claim_counted(&agent(1));
    assert_eq!(counted(&slots), HashMap::from([(agent(1), 1)]));
    drop(slot);
    assert_eq!(counted(&slots), HashMap::new());
}
