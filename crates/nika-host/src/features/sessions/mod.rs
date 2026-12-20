//! The `sessions` feature: who a connection is, what it may ask, and the agents the host knows.
//!
//! `Caller` and `AgentRole` are plain values that live in `shared` so the pipeline can carry them;
//! this facade is where the other features name them.

mod app;
mod domain;
mod infra;

#[cfg(test)]
pub(crate) use crate::shared::caller::AgentRole;
pub(crate) use crate::shared::caller::Caller;
pub(crate) use app::{Caps, Identity, Rate, Sessions};
pub(crate) use domain::identity::NoAgents;
#[cfg(test)]
pub(crate) use domain::identity::{AgentLookup, ChainResult, PeerFacts};
#[cfg(test)]
pub(crate) use infra::fake::FakePeerIdentity;
pub(crate) use infra::peer::OsPeerIdentity;
