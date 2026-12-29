//! The spawner: what it takes to start an agent of a project. It looks the project's folder up,
//! finds `claude` and the path to `nika`, builds the env and the hook target, and hands the launch
//! to the start road of the agent table. Every refusal says what kind it is and nothing of the OS.

use std::sync::Arc;

use crate::features::agents::domain::{
    AgentBin, AgentEnvBuilder, ClaudeLocator, HookTargets, ProjectDirectory, SpawnRefused,
    SpawnRequest,
};
use crate::features::sessions::{LaunchSpec, Sessions, StartError, StartPorts, Started};

/// What the spawner asks of the machine: its folders, its programs, its env and its hook target.
pub(crate) struct SpawnPorts {
    /// The folders of the projects the host knows.
    pub(crate) projects: Arc<dyn ProjectDirectory>,
    /// Where `claude` is.
    pub(crate) claude: Arc<dyn ClaudeLocator>,
    /// The path to `nika` an agent may run.
    pub(crate) bin: Arc<dyn AgentBin + Send + Sync>,
    /// The env an agent starts in, with the folder of `nika` first in its `PATH`.
    pub(crate) env: Arc<dyn AgentEnvBuilder>,
    /// Where the hooks of an agent go.
    pub(crate) hooks: Arc<dyn HookTargets>,
}

/// Starts the agents `agent.spawn` asks for.
pub(crate) struct AgentSpawner {
    sessions: Arc<Sessions>,
    start: StartPorts,
    world: SpawnPorts,
}

impl AgentSpawner {
    /// A spawner that records its agents in `sessions`, starts them through `start` and asks
    /// `world` for everything about the machine.
    pub(crate) const fn new(sessions: Arc<Sessions>, start: StartPorts, world: SpawnPorts) -> Self {
        Self {
            sessions,
            start,
            world,
        }
    }

    /// Starts the agent `request` names.
    ///
    /// The project comes first: an unknown key asks nothing else. A `claude`, a path to `nika`, an
    /// env or a program that is not there or not trusted is [`SpawnRefused::Unavailable`], and so
    /// is a terminal that does not start (the agent is then in the table, failed, as the start
    /// road leaves it).
    ///
    /// # Errors
    ///
    /// [`SpawnRefused`], as above, and [`SpawnRefused::NameTaken`] when a live agent of the
    /// project has the name.
    pub(crate) fn spawn(&self, request: SpawnRequest) -> Result<Started, SpawnRefused> {
        let SpawnRequest {
            project,
            name,
            model,
            brief,
        } = request;
        let root = self
            .world
            .projects
            .root(&project)
            .ok_or(SpawnRefused::UnknownProject)?;
        let claude = self
            .world
            .claude
            .locate()
            .map_err(|_| SpawnRefused::Unavailable)?;
        let paths = self
            .world
            .bin
            .paths()
            .map_err(|_| SpawnRefused::Unavailable)?;
        let env = self
            .world
            .env
            .build(&paths.path_dir)
            .map_err(|_| SpawnRefused::Unavailable)?;
        let hooks = self.world.hooks.target(&paths.nika);
        let spec = LaunchSpec::builder()
            .claude(claude)
            .cwd(root)
            .model(model)
            .brief(brief)
            .hooks(hooks)
            .env(env);
        self.sessions
            .start(&self.start, spec, project, name)
            .map_err(|error| match error {
                StartError::NameTaken => SpawnRefused::NameTaken,
                StartError::Closed | StartError::Spec(_) | StartError::Mint | StartError::Spawn => {
                    SpawnRefused::Unavailable
                }
            })
    }
}

#[cfg(test)]
mod tests;
