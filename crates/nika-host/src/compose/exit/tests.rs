//! Tests of what the host does when an agent's process has ended.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use nika_kernel::ids::AgentId;
#[cfg(windows)]
use nika_platform::procinfo::JobHandle;
use nika_platform::testing::TempDir;
use nika_platform::user::{Owner, current_owner};

use super::{ExitChain, exit_observer};
use crate::HostConfig;
use crate::compose::hooks::Hooks;
use crate::compose::tests::temp_config;
use crate::compose::{Event, Spawning, config_features};
use crate::features::hooks::H1Listener;
use crate::features::projects::Projects;
use crate::features::sessions::{ExitObserver, OsPeerIdentity, Sessions};
use crate::shared::clock::{Clock, FakeClock};
use crate::shared::limiter::{CallerKey, RATE_BURST, RATE_PER_SEC, RateLimiter};
use crate::shared::log::HostLog;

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

/// What a host lends its spawner, made over a folder of its own: the real hook plumbing, a table,
/// a limiter and the OS adapter, with a clock that stands still.
struct Parts {
    _temp: TempDir,
    config: HostConfig,
    sessions: Arc<Sessions>,
    peers: OsPeerIdentity,
    hooks: Hooks,
    limiter: Arc<RateLimiter>,
    log: Arc<HostLog>,
    clock: Arc<dyn Clock>,
    events: Sender<Event>,
    _inbox: Receiver<Event>,
    owner: Owner,
    projects: Arc<Projects>,
}

impl Parts {
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let config = temp_config(&temp);
        let log = Arc::new(HostLog::open(&config.paths).unwrap());
        let sessions = Arc::new(Sessions::new());
        let clock: Arc<dyn Clock> = Arc::new(FakeClock::new());
        let hooks = Hooks::start(
            Arc::clone(&sessions),
            Arc::clone(&clock),
            Arc::clone(&log),
            config.hold_timeout,
            H1Listener::bind(),
        )
        .unwrap_or_else(|error| panic!("the hooks did not start: {error}"));
        let limiter = Arc::new(RateLimiter::new(
            RATE_PER_SEC,
            RATE_BURST,
            Arc::clone(&clock),
        ));
        let (events, inbox) = mpsc::channel();
        let owner = current_owner().unwrap();
        let (projects, _) = config_features(&config.paths, owner.clone(), Arc::clone(&clock), &log);
        Self {
            _temp: temp,
            config,
            sessions,
            peers: OsPeerIdentity::default(),
            hooks,
            limiter,
            log,
            clock,
            events,
            _inbox: inbox,
            owner,
            projects,
        }
    }

    /// The host's spawner's parts, as the host builds them.
    fn spawning(&self) -> Spawning<'_> {
        Spawning {
            config: &self.config,
            sessions: &self.sessions,
            peers: &self.peers,
            hooks: &self.hooks,
            limiter: &self.limiter,
            log: &self.log,
            clock: &self.clock,
            events: &self.events,
            owner: &self.owner,
            projects: &self.projects,
        }
    }
}

/// The exit observer in the ports the host gives its start road (the one it tells when an agent
/// has ended) lets go of what the host keeps for the agent. A host that gave the start road only
/// the hook router's observer would pass `exit_observer`'s tests above and still keep every ended
/// agent's buckets for as long as it runs.
#[test]
fn pos_the_exit_observer_of_the_start_ports_lets_go_of_the_buckets_of_the_agent_that_ended() {
    let parts = Parts::new();
    busy(&parts.limiter);
    let observer = parts.spawning().start_ports().exit;

    observer.exited(&id(1));

    // The agent's two buckets are gone; the other agent's two and the user's stay.
    assert_eq!(parts.limiter.tracked(), 3);
}

#[test]
fn neg_the_exit_observer_of_the_start_ports_leaves_the_buckets_of_an_agent_that_did_not_end() {
    let parts = Parts::new();
    busy(&parts.limiter);
    let observer = parts.spawning().start_ports().exit;

    observer.exited(&id(7));

    assert_eq!(parts.limiter.tracked(), 5);
}

/// On Windows the same observer lets go of the job of the agent that ended, so the peer check
/// resolves no client to it any more and its job closes. Compiled and run by CI only. The job
/// handle the registry holds is seen through the count of the handles to it.
#[cfg(windows)]
#[test]
fn pos_the_exit_observer_of_the_start_ports_lets_go_of_the_job_of_the_agent_that_ended() {
    let parts = Parts::new();
    let job = Arc::new(JobHandle::create().unwrap());
    parts.peers.jobs().insert(id(1), Arc::clone(&job));
    let observer = parts.spawning().start_ports().exit;
    assert_eq!(Arc::strong_count(&job), 2, "the registry holds the job");

    observer.exited(&id(2));

    assert_eq!(
        Arc::strong_count(&job),
        2,
        "another agent's end leaves the job"
    );

    observer.exited(&id(1));

    assert_eq!(Arc::strong_count(&job), 1, "the registry let go of the job");
}
