//! A spawner for the tests that go through `agent.spawn`: every port works, and the one the test
//! cares about is the one it gives. It lives in the `api` layer because it builds the spawner of
//! the `app` layer from the fakes of the domain.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use nika_kernel::ids::{AgentId, ProjectKey};

use crate::features::agents::app::{AgentSpawner, SpawnPorts};
use crate::features::agents::domain::fake::{
    FixedBin, FixedClaude, FixedEnv, FixedHooks, FixedProjects, RecordingPty,
};
use crate::features::agents::domain::{AgentBinPaths, ClaudeLocator, ProjectDirectory};
use crate::features::sessions::{
    ClaudeRuntime, ExitObserver, FakeScreens, RandomMinter, Sessions, StartPorts,
};
use crate::shared::clock::{Clock, FakeClock};

/// The key of the one project [`working_spawner`] knows.
pub(crate) const PROJECT: &str = "2222222222222222";

/// A folder that exists on no machine, whatever the OS.
fn root() -> PathBuf {
    PathBuf::from(if cfg!(windows) { r"C:\fake" } else { "/fake" })
}

/// A spawner over `sessions` and `pty` that finds its project in `projects` and its `claude` with
/// `claude`, and whose other ports work: a trusted path to `nika`, an env, and hooks that go to
/// port 4711. The real runtime and the real minter are used.
pub(crate) fn spawner_over(
    sessions: Arc<Sessions>,
    pty: Arc<RecordingPty>,
    projects: Arc<dyn ProjectDirectory>,
    claude: Arc<dyn ClaudeLocator>,
) -> AgentSpawner {
    struct NoObserver;
    impl ExitObserver for NoObserver {
        fn exited(&self, _: &AgentId) {}
    }
    let root = root();
    let start = StartPorts {
        runtime: Arc::new(ClaudeRuntime),
        pty,
        screens: Arc::new(FakeScreens),
        minter: Arc::new(RandomMinter),
        exit: Arc::new(NoObserver),
        log: Arc::new(|_| {}),
        clock: Arc::new(FakeClock::new()) as Arc<dyn Clock>,
    };
    let world = SpawnPorts {
        projects,
        claude,
        bin: Arc::new(FixedBin(Ok(AgentBinPaths {
            path_dir: root.join("bin"),
            nika: root.join("bin").join("nika"),
        }))),
        env: Arc::new(FixedEnv::giving(vec![(
            OsString::from("PATH"),
            OsString::from("/fake/bin"),
        )])),
        hooks: Arc::new(FixedHooks::http(4711)),
    };
    AgentSpawner::new(sessions, start, world)
}

/// A spawner over `sessions` and `pty` whose every port works: the project `PROJECT` is there,
/// with `claude`.
pub(crate) fn working_spawner(sessions: Arc<Sessions>, pty: Arc<RecordingPty>) -> AgentSpawner {
    let root = root();
    let project = (ProjectKey::parse(PROJECT).unwrap(), root.join("project"));
    spawner_over(
        sessions,
        pty,
        Arc::new(FixedProjects(vec![project])),
        Arc::new(FixedClaude::at(root.join("claude"))),
    )
}
