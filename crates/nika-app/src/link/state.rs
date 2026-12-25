//! What the page is told about the link to the host.

use serde::Serialize;
use serde_json::Value;

/// Where the link to the host stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
#[cfg_attr(
    feature = "test-fakes",
    allow(dead_code, reason = "the fakes build has no link to a host")
)]
pub(crate) enum LinkState {
    /// A connection is being made.
    Connecting,
    /// Calls reach the host.
    Online,
    /// There is no host to reach, and the page's word for why.
    Offline { reason: &'static str },
    /// The host speaks another major protocol, and runs this many agents.
    Mismatch { agents: u32 },
}

/// The payload of `host_event`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(
    feature = "test-fakes",
    allow(dead_code, reason = "the fakes build has no link to a host")
)]
pub(crate) struct PageEvent {
    pub(crate) ev: String,
    pub(crate) seq: u64,
    pub(crate) data: Value,
}
