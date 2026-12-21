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
#[allow(
    unused_imports,
    reason = "Tasks 6 and 7 of E1.4 build the records and the events from the spawner and the hook router"
)]
pub(crate) use domain::agent::AgentRecord;
pub(crate) use domain::identity::NoAgents;
#[cfg(test)]
pub(crate) use domain::identity::{AgentLookup, ChainResult, PeerFacts};
pub(crate) use domain::runtime::{AgentRuntime, ExitObserver, HookOutcome, RawHook};
#[allow(
    unused_imports,
    reason = "Task 6 of E1.4 builds specs and plans from the spawner"
)]
pub(crate) use domain::runtime::{HookTarget, LaunchPlan, LaunchSpec, LaunchSpecError};
#[allow(
    unused_imports,
    reason = "Tasks 6 and 7 of E1.4 build the records and the events from the spawner and the hook router"
)]
pub(crate) use domain::status::{AgentEvent, AgentState, StatusReason};
#[allow(
    unused_imports,
    reason = "Task 6 of E1.4 starts agents through the runtime; until then nothing outside the feature names it"
)]
pub(crate) use infra::claude::ClaudeRuntime;
#[cfg(test)]
pub(crate) use infra::fake::FakePeerIdentity;
pub(crate) use infra::peer::OsPeerIdentity;
