//! [`PortablePtySpawn`]: starts an agent's program in a terminal the host owns.
//!
//! The host does not use what the program prints: a thread reads it and drops it, because a
//! terminal that nobody reads stops the program (and on macOS keeps it from ending). A second
//! thread waits for the program and tells whoever started it. The terminal's input stays open for
//! as long as the program runs: the end of an input would be an end of the conversation to the
//! program. The terminal goes when both threads are done with it.

use std::fmt;
use std::io::{self, ErrorKind, Read};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;

use nika_kernel::ids::AgentId;
use nika_platform::pty::{PtyChild, PtyCommand, PtySize, spawn_pty};

use crate::features::sessions::domain::runtime::LaunchPlan;
use crate::features::sessions::domain::start::{OnExit, PtySpawn, SpawnError, Spawned};
#[cfg(windows)]
use crate::features::sessions::infra::peer::JobRegistry;
use crate::features::sessions::infra::peer::OsPeerIdentity;

/// Starts a thread with a name and a body, or says it cannot: `std`'s builder, or a test's own.
type Starter = Arc<dyn Fn(String, Box<dyn FnOnce() + Send>) -> io::Result<()> + Send + Sync>;

/// `std`'s thread builder, whose thread is left to run on its own.
fn std_thread(name: String, body: Box<dyn FnOnce() + Send>) -> io::Result<()> {
    thread::Builder::new().name(name).spawn(body).map(drop)
}

/// Runs programs through `nika_platform::pty`: a PTY on Unix, `ConPTY` on Windows.
pub(crate) struct PortablePtySpawn {
    /// How the reader and the waiter are started.
    start_thread: Starter,
    /// Where each agent's job is filed for the peer check (Windows).
    #[cfg(windows)]
    jobs: Arc<JobRegistry>,
}

impl fmt::Debug for PortablePtySpawn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PortablePtySpawn").finish_non_exhaustive()
    }
}

impl PortablePtySpawn {
    /// A spawner whose agents `peers` can place. On Windows each program's job goes into the
    /// registry `peers` asks, before the host knows the program's root; elsewhere the peer check
    /// walks the parents of a client, so there is nothing to file.
    pub(crate) fn new(peers: &OsPeerIdentity) -> Self {
        Self::with_starter(peers, Arc::new(std_thread))
    }

    /// [`new`](Self::new) with `start_thread` starting the threads: a test's, which cannot.
    fn with_starter(peers: &OsPeerIdentity, start_thread: Starter) -> Self {
        #[cfg(not(windows))]
        let _ = peers;
        Self {
            start_thread,
            #[cfg(windows)]
            jobs: peers.jobs(),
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
        // until its output is read. A thread that cannot start leaves a program running that a
        // dropped terminal need not end (it may ignore the hang-up) and that nobody waits for:
        // the program is killed and waited for here, before the caller hears of the error, and
        // `on_exit` is never told.
        let mut reader = child.take_reader();
        let started = (self.start_thread)(
            format!("pty-read-{}", id.as_str()),
            Box::new(move || drain(&mut reader)),
        );
        if started.is_err() {
            end_unwatched(child);
            return Err(SpawnError);
        }
        // The waiter gets the child once it runs: a thread that cannot start leaves the child here.
        let (hand_over, receive) = mpsc::channel::<PtyChild>();
        let started = (self.start_thread)(
            format!("pty-wait-{}", id.as_str()),
            Box::new(move || {
                let Ok(mut child) = receive.recv() else {
                    return;
                };
                // A wait that fails does not say how the program ended: told as no code.
                let code = child.wait().unwrap_or(None);
                on_exit(code);
                // The reader ends with the terminal, which ends with the child.
                drop(child);
            }),
        );
        if started.is_err() {
            end_unwatched(child);
            return Err(SpawnError);
        }
        // The waiter has gone already (it panicked before it asked): the child comes back.
        if let Err(mpsc::SendError(child)) = hand_over.send(child) {
            end_unwatched(child);
            return Err(SpawnError);
        }
        Ok(spawned)
    }
}

/// Ends a program that nobody will wait for, and removes it: killed, then waited for, so that it
/// is not left running or as a zombie. A program that cannot be killed or waited for is left to the
/// OS, and the caller has its error either way.
fn end_unwatched(mut child: PtyChild) {
    let _ = child.kill();
    let _ = child.wait();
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
