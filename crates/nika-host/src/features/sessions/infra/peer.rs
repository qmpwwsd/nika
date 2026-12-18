//! [`OsPeerIdentity`]: what the OS says about the process on the other end of a connection.
//!
//! On Unix it reads the process and walks up its parents to an agent's process or to the top of
//! the tree. On Windows it asks which agent's job holds the process. What cannot be read leaves
//! the facts short, and the rule refuses them.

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

#[cfg(any(unix, test))]
use crate::features::sessions::domain::identity::walk_chain;
use crate::features::sessions::domain::identity::{
    AcceptedView, AgentRoot, ChainResult, PeerFacts, PeerIdentity,
};

/// Reads the facts from the OS of this machine.
#[derive(Debug, Default)]
pub(crate) struct OsPeerIdentity {
    /// The jobs the agents run in.
    #[cfg(windows)]
    jobs: Arc<JobRegistry>,
}

#[cfg(windows)]
impl OsPeerIdentity {
    /// The registry this adapter asks, for whoever starts the agents to fill.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "E1.4 starts the agents and fills the registry; until then only tests do"
        )
    )]
    pub(crate) fn jobs(&self) -> Arc<JobRegistry> {
        Arc::clone(&self.jobs)
    }
}

impl PeerIdentity for OsPeerIdentity {
    fn facts(&self, accepted: &AcceptedView, roots: &[AgentRoot]) -> PeerFacts {
        let pid = accepted.pid;
        #[cfg(unix)]
        let (start, chain) = peer_chain(pid, &procinfo::parent_and_start, roots);
        // Whoever serves the connection must keep `Accepted::process` while it is open: Windows
        // then gives this id to no other process, so it can be opened again here.
        #[cfg(windows)]
        let (start, chain) = job_facts(
            || self.jobs.chain_of(pid, roots),
            || procinfo::start_time(pid),
        );
        PeerFacts {
            pid,
            alive: start.is_some(),
            start,
            accepted_at: accepted.at,
            chain,
            outside_claude: false,
            exe: start.and_then(|_| procinfo::executable(pid).ok()),
        }
    }
}

/// The start of the process `pid`, and where the walk up its parents ends. `read` gives a
/// process's parent and its own start from one look at it, and each process is read once, so an
/// id and a start always name the same process.
///
/// A client that cannot be read has no start, and its tree is unresolved.
#[cfg(any(unix, test))]
fn peer_chain(
    pid: u32,
    read: &dyn Fn(u32) -> Result<(u32, ProcStart), ProcError>,
    roots: &[AgentRoot],
) -> (Option<ProcStart>, ChainResult) {
    let Ok((parent, start)) = read(pid) else {
        return (None, ChainResult::Unresolved);
    };
    let parent_of = parents_of(pid, parent, read);
    (Some(start), walk_chain(pid, start, &parent_of, roots))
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

/// The job each agent runs in. Whoever starts an agent puts its job here before the host knows
/// the agent's root (E1.4's PTY adapter): a root with no job here leaves every client
/// unresolved.
#[cfg(windows)]
#[derive(Debug, Default)]
pub(crate) struct JobRegistry(Mutex<HashMap<AgentId, Arc<JobHandle>>>);

#[cfg(windows)]
impl JobRegistry {
    /// Records the job `agent` runs in.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "E1.4 records each agent it starts; until then only tests do"
        )
    )]
    pub(crate) fn insert(&self, agent: AgentId, job: Arc<JobHandle>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(agent, job);
    }

    /// Which agent's job holds the process `pid`.
    fn chain_of(&self, pid: u32, roots: &[AgentRoot]) -> ChainResult {
        let Ok(process) = ProcessHandle::open(pid) else {
            return ChainResult::Unresolved;
        };
        let jobs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        job_chain(roots, &|root| jobs.get(&root.id)?.contains(&process).ok())
    }
}

#[cfg(test)]
mod tests;
