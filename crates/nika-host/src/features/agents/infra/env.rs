//! The adapters of the two ports of `domain`: the link to `nika` an agent runs ([`RunBinNika`],
//! S12) and the env it starts in ([`BaseListEnv`], 10.3 Q1), with the function that puts the
//! agent's folder first in its `PATH` ([`agent_env`]).

mod base;
mod names;
mod pathed;
mod run_bin;

#[cfg(test)]
pub(crate) use base::BaseListEnv;
#[cfg(test)]
pub(crate) use names::Platform;
pub(crate) use pathed::PathedEnv;
#[cfg(test)]
pub(crate) use pathed::{agent_env, agent_env_on};
pub(crate) use run_bin::RunBinNika;
#[cfg(test)]
use run_bin::exe_folder_paths;
#[cfg(all(test, unix))]
use run_bin::{refusal_of, sweep_strays};

#[cfg(test)]
mod tests;
