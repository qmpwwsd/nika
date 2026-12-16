//! The `sessions` feature: who a connection is, what it may ask, and the agents the host knows.
//!
//! `Caller` and `AgentRole` are plain values that live in `shared` so the pipeline can carry them;
//! this facade is where the other features name them.

mod app;

#[allow(
    unused_imports,
    reason = "the facade is where `Caller` and `AgentRole` are named; E1.2 uses only `Caller`"
)]
pub(crate) use crate::shared::caller::{AgentRole, Caller};
pub(crate) use app::{Caps, Identity, Sessions};
