//! What a hook call is, and how a transport hears its answer: plain values and the two small
//! traits that the transports and the router meet at. No I/O.

use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use nika_kernel::ids::AgentId;
use serde_json::Value;

/// How long a held permission request waits before the router lets it go with an empty answer
/// (spec 3.7). Claude then falls back to its own dialog.
pub(crate) const HOLD_TIMEOUT: Duration = Duration::from_secs(600);

/// Where a refused hook call is reported: its HTTP-style status and a constant reason word, never
/// a header value, a path, a token or a body. The host builds one sink for every refusal, so the
/// throttle that keeps a flood of refusals out of the log is shared by the transport and the
/// router.
pub(crate) type HookRefusals = Arc<dyn Fn(u16, &'static str) + Send + Sync>;

/// One hook that Claude posted, as a transport hands it to the router.
///
/// The transport has proved who sent it (the per-agent hook token), checked the event name against
/// `HookEventName` and the body with `parse_hook`. Whoever sent the call waits for its answer on
/// the other end of `reply`.
pub(crate) struct HookCall {
    /// The agent whose token came with the hook.
    pub(crate) agent: AgentId,
    /// Claude's name for the event.
    pub(crate) event: &'static str,
    /// The body, a JSON object that the transport has checked. It is the agent's own text, so it
    /// is not for a log.
    pub(crate) body: Value,
    /// Where the answer goes. A call that is dropped without an answer reads as an empty one.
    pub(crate) reply: Sender<HookReply>,
}

/// What the router tells the transport to answer Claude.
///
/// E5 adds the answers that decide a permission request; E1 only lets Claude go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HookReply {
    /// `{}`: Claude goes on as if no hook had been asked.
    Empty,
    /// The call is refused, with a constant reason (`second-hold`). The transport maps it to the
    /// conflict class of its protocol.
    Refused(&'static str),
}

/// The way of the command transport, `nika hook`, to the router: what `hook.deliver` asks of the
/// host's hook plumbing.
pub(crate) trait HookRelay: Send + Sync {
    /// The event's name as the router takes it, or `None` when `body` is not a hook of the event
    /// `event`: the same check as an HTTP hook's.
    fn event(&self, event: &str, body: &Value) -> Option<&'static str>;

    /// Hands the call to the router and waits a short while for its answer.
    fn relay(&self, agent: AgentId, event: &'static str, body: Value) -> Relayed;
}

/// What became of a relayed call.
pub(crate) enum Relayed {
    /// The router has answered.
    Answered(HookReply),
    /// The router holds the call. Whoever can write its answer hands the sink to this.
    Held(Box<dyn FnOnce(Box<dyn ReplySink>) + Send>),
}

/// Where the router takes its calls from. Blocking is the point: the router thread sleeps in
/// [`next`](Self::next) until a transport has a call.
pub(crate) trait HookIngress {
    /// The next call, once there is one.
    fn next(&self) -> HookCall;
}

/// A transport's way to write one answer: `{}` on a socket for the HTTP transport, the channel
/// reply for the command transport. It answers once, and consumes itself doing so.
pub(crate) trait ReplySink: Send {
    /// Writes `reply`. A peer that has gone away is not an error: there is nobody to tell.
    fn send(self: Box<Self>, reply: HookReply);
}
