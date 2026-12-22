//! Tests of what the host does when an agent's process has ended.

use std::sync::{Arc, Mutex};

use nika_kernel::ids::AgentId;

use super::{ExitChain, exit_observer};
use crate::features::sessions::ExitObserver;
use crate::shared::clock::FakeClock;
use crate::shared::limiter::{CallerKey, RATE_BURST, RATE_PER_SEC, RateLimiter};

fn id(byte: u8) -> AgentId {
    AgentId::from_bytes([byte; 8])
}

/// What an observer saw: its name, and how many buckets the limiter held when it was told.
type Seen = Arc<Mutex<Vec<(&'static str, usize)>>>;

/// An observer that writes down that it was told, and what the limiter held at that moment.
struct Writes {
    name: &'static str,
    seen: Seen,
    limiter: Arc<RateLimiter>,
}

impl ExitObserver for Writes {
    fn exited(&self, _id: &AgentId) {
        self.seen
            .lock()
            .unwrap()
            .push((self.name, self.limiter.tracked()));
    }
}

fn limiter() -> Arc<RateLimiter> {
    Arc::new(RateLimiter::new(
        RATE_PER_SEC,
        RATE_BURST,
        Arc::new(FakeClock::new()),
    ))
}

/// Two agents and the user, each with a bucket (the agents two: their own and their hooks').
fn busy(limiter: &RateLimiter) {
    for key in [
        CallerKey::Agent(id(1)),
        CallerKey::Hook(id(1)),
        CallerKey::Agent(id(2)),
        CallerKey::Hook(id(2)),
        CallerKey::User,
    ] {
        assert!(limiter.take(key));
    }
}

fn writes(name: &'static str, seen: &Seen, limiter: &Arc<RateLimiter>) -> Arc<dyn ExitObserver> {
    Arc::new(Writes {
        name,
        seen: Arc::clone(seen),
        limiter: Arc::clone(limiter),
    })
}

#[test]
fn pos_the_chain_tells_each_observer_in_its_order() {
    let limiter = limiter();
    let seen: Seen = Arc::default();
    let chain = ExitChain::new(vec![
        writes("a", &seen, &limiter),
        writes("b", &seen, &limiter),
        writes("c", &seen, &limiter),
    ]);

    chain.exited(&id(1));

    let names: Vec<_> = seen.lock().unwrap().iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["a", "b", "c"]);
}

#[test]
fn neg_an_empty_chain_tells_nobody_and_does_not_fail() {
    ExitChain::new(Vec::new()).exited(&id(1));
}

#[test]
fn pos_ended_agent_buckets_are_removed() {
    let limiter = limiter();
    busy(&limiter);
    let seen: Seen = Arc::default();
    let observer = exit_observer(
        writes("hooks", &seen, &limiter),
        &limiter,
        vec![writes("peers", &seen, &limiter)],
    );

    observer.exited(&id(1));

    // The agent's two buckets are gone; the other agent's two and the user's stay.
    assert_eq!(limiter.tracked(), 3);
    // The hook router is told first, and the peers' job after the buckets are let go.
    assert_eq!(*seen.lock().unwrap(), [("hooks", 5), ("peers", 3)]);

    observer.exited(&id(2));

    assert_eq!(limiter.tracked(), 1, "only the user's bucket is left");
}

#[test]
fn neg_an_agent_with_no_bucket_ending_leaves_the_others_as_they_are() {
    let limiter = limiter();
    busy(&limiter);
    let observer = exit_observer(
        writes("hooks", &Seen::default(), &limiter),
        &limiter,
        vec![],
    );

    observer.exited(&id(7));

    assert_eq!(limiter.tracked(), 5);
}
