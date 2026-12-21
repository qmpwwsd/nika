//! What an agent is started with: the path to `nika` it may run and the env it starts in (S12,
//! 10.3 Q1). The two ports are seams the owner decided; the adapters are in `infra`.
//!
//! The domain owns its errors, so nothing here names the platform crate.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;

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
