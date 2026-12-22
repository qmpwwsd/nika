//! The second hook transport behind the op `hook.deliver`: it checks the body with Claude's own
//! parser, gives the call to the router and lets the parker keep a held one.

use std::collections::HashSet;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use nika_claude::hook::{HookEventName, parse_hook};
use nika_kernel::ids::AgentId;
use serde_json::{Value, to_vec};

use crate::features::hooks::domain::{HookCall, HookRelay, HookReply, Relayed, ReplySink};
use crate::features::hooks::infra::live::{Live, LiveGuard};
use crate::features::hooks::infra::parker::Parker;

/// The command transport's front of the router, the parker and its own count of unanswered calls.
/// Cloning it gives another front of the same three.
#[derive(Clone)]
pub(crate) struct HookChannel {
    sink: Sender<HookCall>,
    parker: Parker,
    live: Arc<Live>,
    parked: ParkedAgents,
}

impl HookChannel {
    /// The channel that sends its calls into `sink` and parks the held ones with `parker`.
    pub(crate) fn new(sink: Sender<HookCall>, parker: Parker) -> Self {
        Self {
            sink,
            parker,
            live: Arc::default(),
            parked: Arc::default(),
        }
    }

    /// Waits until every call that was handed to the router has been answered on its connection,
    /// or `limit` has passed. `true` when none waits any more.
    pub(crate) fn wait_replies(&self, limit: Duration) -> bool {
        self.live.wait_none(limit)
    }
}

impl HookRelay for HookChannel {
    fn event(&self, event: &str, body: &Value) -> Option<&'static str> {
        let event = HookEventName::parse(event)?.as_str();
        parse_hook(event, &to_vec(body).ok()?).ok()?;
        Some(event)
    }

    fn relay(&self, agent: AgentId, event: &'static str, body: Value) -> Relayed {
        // Counted before the router has the call, so a call the router can hold is always counted.
        let counted = self.live.enter();
        let (reply, answer) = mpsc::channel();
        // A router that has gone drops the call, and with it the reply end: the answer is `{}`.
        let _ = self.sink.send(HookCall {
            agent: agent.clone(),
            event,
            body,
            reply,
        });
        let held = match Parker::wait(answer) {
            Ok(reply) => return Relayed::Answered(reply),
            Err(held) => held,
        };
        // Only a held call may leave its thread and give back its place (S7), and an agent has
        // one such call at most. Any other waits where it is and stays counted: a router that is
        // slow cannot let a caller pile up connections.
        // The router holds no other event.
        let mark = (event == HookEventName::PermissionRequest.as_str())
            .then(|| ParkedMark::take(&self.parked, agent))
            .flatten();
        let Some(mark) = mark else {
            return Relayed::Answered(held.recv().unwrap_or(HookReply::Empty));
        };
        let parker = self.parker.clone();
        Relayed::Held(Box::new(move |sink| {
            let sink = CountedSink {
                sink,
                _counted: counted,
                _mark: mark,
            };
            parker.park(Box::new(sink), held);
        }))
    }
}

/// The agents that have a parked call in a channel.
type ParkedAgents = Arc<Mutex<HashSet<AgentId>>>;

/// The mark of an agent's parked call. It goes away when it is dropped: with the call, on every
/// road, or after its answer is written.
struct ParkedMark {
    parked: ParkedAgents,
    agent: AgentId,
}

impl ParkedMark {
    /// Marks `agent`; `None` when it is marked already.
    fn take(parked: &ParkedAgents, agent: AgentId) -> Option<Self> {
        let free = parked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(agent.clone());
        free.then(|| Self {
            parked: Arc::clone(parked),
            agent,
        })
    }
}

impl Drop for ParkedMark {
    fn drop(&mut self) {
        self.parked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.agent);
    }
}

/// A held call's sink, counted and marked until its answer is written.
struct CountedSink {
    sink: Box<dyn ReplySink>,
    _counted: LiveGuard,
    _mark: ParkedMark,
}

impl ReplySink for CountedSink {
    fn send(self: Box<Self>, reply: HookReply) {
        // The guards are dropped after the answer is written.
        let Self {
            sink,
            _counted,
            _mark,
        } = *self;
        sink.send(reply);
    }
}
