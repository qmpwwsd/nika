//! The hook router: applies each hook to the agent table, and keeps the permission requests that
//! must stay open.
//!
//! Both transports hand it a [`HookCall`] and wait on the call's channel. Almost every call is
//! answered [`HookReply::Empty`] before [`deliver`](HookRouter::deliver) returns. A permission
//! request of a running agent is held instead: its channel is kept, one per agent, and answered
//! `Empty` when the hold times out ([`tick`](HookRouter::tick)), when the agent exits
//! ([`ExitObserver`]) or when the host does ([`release_all`](HookRouter::release_all)). Claude
//! then falls back to its own dialog. An agent that ends between the table's answer and the hold
//! has the hold let go at once, as the exit would have let it go.
//!
//! One lock guards the holds. It is never held while the table, the log or a transport is called.
//!
//! [`release_all`](HookRouter::release_all) also closes the router: from then on a permission
//! request is answered `Empty` at once and never held, so a call that races the host's exit cannot
//! be left open after the last release.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use nika_kernel::ids::AgentId;

use crate::features::hooks::domain::{HookCall, HookIngress, HookRefusals, HookReply};
use crate::features::sessions::{AgentRuntime, ExitObserver, HookOutcome, RawHook, Sessions};
use crate::shared::clock::Clock;
use crate::shared::log::LogEvent;

/// Why the router refuses a second held call of one agent.
const SECOND_HOLD: &str = "second-hold";

/// The HTTP status class of a refused second hold: a conflict with the call that is held.
const CONFLICT: u16 = 409;

/// Where the router writes what it logs. The host builds it from its log, as it does the sinks of
/// the other parts: `Arc::new(move |event| log.write(event))`.
pub(crate) type HookLog = Arc<dyn Fn(LogEvent) + Send + Sync>;

/// What the router asks of the agent table: what a hook does to it, and whether an agent still
/// runs. The host's table is [`Sessions`]; a test of the router puts its own in its place.
pub(crate) trait HookTable: Send + Sync {
    /// What the hook `raw` of the agent `agent` does to the table (see [`Sessions::on_hook`]).
    fn on_hook(
        &self,
        agent: &AgentId,
        raw: &RawHook,
        runtime: &dyn AgentRuntime,
        now_ms: u64,
    ) -> HookOutcome;

    /// Whether the agent `agent` still runs. One the table does not know does not.
    fn is_live(&self, agent: &AgentId) -> bool;
}

impl HookTable for Sessions {
    fn on_hook(
        &self,
        agent: &AgentId,
        raw: &RawHook,
        runtime: &dyn AgentRuntime,
        now_ms: u64,
    ) -> HookOutcome {
        Self::on_hook(self, agent, raw, runtime, now_ms)
    }

    fn is_live(&self, agent: &AgentId) -> bool {
        Self::is_live(self, agent)
    }
}

/// A call the router keeps open.
struct Hold {
    /// Where the transport waits for the answer.
    reply: Sender<HookReply>,
    /// When the hold began, on the router's monotonic clock.
    since: Instant,
}

/// Why a permission request is not kept.
enum TurnedAway {
    /// The agent holds a call already: refused, and reported.
    SecondHold,
    /// The host is leaving: answered `Empty`, and nothing to report.
    Closed,
}

/// Routes hooks to the agent table and holds permission requests.
///
/// It is shared behind an `Arc` by the router thread, the ticker, the exit road and the shutdown.
pub(crate) struct HookRouter {
    table: Arc<dyn HookTable>,
    runtime: Arc<dyn AgentRuntime>,
    clock: Arc<dyn Clock>,
    log: HookLog,
    refusals: HookRefusals,
    hold_timeout: Duration,
    holds: Mutex<HashMap<AgentId, Hold>>,
    /// Set by `release_all`, under the lock of `holds`, and read under it when a hold is made.
    closed: AtomicBool,
}

impl HookRouter {
    /// A router for the agents of `table`, which `runtime` tells what a hook means. A hold ends
    /// after `hold_timeout` on `clock`; the time a status changed is the clock's wall-clock time.
    /// A refused call is reported to `refusals`, the host's one throttled sink for every refusal.
    pub(crate) fn new(
        table: Arc<dyn HookTable>,
        runtime: Arc<dyn AgentRuntime>,
        clock: Arc<dyn Clock>,
        log: HookLog,
        refusals: HookRefusals,
        hold_timeout: Duration,
    ) -> Self {
        Self {
            table,
            runtime,
            clock,
            log,
            refusals,
            hold_timeout,
            holds: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
        }
    }

    fn holds(&self) -> MutexGuard<'_, HashMap<AgentId, Hold>> {
        // Each use of the map is one call, so a panic of another thread leaves it whole.
        self.holds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes calls from `ingress` for as long as the host runs, and delivers each.
    pub(crate) fn run(&self, ingress: &dyn HookIngress) -> ! {
        loop {
            self.deliver(ingress.next());
        }
    }

