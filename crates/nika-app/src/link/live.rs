//! The live link: two connections to the host, one for calls and one for events.
//!
//! There is one lock, over the state, the pair of connections and the sends to the page. No
//! thread holds it while it waits for the host: a call takes its connection out of the lock,
//! asks, and puts it back.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
#[cfg(all(test, feature = "test-fakes"))]
use std::time::{Duration, Instant};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{PROTO, PROTO_REASON, Proto};
use nika_platform::channel::{Conn, ConnectError};
use serde_json::{Value, json};

use super::HostLink;
use super::events::{Failed, Limits, Miss, Reading, Side, closed, end_old_host, greet, split};
use super::road::{Road, RoadError};
use super::state::{LinkState, PageEvent};
use crate::commands::refusal;

mod take;

/// The place of each connection in a pair.
const CALLS: usize = 0;
const EVENTS: usize = 1;

/// The two connections of one link.
struct Pair {
    /// `None` while a call has it.
    sides: [Option<Side>; 2],
    closers: [Conn; 2],
}

/// A pair that is not yet the link's: its threads have not started.
struct Made {
    pair: Pair,
    readings: [Reading; 2],
}

/// What the one lock guards.
struct Core {
    state: LinkState,
    /// Each pair has its own number. What comes from an older one is dropped.
    number: u64,
    pair: Option<Pair>,
    /// Whether the try under way may start a host: a waiting `ping` then makes no other.
    starting: bool,
    /// The number of the last `shell.link` sent.
    told: u64,
    /// The protocol of the host of another major.
    old: Proto,
    #[cfg(all(test, feature = "test-fakes"))]
    threads: Vec<thread::JoinHandle<()>>,
    #[cfg(all(test, feature = "test-fakes"))]
    waiting: usize,
}

/// The link to the host, and the page it tells.
pub(crate) struct LiveLink {
    road: Box<dyn Road>,
    page: Arc<dyn Fn(PageEvent) + Send + Sync>,
    limits: Limits,
    core: Mutex<Core>,
    /// Signalled when the state changes or a connection is put back.
    changed: Condvar,
    me: Weak<Self>,
}

fn link_data(state: &LinkState) -> Value {
    let (state, reason, agents) = match *state {
        LinkState::Connecting => ("connecting", None, None),
        LinkState::Online => ("online", None, None),
        LinkState::Offline { reason } => ("offline", Some(reason), None),
        LinkState::Mismatch { agents } => ("mismatch", None, Some(agents)),
    };
    json!({ "state": state, "reason": reason, "agents": agents })
}

fn unavailable(reason: &str) -> ErrorBody {
    refusal(ErrorCode::Unavailable, Some(reason))
}

