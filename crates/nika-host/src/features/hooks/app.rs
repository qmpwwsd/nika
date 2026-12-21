//! The hook router: applies each hook to the agent table, and keeps the permission requests that
//! must stay open.
//!
//! Both transports hand it a [`HookCall`] and wait on the call's channel. Almost every call is
//! answered [`HookReply::Empty`] before [`deliver`](HookRouter::deliver) returns. A permission
//! request of a running agent is held instead: its channel is kept, one per agent, and answered
//! `Empty` when the hold times out ([`tick`](HookRouter::tick)), when the agent exits
//! ([`ExitObserver`]) or when the host does ([`release_all`](HookRouter::release_all)). Claude
//! then falls back to its own dialog.
//!
//! One lock guards the holds. It is never held while the table, the log or a transport is called.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use nika_kernel::ids::AgentId;

use crate::features::hooks::domain::{HookCall, HookIngress, HookReply};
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

/// A call the router keeps open.
struct Hold {
    /// Where the transport waits for the answer.
    reply: Sender<HookReply>,
    /// When the hold began, on the router's monotonic clock.
    since: Instant,
}

/// Routes hooks to the agent table and holds permission requests.
///
/// It is shared behind an `Arc` by the router thread, the ticker, the exit road and the shutdown.
pub(crate) struct HookRouter {
    sessions: Arc<Sessions>,
    runtime: Arc<dyn AgentRuntime>,
    clock: Arc<dyn Clock>,
    log: HookLog,
    hold_timeout: Duration,
    holds: Mutex<HashMap<AgentId, Hold>>,
}

impl HookRouter {
    /// A router for the agents of `sessions`, which `runtime` tells what a hook means. A hold ends
    /// after `hold_timeout` on `clock`; the time a status changed is the clock's wall-clock time.
    pub(crate) fn new(
        sessions: Arc<Sessions>,
        runtime: Arc<dyn AgentRuntime>,
        clock: Arc<dyn Clock>,
        log: HookLog,
        hold_timeout: Duration,
    ) -> Self {
        Self {
            sessions,
            runtime,
            clock,
            log,
            hold_timeout,
            holds: Mutex::new(HashMap::new()),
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
        let outcome =
            self.sessions
                .on_hook(&agent, &raw, self.runtime.as_ref(), self.clock.unix_ms());
        match outcome {
            HookOutcome::Applied | HookOutcome::Ignored => answer(&reply, HookReply::Empty),
            HookOutcome::Hold => self.hold(agent, reply),
        }
    }

    /// Keeps `reply` as the hold of `agent`, or refuses it when the agent has one already.
    fn hold(&self, agent: AgentId, reply: Sender<HookReply>) {
        let since = self.clock.now();
        let refused = match self.holds().entry(agent) {
            Entry::Vacant(slot) => {
                slot.insert(Hold { reply, since });
                None
            }
            Entry::Occupied(_) => Some(reply),
        };
        if let Some(reply) = refused {
            answer(&reply, HookReply::Refused(SECOND_HOLD));
            (self.log)(LogEvent::HookRefused {
                status: CONFLICT,
                reason: SECOND_HOLD,
            });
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

    /// Lets go every hold, answering each `Empty`. The host calls it before it exits.
    pub(crate) fn release_all(&self) {
        let all = self.holds().drain().collect();
        self.release(all, "host-exit");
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
