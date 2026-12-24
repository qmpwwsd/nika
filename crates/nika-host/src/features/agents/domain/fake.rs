//! The fakes of the ports of the `agents` feature that the unit tests of this crate use: no OS, no
//! folder, no program. They live in the domain because the layers above it and beside it may use
//! only the domain. The adapters for the host that the CLI tests start are `infra::fakes`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use nika_kernel::ids::{AgentId, ProjectKey};
use nika_kernel::proc::ProcStart;

use super::{
    AgentBin, AgentBinPaths, AgentEnvBuilder, BinRefused, ClaudeLocator, EnvRefused, HookTargets,
    LocateError, ProjectDirectory,
};
use crate::features::sessions::{
    HookTarget, LaunchPlan, OnExit, PtySpawn, SpawnError, Spawned, TerminalSink,
};

/// A terminal that starts a program that has the process id 4242.
pub(crate) fn live_pty() -> Arc<RecordingPty> {
    Arc::new(RecordingPty::answering(Ok(Spawned {
        pid: 4242,
        start: Some(ProcStart(77)),
    })))
}

/// The projects of a list, by key.
pub(crate) struct FixedProjects(pub(crate) Vec<(ProjectKey, PathBuf)>);

impl ProjectDirectory for FixedProjects {
    fn root(&self, project: &ProjectKey) -> Option<PathBuf> {
        self.0
            .iter()
            .find(|(key, _)| key == project)
            .map(|(_, root)| root.clone())
    }
}

/// A `claude` that is there, or is not, and how often it was asked for.
pub(crate) struct FixedClaude {
    pub(crate) answer: Result<PathBuf, LocateError>,
    pub(crate) asked: AtomicUsize,
}

impl FixedClaude {
    pub(crate) fn at(path: PathBuf) -> Self {
        Self {
            answer: Ok(path),
            asked: AtomicUsize::new(0),
        }
    }

    pub(crate) fn missing() -> Self {
        Self {
            answer: Err(LocateError),
            asked: AtomicUsize::new(0),
        }
    }

    pub(crate) fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

impl ClaudeLocator for FixedClaude {
    fn locate(&self) -> Result<PathBuf, LocateError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.answer.clone()
    }
}

/// A path to `nika` that is given, or refused.
pub(crate) struct FixedBin(pub(crate) Result<AgentBinPaths, BinRefused>);

impl AgentBin for FixedBin {
    fn paths(&self) -> Result<AgentBinPaths, BinRefused> {
        self.0.clone()
    }
}

/// An env that is built whatever the folder is, or is refused, and the folders it was asked for.
pub(crate) struct FixedEnv {
    pub(crate) answer: Result<Vec<(OsString, OsString)>, EnvRefused>,
    pub(crate) asked: Mutex<Vec<PathBuf>>,
}

impl FixedEnv {
    pub(crate) fn giving(env: Vec<(OsString, OsString)>) -> Self {
        Self {
            answer: Ok(env),
            asked: Mutex::default(),
        }
    }

    pub(crate) fn refusing(why: EnvRefused) -> Self {
        Self {
            answer: Err(why),
            asked: Mutex::default(),
        }
    }
}

impl AgentEnvBuilder for FixedEnv {
    fn build(&self, path_dir: &Path) -> Result<Vec<(OsString, OsString)>, EnvRefused> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path_dir.to_path_buf());
        self.answer.clone()
    }
}

/// A hook target that is the same for every agent, and the programs it was asked for.
pub(crate) struct FixedHooks {
    pub(crate) target: Box<dyn Fn(&Path) -> HookTarget + Send + Sync>,
    pub(crate) asked: Mutex<Vec<PathBuf>>,
}

impl FixedHooks {
    pub(crate) fn http(port: u16) -> Self {
        Self {
            target: Box::new(move |_| HookTarget::Http { port }),
            asked: Mutex::default(),
        }
    }

    pub(crate) fn command_with(nika: PathBuf) -> Self {
        Self {
            target: Box::new(move |_| HookTarget::Command { nika: nika.clone() }),
            asked: Mutex::default(),
        }
    }
}

impl HookTargets for FixedHooks {
    fn target(&self, nika: &Path) -> HookTarget {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(nika.to_path_buf());
        (self.target)(nika)
    }
}

/// A terminal that starts nothing: it notes each plan and the agent it was for, answers `result`
/// and keeps the exit callbacks, so a test ends an agent when it likes.
pub(crate) struct RecordingPty {
    pub(crate) result: Result<Spawned, SpawnError>,
    pub(crate) plans: Mutex<Vec<(AgentId, LaunchPlan)>>,
    pub(crate) exits: Mutex<Vec<OnExit>>,
}

impl RecordingPty {
    pub(crate) fn answering(result: Result<Spawned, SpawnError>) -> Self {
        Self {
            result,
            plans: Mutex::default(),
            exits: Mutex::default(),
        }
    }

    pub(crate) fn spawned(&self) -> usize {
        self.plans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

impl PtySpawn for RecordingPty {
    fn spawn(
        &self,
        plan: &LaunchPlan,
        id: AgentId,
        _: Arc<dyn TerminalSink>,
        on_exit: OnExit,
    ) -> Result<Spawned, SpawnError> {
        self.plans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((id, plan.clone()));
        self.exits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(on_exit);
        self.result
    }
}
