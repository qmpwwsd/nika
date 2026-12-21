//! [`PortablePtySpawn`]: starts an agent's program in a terminal the host owns.
//!
//! The host does not use what the program prints: a thread reads it and drops it, because a
//! terminal that nobody reads stops the program (and on macOS keeps it from ending). A second
//! thread waits for the program and tells whoever started it. The terminal's input stays open for
//! as long as the program runs: the end of an input would be an end of the conversation to the
//! program. The terminal goes when both threads are done with it.

use std::io::{ErrorKind, Read};
#[cfg(windows)]
use std::sync::Arc;
use std::thread;

use nika_kernel::ids::AgentId;
use nika_platform::pty::{PtyCommand, PtySize, spawn_pty};

use crate::features::sessions::domain::runtime::LaunchPlan;
use crate::features::sessions::domain::start::{OnExit, PtySpawn, SpawnError, Spawned};
#[cfg(windows)]
use crate::features::sessions::infra::peer::JobRegistry;
use crate::features::sessions::infra::peer::OsPeerIdentity;

/// Runs programs through `nika_platform::pty`: a PTY on Unix, `ConPTY` on Windows.
#[derive(Debug)]
pub(crate) struct PortablePtySpawn {
    /// Where each agent's job is filed for the peer check (Windows).
    #[cfg(windows)]
    jobs: Arc<JobRegistry>,
}

impl PortablePtySpawn {
    /// A spawner whose agents `peers` can place. On Windows each program's job goes into the
    /// registry `peers` asks, before the host knows the program's root; elsewhere the peer check
    /// walks the parents of a client, so there is nothing to file.
    pub(crate) fn new(peers: &OsPeerIdentity) -> Self {
        #[cfg(windows)]
        {
            Self { jobs: peers.jobs() }
        }
        #[cfg(not(windows))]
        {
            let _ = peers;
            Self {}
        }
    }
}

impl PtySpawn for PortablePtySpawn {
    fn spawn(
        &self,
        plan: &LaunchPlan,
        id: AgentId,
        on_exit: OnExit,
    ) -> Result<Spawned, SpawnError> {
        let command = PtyCommand {
            program: plan.program.clone(),
            args: plan.args.clone(),
            env: plan.env.clone(),
            cwd: plan.cwd.clone(),
        };
        let mut child = spawn_pty(&command, PtySize::default()).map_err(|_| SpawnError)?;
        // Before anything else can see the program's processes: a client in this job is the
        // agent's, and one in no agent's job is refused (Windows).
        #[cfg(windows)]
        self.jobs.insert(id.clone(), child.job());
        let spawned = Spawned {
            pid: child.pid(),
            start: child.start(),
        };

        // The reader runs before the waiter calls `wait`: macOS holds a program that has printed
        // until its output is read. A thread that cannot start drops the child, which hangs the
        // program up, and nothing is told: the caller has an error.
        let mut reader = child.take_reader();
        thread::Builder::new()
            .name(format!("pty-read-{}", id.as_str()))
            .spawn(move || drain(&mut reader))
            .map_err(|_| SpawnError)?;
        thread::Builder::new()
            .name(format!("pty-wait-{}", id.as_str()))
            .spawn(move || {
                // A wait that fails does not say how the program ended: told as no code.
                let code = child.wait().unwrap_or(None);
                on_exit(code);
                // The reader ends with the terminal, which ends with the child.
                drop(child);
            })
            .map_err(|_| SpawnError)?;
        Ok(spawned)
    }
}

/// Reads and drops what a terminal gives until it ends.
fn drain(reader: &mut dyn Read) {
    let mut sink = [0_u8; 4096];
    loop {
        match reader.read(&mut sink) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

#[cfg(test)]
mod tests;
