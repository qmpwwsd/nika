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
pub(crate) use app::{Caps, Identity, Rate, Sessions, StartLog, StartPorts};
#[cfg(test)]
pub(crate) use domain::agent::AgentRecord;
pub(crate) use domain::agent::OwnedSession;
#[cfg(test)]
pub(crate) use domain::identity::{AcceptedView, AgentLookup, AgentRoot, ChainResult, PeerFacts};
pub(crate) use domain::identity::{NoAgents, PeerIdentity};
#[cfg(test)]
pub(crate) use domain::runtime::LaunchPlan;
pub(crate) use domain::runtime::{
    AgentRuntime, ExitObserver, HookOutcome, HookTarget, LaunchSpec, RawHook,
};
#[cfg(test)]
pub(crate) use domain::start::{OnExit, PtySpawn, SpawnError, Spawned};
pub(crate) use domain::start::{StartError, Started};
#[cfg(test)]
pub(crate) use domain::status::{AgentEvent, AgentState};
pub(crate) use infra::claude::ClaudeRuntime;
#[cfg(test)]
pub(crate) use infra::fake::FakePeerIdentity;
pub(crate) use infra::minter::RandomMinter;
pub(crate) use infra::peer::OsPeerIdentity;
pub(crate) use infra::pty::PortablePtySpawn;
