//! The `agents` feature: what an agent is started with. Task 5 gives it the path to `nika` and the
//! env; the spawn that uses them comes with Task 6.
#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Task 6 starts the agents with these; until then only tests use them"
    )
)]

mod domain;
mod infra;

#[allow(
    unused_imports,
    reason = "Task 6 names these from the spawn; until then nothing outside the feature does"
)]
pub(crate) use domain::{AgentBin, AgentBinPaths, AgentEnv, BinRefused, EnvRefused};
#[allow(
    unused_imports,
    reason = "Task 6 names these from the spawn; until then nothing outside the feature does"
)]
pub(crate) use infra::env::{BaseListEnv, RunBinNika, agent_env};
