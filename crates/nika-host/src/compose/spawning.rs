//! The pieces a spawner of the running host is made of, and the ports of its start road.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use nika_platform::procinfo::own_exe_realpath;
use nika_platform::user::Owner;

use super::Event;
use super::exit::{exit_observer, peer_exit};
use super::hooks::Hooks;
use super::notes::lifecycle_log;
use crate::HostConfig;
#[cfg(not(feature = "test-fakes"))]
use crate::features::agents::NoClaude;
#[cfg(feature = "test-fakes")]
use crate::features::agents::SiblingFakeClaude;
use crate::features::agents::{
    AgentSpawner, ClaudeLocator, PathedEnv, RegisteredProjects, RunBinNika, SpawnPorts,
};
use crate::features::projects::Projects;
use crate::features::sessions::{
    ClaudeRuntime, OsPeerIdentity, PortablePtySpawn, RandomMinter, Sessions, StartPorts, VtScreens,
};
use crate::shared::clock::Clock;
use crate::shared::limiter::RateLimiter;
use crate::shared::log::HostLog;

/// What the spawner of a host is made of: the host's own pieces, which it lends for the moment of
/// building.
pub(super) struct Spawning<'a> {
    pub(super) config: &'a HostConfig,
    pub(super) sessions: &'a Arc<Sessions>,
    pub(super) peers: &'a OsPeerIdentity,
    pub(super) hooks: &'a Hooks,
    pub(super) limiter: &'a Arc<RateLimiter>,
    pub(super) log: &'a Arc<HostLog>,
    pub(super) clock: &'a Arc<dyn Clock>,
    pub(super) events: &'a Sender<Event>,
    pub(super) owner: &'a Owner,
    pub(super) projects: &'a Arc<Projects>,
}

impl Spawning<'_> {
    /// The spawner that records agents in the host's table, starts them in the host's terminals
    /// and, when one has ended, tells the one exit observer: the hook router, the rate limiter and
    /// what the peer check keeps for the agent.
    pub(super) fn spawner(&self) -> AgentSpawner {
        // A program whose path cannot be read has no trusted path to `nika`: every spawn is then
        // refused as unavailable, and the rest of the host serves as usual.
        let own_exe = own_exe_of(self.config);
        let claude = claude_of(&own_exe);
        let start = self.start_ports();
        let world = SpawnPorts {
            projects: Arc::new(RegisteredProjects::new(Arc::clone(self.projects))),
            claude,
            bin: Arc::new(self.run_bin(own_exe)),
            env: Arc::new(PathedEnv::of_process()),
            hooks: Arc::new(self.hooks.wiring(self.config.transport)),
        };
        AgentSpawner::new(Arc::clone(self.sessions), start, world)
    }
}

impl Spawning<'_> {
    /// The ports of the start road, with the one exit observer it tells when an agent has ended
    /// (Ruling T6-2): the hook router, then the rate limiter, then what the peer check keeps for
    /// the agent. They are made here, and not inline in [`Self::spawner`], so that a test reaches
    /// what the running host really hands the start road.
    pub(super) fn start_ports(&self) -> StartPorts {
        StartPorts {
            runtime: Arc::new(ClaudeRuntime),
            pty: Arc::new(PortablePtySpawn::new(self.peers)),
            screens: Arc::new(VtScreens),
            minter: Arc::new(RandomMinter),
            exit: exit_observer(self.hooks.exit(), self.limiter, peer_exit(self.peers)),
            log: lifecycle_log(Arc::clone(self.log), self.events.clone()),
            clock: Arc::clone(self.clock),
        }
    }

    /// The link to `nika` an agent runs. On Unix it says in the host's log how much it swept out
    /// of its folder; Windows has no folder of links.
    fn run_bin(&self, own_exe: PathBuf) -> RunBinNika {
        let bin = RunBinNika::new(self.config.paths.clone(), own_exe, self.owner.clone());
        #[cfg(unix)]
        let bin = {
            let log = Arc::clone(self.log);
            bin.with_log(Arc::new(move |event| log.write(event)))
        };
        bin
    }
}

/// The program the host takes for its own: the one a test gives, else the running one.
#[cfg(feature = "test-fakes")]
fn own_exe_of(config: &HostConfig) -> PathBuf {
    let given = config.own_exe.clone();
    given.unwrap_or_else(|| own_exe_realpath().unwrap_or_default())
}

/// The program the host takes for its own: the running one.
#[cfg(not(feature = "test-fakes"))]
fn own_exe_of(_config: &HostConfig) -> PathBuf {
    own_exe_realpath().unwrap_or_default()
}

/// The `claude` the host runs: the fake one beside the host's program.
#[cfg(feature = "test-fakes")]
fn claude_of(own_exe: &Path) -> Arc<dyn ClaudeLocator> {
    Arc::new(SiblingFakeClaude::beside(own_exe))
}

/// The `claude` the host runs: none yet, so every `agent.spawn` of a listed project is refused.
#[cfg(not(feature = "test-fakes"))]
fn claude_of(_own_exe: &Path) -> Arc<dyn ClaudeLocator> {
    Arc::new(NoClaude)
}
