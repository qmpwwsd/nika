//! The `agents` feature: starting an agent. It finds the project's folder, `claude`, the path to
//! `nika` and the env, and hands the launch to the agent table's start road.

mod api;
mod app;
mod domain;
mod infra;

#[cfg(test)]
pub(crate) use api::fake::{PROJECT, spawner_over, working_spawner};
pub(crate) use api::register;
pub(crate) use app::{AgentSpawner, SpawnPorts};
#[cfg(test)]
pub(crate) use domain::fake::{RecordingPty, live_pty};
pub(crate) use domain::{ClaudeLocator, HookTargets};
pub(crate) use infra::env::{PathedEnv, RunBinNika};
#[cfg(feature = "test-fakes")]
pub(crate) use infra::fakes::SiblingFakeClaude;
#[cfg(any(test, not(feature = "test-fakes")))]
pub(crate) use infra::none::NoClaude;
pub(crate) use infra::projects::RegisteredProjects;
#[cfg(test)]
pub(crate) use infra::projects::registered_over;
