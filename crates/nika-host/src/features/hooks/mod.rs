//! The `hooks` feature: the one router that both hook transports feed, the held permission
//! requests, and the thread that frees a transport worker while a call is held.
//!
//! The transports (the HTTP listener and the `nika hook` command, Tasks 8 and 9 of E1.4) check a
//! hook and hand it to the router as a [`HookCall`]; the router applies it to the agent table of
//! the `sessions` feature and answers through the call's channel. A permission request is held, at
//! most one per agent, until it times out, its agent exits or the host does.

mod app;
mod domain;
mod infra;

pub(crate) use app::{HookLog, HookRouter};
pub(crate) use domain::{HOLD_TIMEOUT, HookCall, HookIngress, HookReply, ReplySink};
pub(crate) use infra::ingress::ChannelIngress;
pub(crate) use infra::parker::Parker;

#[cfg(test)]
mod tests;
