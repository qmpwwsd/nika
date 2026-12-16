//! The `sessions` feature: who a connection is, what it may ask, and the agents the host knows.
//!
//! `Caller` and `AgentRole` are plain values that live in `shared` so the pipeline can carry them;
//! this facade is where the other features name them.

mod app;
mod domain;
mod infra;

#[allow(
    unused_imports,
    reason = "the facade is where `Caller` and `AgentRole` are named; E1.2 uses only `Caller`"
)]
pub(crate) use crate::shared::caller::{AgentRole, Caller};
pub(crate) use app::{Caps, Identity, Sessions};
#[allow(
    unused_imports,
    reason = "the facade is where the identity rule is named; only its tests use it so far"
)]
pub(crate) use domain::identity::{
    AcceptedView, AgentLookup, AgentRoot, ChainResult, IdentityError, MAX_CHAIN_STEPS, PeerFacts,
    PeerIdentity, resolve_caller, walk_chain,
};
#[cfg(any(test, feature = "test-fakes"))]
#[allow(
    unused_imports,
    reason = "the identity stage (E1.3 Task 5) and the tests of the host take the fake here"
)]
pub(crate) use infra::fake::FakePeerIdentity;
#[allow(
    unused_imports,
    reason = "compose builds the adapter in E1.3 Task 5; until then only its tests do"
)]
pub(crate) use infra::peer::OsPeerIdentity;