impl LiveLink {
    /// A link that has not connected yet. `page` must not wait for the page.
    #[cfg_attr(
        feature = "test-fakes",
        allow(dead_code, reason = "the tests choose their own time limit")
    )]
    pub(crate) fn new(
        road: Box<dyn Road>,
        page: Arc<dyn Fn(PageEvent) + Send + Sync>,
    ) -> Arc<Self> {
        Self::with_limits(road, page, Limits::default())
    }

    pub(super) fn with_limits(
        road: Box<dyn Road>,
        page: Arc<dyn Fn(PageEvent) + Send + Sync>,
        limits: Limits,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            road,
            page,
            limits,
            core: Mutex::new(Core {
                state: LinkState::Connecting,
                number: 0,
                pair: None,
                starting: false,
                told: 0,
                old: PROTO,
                #[cfg(all(test, feature = "test-fakes"))]
                threads: Vec::new(),
                #[cfg(all(test, feature = "test-fakes"))]
                waiting: 0,
            }),
            changed: Condvar::new(),
            me: me.clone(),
        })
    }

    /// Connects, starting a host when none runs, on a thread of its own. Once, at launch.
    pub(crate) fn open(self: &Arc<Self>) {
        self.begin(&mut self.lock(), true, None);
    }

    fn lock(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends the page the state. The lock is held, so that the page gets the states in order: of
    /// all sends only `open`'s is from the main thread, and nothing is queued before it.
    fn send(&self, core: &mut Core) {
        core.told += 1;
        (self.page)(PageEvent {
            ev: "shell.link".to_owned(),
            seq: core.told,
            data: link_data(&core.state),
        });
    }

    fn set(&self, core: &mut Core, state: LinkState) {
        core.state = state;
        self.send(core);
        self.changed.notify_all();
    }

    /// Runs `work` on a new thread. False when the system gives none.
    fn spawn(core: &mut Core, work: impl FnOnce() + Send + 'static) -> bool {
        let spawned = thread::Builder::new()
            .name("nika-link".to_owned())
            .spawn(work);
        match spawned {
            #[cfg(all(test, feature = "test-fakes"))]
            Ok(thread) => {
                core.threads.push(thread);
                true
            }
            #[cfg(not(all(test, feature = "test-fakes")))]
            Ok(_) => {
                let _ = core;
                true
            }
            Err(_) => false,
        }
    }

    /// Starts a try on its own thread. It fails as `offline` with `fallback`, when given, in
    /// place of its own reason.
    fn begin(&self, core: &mut Core, start: bool, fallback: Option<&'static str>) {
        core.starting = start;
        self.set(core, LinkState::Connecting);
        let link = self.me.upgrade();
        let tries = move || {
            if let Some(link) = link {
                link.settle(link.attempt(start), fallback);
            }
        };
        if !Self::spawn(core, tries) {
            self.set(core, LinkState::Offline { reason: "setup" });
        }
    }

    /// Makes both connections. Only the first may start a host. No lock is held.
    fn attempt(&self, start: bool) -> Result<Made, Miss> {
        let calls = greet(&*self.road, start, PROTO, self.limits.answer)?;
        let events = greet(&*self.road, false, PROTO, self.limits.answer)?;
        let (calls, calls_reading, calls_closer) = split(calls, false)?;
        let (events, events_reading, events_closer) = split(events, true)?;
        Ok(Made {
            pair: Pair {
                sides: [Some(calls), Some(events)],
                closers: [calls_closer, events_closer],
            },
            readings: [calls_reading, events_reading],
        })
    }

    /// Makes the result of a try the link's state.
    fn settle(&self, made: Result<Made, Miss>, fallback: Option<&'static str>) {
        let mut core = self.lock();
        core.starting = false;
        let state = match made {
            Ok(made) => self.install(&mut core, made),
            Err(Miss::Offline(reason)) => LinkState::Offline {
                reason: fallback.unwrap_or(reason),
            },
            Err(Miss::Mismatch { host, agents }) => {
                core.old = host;
                LinkState::Mismatch { agents }
            }
        };
        self.set(&mut core, state);
    }

    /// Takes the pair as the link's and starts its readers. They wait for the lock, so the page
    /// hears `online` before anything they bring.
    fn install(&self, core: &mut Core, made: Made) -> LinkState {
        core.number += 1;
        let number = core.number;
        core.pair = Some(made.pair);
        for reading in made.readings {
            let link = self.me.clone();
            if !Self::spawn(core, move || reading.run(number, &link)) {
                Self::drop_pair(core);
                return LinkState::Offline { reason: "setup" };
            }
        }
        LinkState::Online
    }

    /// Ends both connections, so that their readers end.
    fn drop_pair(core: &mut Core) {
        if let Some(pair) = core.pair.take() {
            core.number += 1;
            for closer in pair.closers {
                // It may have ended already.
                let _ = closer.shutdown();
            }
        }
    }

    /// Sends the page an event of the pair `number`, unless a newer one has taken its place.
    pub(super) fn deliver(&self, number: u64, event: PageEvent) {
        let core = self.lock();
        if number == core.number && core.pair.is_some() {
            (self.page)(event);
        }
    }

    /// A connection of the pair `number` has ended: closes the other and tries once again,
    /// without starting a host.
    pub(super) fn ended(&self, number: u64) {
        let mut core = self.lock();
        if number != core.number || core.pair.is_none() {
            return;
        }
        Self::drop_pair(&mut core);
        self.begin(&mut core, false, Some("closed"));
    }

    #[cfg(all(test, feature = "test-fakes"))]
    pub(super) fn number(&self) -> u64 {
        self.lock().number
    }

    /// The operations that wait for a connection.
    #[cfg(all(test, feature = "test-fakes"))]
    pub(super) fn waiting(&self) -> usize {
        self.lock().waiting
    }

    /// Ends the connections and waits for every thread of the link.
    #[cfg(all(test, feature = "test-fakes"))]
    pub(super) fn close(&self) {
        loop {
            let threads = {
                let mut core = self.lock();
                Self::drop_pair(&mut core);
                std::mem::take(&mut core.threads)
            };
            if threads.is_empty() {
                return;
            }
            let since = Instant::now();
            for thread in threads {
                while !thread.is_finished() {
                    assert!(
                        since.elapsed() < Duration::from_secs(20),
                        "waited in vain for a thread of the link to end"
                    );
                    thread::sleep(Duration::from_millis(5));
                }
                let _ = thread.join();
            }
        }
    }
}

