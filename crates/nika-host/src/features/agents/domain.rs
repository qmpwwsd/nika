//! What an agent is started with: the path to `nika` it may run and the env it starts in (S12,
//! 10.3 Q1), the project folder it works in, the `claude` it runs and where its hooks go. The
//! ports are seams the owner decided; the adapters are in `infra`.
//!
//! The domain owns its errors, so nothing here names the platform crate.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use nika_kernel::ids::{AgentName, Brief, ModelId, ProjectKey};

use crate::features::sessions::HookTarget;

#[cfg(test)]
pub(crate) mod fake;

/// Where an agent finds `nika`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentBinPaths {
    /// The folder that goes first in the agent's `PATH`. On Unix it holds exactly one entry,
    /// `nika`, so that `nika spawn` inside an agent runs the same program as the host.
    pub(crate) path_dir: PathBuf,
    /// The `nika` an agent runs: its path inside [`path_dir`](Self::path_dir).
    pub(crate) nika: PathBuf,
}

/// Why no path to `nika` is handed to an agent. The spawn is then refused as unavailable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BinRefused {
    /// This folder or file, the first one from the root down, is one another user could swap.
    Untrusted(PathBuf),
    /// The OS has no check of the path yet (Windows: S11 is E2).
    NotChecked,
    /// The folder or the link in it could not be made or replaced.
    #[cfg_attr(
        windows,
        allow(
            dead_code,
            reason = "Windows makes no link, so only the Unix adapter has this error"
        )
    )]
    Io(io::ErrorKind),
}

/// The path to `nika` an agent gets (S12).
pub(crate) trait AgentBin {
    /// The paths to give an agent, made ready: on Unix the link `nika` exists and points to the
    /// program of this host.
    ///
    /// # Errors
    ///
    /// [`BinRefused`] when the path cannot be trusted or made.
    fn paths(&self) -> Result<AgentBinPaths, BinRefused>;
}

/// Why no env can be built for an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EnvRefused {
    /// A Windows env without `SystemRoot` cannot start a process (os error 87), so none is sent.
    NoSystemRoot,
    /// The folder of `nika` cannot be one entry of a `PATH`: it is not absolute, or it holds the
    /// platform's separator or a double quote.
    PathDir,
}

/// The env an agent starts in, before the host adds the folder of `nika` to its `PATH` and the
/// tokens (10.3 Q1). Only the names of the list are in it.
pub(crate) trait AgentEnv {
    /// The names and values, each name once.
    fn base(&self) -> Vec<(OsString, OsString)>;
}

/// The whole env of an agent but for its tokens: the base list with the folder of `nika` first in
/// its `PATH`.
pub(crate) trait AgentEnvBuilder: Send + Sync {
    /// The env, with `path_dir` first in `PATH`.
    ///
    /// # Errors
    ///
    /// [`EnvRefused`] when no env can be built for an agent.
    fn build(&self, path_dir: &Path) -> Result<Vec<(OsString, OsString)>, EnvRefused>;
}

/// The folder of a project the host knows, by its key. Projects enter the host through the app or
/// the CLI; the key is all a request names.
pub(crate) trait ProjectDirectory: Send + Sync {
    /// The project's folder, as the absolute path the host keeps for it, or `None` for a key the
    /// host does not know.
    fn root(&self, project: &ProjectKey) -> Option<PathBuf>;
}

/// `claude` was not found. The reason is not kept: the host never shows text of the OS or a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LocateError;

/// Where the program every agent runs is.
pub(crate) trait ClaudeLocator: Send + Sync {
    /// The absolute path of `claude`.
    ///
    /// # Errors
    ///
    /// [`LocateError`] when it cannot be found.
    fn locate(&self) -> Result<PathBuf, LocateError>;
}

/// Where the hooks of an agent go: the host's listener (H1) or a command that runs `nika` (H2).
pub(crate) trait HookTargets: Send + Sync {
    /// The target for an agent that may run the program `nika`.
    fn target(&self, nika: &Path) -> HookTarget;
}

/// What a request to start an agent names. Every field is checked already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpawnRequest {
    /// The project whose folder the agent works in.
    pub(crate) project: ProjectKey,
    /// The agent's name, once among the live agents of the project.
    pub(crate) name: AgentName,
    /// The model it runs.
    pub(crate) model: ModelId,
    /// The prompt it starts from.
    pub(crate) brief: Brief,
}

/// Why an agent was not started. No variant holds text of the OS or a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpawnRefused {
    /// The host knows no project with this key.
    UnknownProject,
    /// A live agent of the project has the name.
    NameTaken,
    /// The agent cannot be started now: `claude` or the path to `nika` or the env is not there or
    /// not trusted, or the program did not start.
    Unavailable,
}
