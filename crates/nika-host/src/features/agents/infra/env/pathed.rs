//! The env of an agent with the folder of `nika` first in its `PATH` ([`agent_env`]).

use std::ffi::OsString;
use std::iter;
use std::path::{Path, PathBuf};

use super::base::BaseListEnv;
use super::names::{PATH, Platform};
use crate::features::agents::domain::{AgentEnv, AgentEnvBuilder, EnvRefused};

/// The env of an agent: a base list with the folder of `nika` first in its `PATH`
/// ([`agent_env`]). When the base list could not be made, it holds why, and every build says so.
#[derive(Debug, Clone)]
pub(crate) struct PathedEnv {
    pub(super) base: Result<BaseListEnv, EnvRefused>,
}

impl PathedEnv {
    /// The env that starts from `base`.
    #[cfg(test)]
    pub(crate) const fn new(base: BaseListEnv) -> Self {
        Self { base: Ok(base) }
    }

    /// The env that starts from the list of this process's own env and account. A list that
    /// cannot be made (a Windows env without `SystemRoot`) is kept as the refusal of every build,
    /// so the host still runs and only the start of an agent fails.
    pub(crate) fn of_process() -> Self {
        Self {
            base: BaseListEnv::from_process(),
        }
    }
}

impl AgentEnvBuilder for PathedEnv {
    fn build(&self, path_dir: &Path) -> Result<Vec<(OsString, OsString)>, EnvRefused> {
        match &self.base {
            Ok(base) => agent_env(base.base(), path_dir),
            Err(why) => Err(why.clone()),
        }
    }
}

/// `base` with `PATH` set to `path_dir` first, then the entries of the base's own `PATH`, joined
/// with the OS's separator. An entry that is not absolute is not kept: an empty or relative one is
/// looked up in the current folder, which is the project's. A base without `PATH` gets one that is
/// `path_dir` alone. Everything else stays as it is, in its place.
///
/// # Errors
///
/// [`EnvRefused::PathDir`] when `path_dir` is empty, is not an absolute path (a `PATH` entry that
/// is relative is looked up in the current folder) or holds the platform's separator or a double
/// quote, so that it cannot be one entry. Nothing is sent then, and never a `PATH` without the
/// folder.
pub(crate) fn agent_env(
    base: Vec<(OsString, OsString)>,
    path_dir: &Path,
) -> Result<Vec<(OsString, OsString)>, EnvRefused> {
    agent_env_on(Platform::current(), base, path_dir)
}

/// [`agent_env`] for `platform`: it decides which names are `PATH`.
pub(crate) fn agent_env_on(
    platform: Platform,
    base: Vec<(OsString, OsString)>,
    path_dir: &Path,
) -> Result<Vec<(OsString, OsString)>, EnvRefused> {
    if !path_dir.is_absolute() || platform.cannot_be_one_path_entry(path_dir) {
        return Err(EnvRefused::PathDir);
    }
    let own = base
        .iter()
        .find(|(name, _)| platform.is_name(name, PATH))
        .map(|(_, value)| value);
    let kept = own
        .into_iter()
        .flat_map(|value| std::env::split_paths(value))
        .filter(|entry| entry.is_absolute());
    let entries: Vec<PathBuf> = iter::once(path_dir.to_path_buf()).chain(kept).collect();
    let joined = std::env::join_paths(entries).map_err(|_| EnvRefused::PathDir)?;

    // `PATH` takes the place of the base's first, and a second one (another case on Windows) goes.
    let mut env = Vec::with_capacity(base.len() + 1);
    let mut set = false;
    for (name, value) in base {
        if !platform.is_name(&name, PATH) {
            env.push((name, value));
        } else if !set {
            env.push((OsString::from(PATH), joined.clone()));
            set = true;
        }
    }
    if !set {
        env.push((OsString::from(PATH), joined));
    }
    Ok(env)
}
