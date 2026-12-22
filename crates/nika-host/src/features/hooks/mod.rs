//! The `hooks` feature: the one router that both hook transports feed, the held permission
//! requests, and the thread that frees a transport worker while a call is held.
//!
//! The transports (the HTTP listener and the `nika hook` command, Tasks 8 and 9 of E1.4) check a
//! hook and hand it to the router as a [`HookCall`]; the router applies it to the agent table of
//! the `sessions` feature and answers through the call's channel. A permission request is held, at
//! most one per agent, until it times out, its agent exits or the host does.

mod api;
mod app;
mod domain;
mod infra;

pub(crate) use api::register;
pub(crate) use app::{HookLog, HookRouter};
pub(crate) use domain::{HOLD_TIMEOUT, HookRefusals};
/// What a router gets and answers, for the tests of the host in which the test is the router.
#[cfg(test)]
pub(crate) use domain::{HookCall, HookReply};
pub(crate) use infra::channel::HookChannel;
pub(crate) use infra::h1::{H1Handle, H1Limits, H1Listener, H1Wiring, HookAuth};
pub(crate) use infra::ingress::ChannelIngress;
pub(crate) use infra::parker::Parker;

/// The raw TCP client of the listener's tests, for the tests of the host that wires it.
#[cfg(test)]
pub(crate) use infra::h1::testing as h1_client;

#[cfg(test)]
mod tests;
