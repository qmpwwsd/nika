//! [`OsPeerIdentity`]: what the OS says about the process on the other end of a connection.
//!
//! On Unix it reads the process and walks up its parents to an agent's process or to the top of
//! the tree. On Windows it asks which agent's job holds the process, and, when none does, whether
//! the host's own job does: such a process is not the user's. What cannot be read leaves the facts
//! short, and the rule refuses them.

#[cfg(any(unix, test))]
use std::cell::Cell;
#[cfg(windows)]
use std::collections::HashMap;
#[cfg(windows)]
use std::sync::{Arc, Mutex, PoisonError};

#[cfg(windows)]
use nika_kernel::ids::AgentId;
use nika_kernel::proc::ProcStart;
use nika_platform::procinfo;
use nika_platform::procinfo::ProcError;
#[cfg(windows)]
use nika_platform::procinfo::{JobHandle, ProcessHandle};

use crate::features::sessions::domain::identity::{
    AcceptedView, AgentRoot, ChainResult, PeerFacts, PeerIdentity,
};
#[cfg(any(unix, test))]
use crate::features::sessions::domain::identity::{HostProcess, walk_chain};
#[cfg(windows)]
use crate::features::sessions::domain::runtime::ExitObserver;

/// Reads the facts from the OS of this machine.
///
/// `default()` knows no host: it reads a client as the OS says, for the tests of the adapter and
/// for a server that starts no agent. The running host's adapter is marked with
/// `for_host` (Unix only, so no link) or given the host's job (Windows).
#[derive(Debug, Default)]
pub(crate) struct OsPeerIdentity {
    /// The host's own process, once marked: a chain that reaches it without meeting an agent is
    /// unresolved.
    #[cfg(unix)]
    host: Option<HostProcess>,
    /// The jobs the agents run in.
    #[cfg(windows)]
    jobs: Arc<JobRegistry>,
}

#[cfg(unix)]
impl OsPeerIdentity {
    /// This adapter, for the host that runs in this process: a client whose process tree reaches
    /// this process without meeting an agent is not the user's, and is unresolved. The start of
    /// this process that cannot be read leaves the id to name it.
    pub(crate) fn for_host() -> Self {
        let pid = std::process::id();
        Self {
            host: Some(HostProcess {
                pid,
                start: procinfo::start_time(pid).ok(),
            }),
        }
    }
}

#[cfg(windows)]
impl OsPeerIdentity {
    /// The registry this adapter asks, for whoever starts the agents to fill.
    pub(crate) fn jobs(&self) -> Arc<JobRegistry> {
        Arc::clone(&self.jobs)
    }
}

impl PeerIdentity for OsPeerIdentity {
    fn facts(&self, accepted: &AcceptedView, roots: &[AgentRoot]) -> PeerFacts {
        let pid = accepted.pid;
        #[cfg(unix)]
        let (start, chain) =
            peer_chain(pid, &procinfo::parent_and_start, roots, self.host.as_ref());
        // Whoever serves the connection keeps `Accepted::pin` while it is open: Windows then gives
        // this id to no other process, so it can be opened again here.
        #[cfg(windows)]
        let (start, chain) = job_facts(
            || self.jobs.chain_of(pid, roots),
            || procinfo::start_time(pid),
        );
        // The walk reads by id. It counts only for the process the accept pinned.
        let (start, chain) = if accepted.start.is_some() && start == accepted.start {
            (start, chain)
        } else {
            (None, ChainResult::Unresolved)
        };
        PeerFacts {
            pid,
            alive: start.is_some(),
            start,
            accepted_at: accepted.at,
            chain,
            outside_claude: false,
            exe: start.and_then(|_| accepted.exe.clone()),
        }
    }
}

/// The start of the process `pid`, and where the walk up its parents ends. `read` gives a
/// process's parent and its own start from one look at it, and each process is read once, so an
/// id and a start always name the same process.
///
/// A client that cannot be read has no start, and its tree is unresolved. So is the tree of a
/// client that reaches the `host` without meeting an agent (see [`walk_chain`]).
#[cfg(any(unix, test))]
fn peer_chain(
    pid: u32,
    read: &dyn Fn(u32) -> Result<(u32, ProcStart), ProcError>,
    roots: &[AgentRoot],
    host: Option<&HostProcess>,
) -> (Option<ProcStart>, ChainResult) {
    let Ok((parent, start)) = read(pid) else {
        return (None, ChainResult::Unresolved);
    };
    let parent_of = parents_of(pid, parent, read);
    (Some(start), walk_chain(pid, start, &parent_of, roots, host))
}

/// The parents [`walk_chain`] asks for as it goes up from the client `pid`, whose parent is
/// `parent`. Each answer comes from the one read of the parent. Only the process the walk has
/// reached can be asked about, so the parent of any other is an error.
#[cfg(any(unix, test))]
fn parents_of(
    pid: u32,
    parent: u32,
    read: &dyn Fn(u32) -> Result<(u32, ProcStart), ProcError>,
) -> impl Fn(u32) -> Result<(u32, ProcStart), ()> + '_ {
    // The process the walk asks about next, and its parent, known from that process's own read.
    let reached = Cell::new((pid, parent));
    move |child: u32| {
        let (known, parent) = reached.get();
        if child != known {
            return Err(());
        }
        // pid 1 and 0 are the top of the tree, where the walk ends: they are not read.
        if parent <= 1 {
            return Ok((parent, ProcStart(0)));
        }
        let (grandparent, start) = read(parent).map_err(|_| ())?;
        reached.set((parent, grandparent));
        Ok((parent, start))
    }
}

