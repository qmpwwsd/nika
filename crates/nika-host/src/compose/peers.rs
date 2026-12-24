use std::env::consts::EXE_SUFFIX;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nika_platform::procinfo::own_exe_realpath;
#[cfg(windows)]
use nika_platform::pty::host_job;

use crate::HostError;
use crate::features::host::HardeningError;
use crate::features::sessions::{Identity, NoAgents, OsPeerIdentity, PeerIdentity, Sessions};
use crate::shared::caller::ChainResult;
use crate::shared::server::AppCheck;

/// What reads this machine's processes to tell who a client is, for a server that starts no agent
/// (`serve`): it knows no host, so a client in this process reads as the OS says. Windows uses the
/// host's job when there is one.
pub(super) fn os_peers() -> Arc<OsPeerIdentity> {
    let peers = OsPeerIdentity::default();
    // On Windows the host's job holds every process of the host, so a client that is in it and in
    // no agent's job is not the user's.
    #[cfg(windows)]
    if let Some(job) = host_job() {
        peers.jobs().set_host_job(job);
    }
    Arc::new(peers)
}

/// What reads this machine's processes for the running host, which starts agents: a client whose
/// process tree reaches the host's own process without meeting an agent is unresolved on every OS
/// (Unix reads the tree, Windows asks the host's job). Unix has nothing here that can fail, so it
/// answers with the adapter itself; Windows can, and has its own `host_peers`.
#[cfg(unix)]
pub(super) fn host_peers() -> Arc<OsPeerIdentity> {
    Arc::new(OsPeerIdentity::for_host())
}

/// What reads this machine's processes for the running host, which starts agents: a client whose
/// process tree reaches the host's own process without meeting an agent is unresolved on every OS
/// (Unix reads the tree, Windows asks the host's job). The host's job must exist by now
/// (`claim_place` makes it): without it every client of the host's own processes would read as the
/// user's, so a host without one stops as a hardening failure.
#[cfg(windows)]
pub(super) fn host_peers() -> Result<Arc<OsPeerIdentity>, HostError> {
    let peers = OsPeerIdentity::default();
    peers.jobs().set_host_job(require_host_job(host_job())?);
    Ok(Arc::new(peers))
}

/// The host's job, or the hardening failure of a host that has none (fail closed: no job would
/// leave a client in an agent's stray process taken for the user).
#[cfg(any(windows, test))]
pub(super) fn require_host_job<T>(job: Option<T>) -> Result<T, HostError> {
    job.ok_or_else(|| host_job_failure(&io::Error::from(io::ErrorKind::NotFound)))
}

/// The `identity` stage of a host that starts agents: it reads this machine's processes through
/// `peers`, knows the agents of `sessions`, and takes their live processes as the roots under which
/// a client counts as an agent's. `app_exe` is the desktop app.
pub(super) fn agent_identity(
    peers: &Arc<OsPeerIdentity>,
    sessions: &Arc<Sessions>,
    app_exe: Option<PathBuf>,
) -> Identity {
    identity_over(Arc::clone(peers) as _, sessions, app_exe)
}

/// [`agent_identity`] over any reader of processes: what a test of the wiring puts in place of the
/// OS, so that it fails when the stage is built with no agents or with no roots.
pub(super) fn identity_over(
    peers: Arc<dyn PeerIdentity>,
    sessions: &Arc<Sessions>,
    app_exe: Option<PathBuf>,
) -> Identity {
    let table = Arc::clone(sessions);
    Identity::new(
        peers,
        Arc::clone(sessions) as _,
        Arc::new(move || table.roots()),
        app_exe,
    )
}

/// The `identity` stage of a server that starts no agent (`serve`, and the tests of the stages):
/// it reads this machine's processes, and there is no agent to know and no root process. `app_exe`
/// is the desktop app.
pub(super) fn os_identity(app_exe: Option<PathBuf>) -> Identity {
    Identity::new(os_peers(), Arc::new(NoAgents), Arc::new(Vec::new), app_exe)
}

/// Why the host stops when it cannot put itself in its job: the job is part of what keeps its
/// agents' processes apart from the user's, so it is reported as a hardening failure, which
/// leaves the host nothing claimed or bound, with the kind and the number the OS gave.
pub(super) fn host_job_failure(error: &io::Error) -> HostError {
    HostError::Hardening(HardeningError {
        kind: error.kind(),
        code: error.raw_os_error(),
    })
}

/// Whether a client runs `app_exe`, which is what gives it one of the app's slots. It is judged
/// by the facts read at the accept, from the process pinned there: the client has to be alive,
/// outside every agent's tree, and started no later than the accept, as `hello` asks of the app
/// too. With no app, no client runs it.
pub(super) fn app_peers(app_exe: Option<PathBuf>) -> AppCheck {
    Arc::new(move |facts| {
        facts.alive
            && facts.chain == ChainResult::Root
            && facts.start.is_some_and(|start| start <= facts.accepted_at)
            && app_exe.is_some()
            && facts.exe == app_exe
    })
}

/// What [`crate::default_app_exe`] gives.
pub(crate) fn default_app_exe() -> Option<PathBuf> {
    resolved_app(&own_exe_realpath().ok()?)
}

/// Where the desktop app is installed for a host that runs the program `host_exe`: next to it.
pub(super) fn app_beside(host_exe: &Path) -> PathBuf {
    host_exe.with_file_name(format!("nika-app{EXE_SUFFIX}"))
}

/// The real path of the app next to `host_exe`, resolved as the host's own path is, so it compares
/// equal with the program the OS names for a client. `None` when it does not resolve.
pub(super) fn resolved_app(host_exe: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(app_beside(host_exe)).ok()
}