    /// Applies one hook to its agent and answers it, or holds it.
    ///
    /// A hook the table applies, and one it ignores (an agent that is unknown or has ended, or an
    /// event that means nothing), is answered [`HookReply::Empty`] at once. A permission request
    /// of a running agent is held; a second one while the first is held is answered
    /// `Refused("second-hold")` at once and logged, and the first stays held.
    pub(crate) fn deliver(&self, call: HookCall) {
        let HookCall {
            agent,
            event,
            body,
            reply,
        } = call;
        let raw = RawHook { event, body };
        let outcome = self
            .table
            .on_hook(&agent, &raw, self.runtime.as_ref(), self.clock.unix_ms());
        match outcome {
            HookOutcome::Applied | HookOutcome::Ignored => answer(&reply, HookReply::Empty),
            HookOutcome::Hold => self.hold(&agent, reply),
        }
    }

    /// Keeps `reply` as the hold of `agent`, refuses it when the agent has one already, or lets it
    /// go when the router is closed or the agent has ended.
    fn hold(&self, agent: &AgentId, reply: Sender<HookReply>) {
        let since = self.clock.now();
        let turned_away = {
            let mut holds = self.holds();
            if self.closed.load(Ordering::Acquire) {
                Some((TurnedAway::Closed, reply))
            } else {
                match holds.entry(agent.clone()) {
                    Entry::Vacant(slot) => {
                        slot.insert(Hold { reply, since });
                        None
                    }
                    Entry::Occupied(_) => Some((TurnedAway::SecondHold, reply)),
                }
            }
        };
        match turned_away {
            None => self.release_if_ended(agent),
            Some((TurnedAway::Closed, reply)) => answer(&reply, HookReply::Empty),
            Some((TurnedAway::SecondHold, reply)) => {
                answer(&reply, HookReply::Refused(SECOND_HOLD));
                (self.refusals)(CONFLICT, SECOND_HOLD);
            }
        }
    }

    /// Lets go the hold just made for `agent` when the agent has ended meanwhile.
    ///
    /// The table decided the call was a hold while the agent ran, and the agent may have ended
    /// before the hold was in the map: [`exited`](ExitObserver::exited) then ran, found nothing
    /// and is gone, and nothing else would answer the call until it timed out. The table is asked
    /// after the insert, and never under the lock: an exit that comes after this question finds
    /// the hold. Whoever takes the hold out of the map answers it, so it is answered once.
    fn release_if_ended(&self, agent: &AgentId) {
        if !self.table.is_live(agent) {
            self.release_agent(agent);
        }
    }

    /// Lets go the holds that are `hold_timeout` old or older, answering each `Empty`.
    ///
    /// The ticker thread calls it every second.
    pub(crate) fn tick(&self) {
        let now = self.clock.now();
        let timeout = self.hold_timeout;
        let expired = self
            .holds()
            .extract_if(|_, hold| now.saturating_duration_since(hold.since) >= timeout)
            .collect();
        self.release(expired, "timeout");
    }

    /// Lets go the hold of the agent `id`, if it has one, answering it `Empty`.
    pub(crate) fn release_agent(&self, id: &AgentId) {
        let held = self.holds().remove_entry(id).into_iter().collect();
        self.release(held, "agent-exit");
    }

    /// Lets go every hold, answering each `Empty`, and closes the router: a permission request that
    /// comes after this is answered `Empty` at once and not held. The host calls it before it exits.
    pub(crate) fn release_all(&self) {
        let all = {
            let mut holds = self.holds();
            // Closed in the same lock hold as the drain, so no hold slips in between the two.
            self.closed.store(true, Ordering::Release);
            holds.drain().collect()
        };
        self.release(all, "host-exit");
    }

    /// How many calls the router keeps open: a test of the code that wires the router waits for
    /// this before it acts, instead of sleeping.
    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.holds().len()
    }

    /// Answers `held` `Empty` and logs each, with `why`. The holds are out of the map already, so
    /// no lock is held here.
    fn release(&self, held: Vec<(AgentId, Hold)>, why: &'static str) {
        for (agent, hold) in held {
            answer(&hold.reply, HookReply::Empty);
            (self.log)(LogEvent::HoldReleased { agent, why });
        }
    }
}

impl ExitObserver for HookRouter {
    fn exited(&self, id: &AgentId) {
        self.release_agent(id);
    }
}

/// Sends `reply` down `to`. A transport that went away has dropped its end, and there is nobody to
/// tell.
fn answer(to: &Sender<HookReply>, reply: HookReply) {
    let _ = to.send(reply);
}

#[cfg(test)]
mod tests;