/// The start of a client and the agent whose job holds it, on Windows.
///
/// The jobs are asked first and the client is read last. A process that exits between the two may
/// be in no job any more, which would name it the user's; read last, it is found gone, and so it
/// is never alive and outside every job.
#[cfg(any(windows, test))]
fn job_facts(
    ask_jobs: impl FnOnce() -> ChainResult,
    read_start: impl FnOnce() -> Result<ProcStart, ProcError>,
) -> (Option<ProcStart>, ChainResult) {
    let chain = ask_jobs();
    match read_start() {
        Ok(start) => (Some(start), chain),
        Err(_) => (None, ChainResult::Unresolved),
    }
}

/// Which agent's job holds a client. `holds` says whether the job of a root's agent does, `None`
/// when it cannot tell (the job is not known, or the OS does not answer). An agent that cannot be
/// asked, and a client in the jobs of two agents, leave it unresolved: either could be the
/// client's.
#[cfg(any(windows, test))]
fn job_chain(roots: &[AgentRoot], holds: &dyn Fn(&AgentRoot) -> Option<bool>) -> ChainResult {
    let mut chain = ChainResult::Root;
    for root in roots {
        match holds(root) {
            Some(false) => {}
            Some(true) if chain == ChainResult::Root => {
                chain = ChainResult::Agent(root.id.clone());
            }
            Some(true) | None => return ChainResult::Unresolved,
        }
    }
    chain
}

/// What the host's own job says about a client. The host puts itself in a job that holds every
/// process it starts, so a client it holds and no agent's job holds is a process of an agent that
/// started before the agent's job held it (the PTY adapter cannot start one suspended), not the
/// user's.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostJob {
    /// The host has no job it knows of: a host that did not start itself in one, as in a test.
    NoJob,
    /// The host's job holds the client.
    Holds,
    /// The host's job does not hold the client.
    DoesNotHold,
    /// The host's job could not be asked.
    Unknown,
}

/// What a client is once the host's job is asked, after the agents' jobs gave `chain`. Only a
/// client no agent's job holds ([`ChainResult::Root`]) is asked about: an agent's job is inside
/// the host's, so the host's job holds an agent's client too, and what the agents' jobs resolved
/// stays. A client the host's job holds, or cannot be asked about, is [`ChainResult::Unresolved`],
/// which the rule refuses.
#[cfg(any(windows, test))]
fn with_host_job(chain: ChainResult, host_job: impl FnOnce() -> HostJob) -> ChainResult {
    if chain != ChainResult::Root {
        return chain;
    }
    match host_job() {
        HostJob::NoJob | HostJob::DoesNotHold => ChainResult::Root,
        HostJob::Holds | HostJob::Unknown => ChainResult::Unresolved,
    }
}

/// The job each agent runs in, and the host's own. Whoever starts an agent puts its job here
/// before the host knows the agent's root (the PTY adapter does): a root with no job here leaves
/// every client unresolved.
#[cfg(windows)]
#[derive(Debug, Default)]
pub(crate) struct JobRegistry {
    agents: Mutex<HashMap<AgentId, Arc<JobHandle>>>,
    host: Mutex<Option<Arc<JobHandle>>>,
}

#[cfg(windows)]
impl JobRegistry {
    /// Records the job `agent` runs in.
    pub(crate) fn insert(&self, agent: AgentId, job: Arc<JobHandle>) {
        self.agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(agent, job);
    }

    /// Records the job the host runs in. With none, no client is taken for a process of the host's
    /// job.
    pub(crate) fn set_host_job(&self, job: Arc<JobHandle>) {
        *self.host.lock().unwrap_or_else(PoisonError::into_inner) = Some(job);
    }

    /// Lets go of the job of `agent`, which has ended or never started. When the registry held the
    /// last handle, the job closes and, as it kills on close, so does whatever still runs in it.
    fn remove(&self, agent: &AgentId) {
        // The lock is let go before the handle is: closing a job can take the OS a moment.
        let job = self
            .agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(agent);
        drop(job);
    }

    /// Which agent's job holds the process `pid`, and whether the host's job does when no agent's.
    fn chain_of(&self, pid: u32, roots: &[AgentRoot]) -> ChainResult {
        let Ok(process) = ProcessHandle::open(pid) else {
            return ChainResult::Unresolved;
        };
        let chain = {
            let jobs = self.agents.lock().unwrap_or_else(PoisonError::into_inner);
            job_chain(roots, &|root| jobs.get(&root.id)?.contains(&process).ok())
        };
        with_host_job(chain, || self.host_job_says(&process))
    }

    /// Whether the host's job holds `process`.
    fn host_job_says(&self, process: &ProcessHandle) -> HostJob {
        let host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        match host.as_ref().map(|job| job.contains(process)) {
            None => HostJob::NoJob,
            Some(Ok(true)) => HostJob::Holds,
            Some(Ok(false)) => HostJob::DoesNotHold,
            Some(Err(_)) => HostJob::Unknown,
        }
    }
}

/// The host tells the registry when an agent has ended or could not be started, so that it keeps
/// the job of no agent that is over (Ruling T6-2: the host's one exit observer calls it).
#[cfg(windows)]
impl ExitObserver for JobRegistry {
    fn exited(&self, id: &AgentId) {
        self.remove(id);
    }
}

#[cfg(test)]
mod tests;