impl HostLink for LiveLink {
    fn call(&self, op: &str, args: Value) -> Result<Value, ErrorBody> {
        let op = OpName::parse(op).ok_or_else(|| refusal(ErrorCode::Unsupported, None))?;
        let slot = match op {
            OpName::Subscribe | OpName::Unsubscribe => EVENTS,
            _ => CALLS,
        };
        let (number, mut side) = self.take(op == OpName::Ping, slot)?;
        match side.ask(op, args, &self.limits) {
            Ok(data) => {
                self.put_back(number, slot, side);
                Ok(data)
            }
            Err(Failed::Refused(body)) => {
                self.put_back(number, slot, side);
                Err(body)
            }
            Err(Failed::Broken(body)) => {
                self.ended(number);
                Err(body)
            }
        }
    }

    fn state(&self) -> LinkState {
        self.lock().state.clone()
    }

    fn restart_host(&self) -> Result<(), ErrorBody> {
        let old = {
            let mut core = self.lock();
            if !matches!(core.state, LinkState::Mismatch { .. }) {
                return Err(refusal(ErrorCode::Conflict, None));
            }
            core.starting = true;
            self.set(&mut core, LinkState::Connecting);
            core.old
        };
        let Limits { answer, end, .. } = self.limits;
        if let Err(reason) = end_old_host(&*self.road, old, answer, end) {
            self.settle(Err(Miss::Offline(reason)), None);
            return Err(unavailable(reason));
        }
        self.settle(self.attempt(true), None);
        match self.state() {
            LinkState::Online => Ok(()),
            LinkState::Offline { reason } => Err(unavailable(reason)),
            LinkState::Mismatch { .. } => Err(refusal(ErrorCode::Unsupported, Some(PROTO_REASON))),
            LinkState::Connecting => Err(closed()),
        }
    }

    fn no_host(&self) -> bool {
        matches!(
            self.road.connect(false),
            Err(RoadError::Connect(ConnectError::NotRunning))
        )
    }

    fn greet_again(&self) -> Option<u32> {
        if !matches!(self.lock().state, LinkState::Mismatch { .. }) {
            return None;
        }
        // No lock while the host is asked.
        let found = greet(&*self.road, false, PROTO, self.limits.answer);
        let mut core = self.lock();
        if !matches!(core.state, LinkState::Mismatch { .. }) {
            return None;
        }
        match found {
            Err(Miss::Mismatch { host, agents }) => {
                core.old = host;
                self.set(&mut core, LinkState::Mismatch { agents });
                Some(agents)
            }
            Ok(_) => {
                self.begin(&mut core, false, None);
                None
            }
            Err(Miss::Offline(reason)) => {
                self.set(&mut core, LinkState::Offline { reason });
                None
            }
        }
    }

    fn tell(&self) {
        self.send(&mut self.lock());
    }
}
