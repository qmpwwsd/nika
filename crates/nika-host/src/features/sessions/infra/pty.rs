//! [`PortablePtySpawn`]: starts an agent's program in a terminal the host owns.
//!
//! A thread reads what the program prints and gives it to the agent's terminal: a terminal that
//! nobody reads stops the program (and on macOS keeps it from ending). A second thread waits for
//! the program, tells whoever started it, lets the last output through and ends the terminal. The
//! program's input stays open for as long as the program runs: the end of an input would be an
//! end of the conversation to the program.
//!
//! A process that keeps the terminal can hold the reader thread, and a waiting writer thread, after
//! the terminal's end.

use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::ids::AgentId;
use nika_platform::pty::{PtyChild, PtyCommand, PtyEnder, PtyResizer, PtySize, spawn_pty};

use crate::features::sessions::domain::runtime::LaunchPlan;
use crate::features::sessions::domain::start::{OnExit, PtySpawn, SpawnError, Spawned};
use crate::features::sessions::domain::terminal::{
    ProgramEnd, TermInput, TermIoError, TermResize, TermSize, TerminalSink,
};
#[cfg(windows)]
use crate::features::sessions::infra::peer::JobRegistry;
use crate::features::sessions::infra::peer::OsPeerIdentity;

/// How long no output means that what an ended program printed has been read.
const QUIET: Duration = Duration::from_millis(50);

/// The longest the waiter waits for that, and then for the reader to end.
const DRAIN_MAX: Duration = Duration::from_millis(500);

/// The bytes of one read.
const READ: usize = 16 * 1024;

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

    /// Starts the reader of `child`, which gives `terminal` what the program prints.
    fn start_reader(
        &self,
        id: &AgentId,
        child: &mut PtyChild,
        terminal: Arc<dyn TerminalSink>,
    ) -> io::Result<Progress> {
        let mut reader = child.take_reader();
        let (tell, read) = mpsc::sync_channel(1);
        let feeding = Arc::new(AtomicBool::new(false));
        let busy = Arc::clone(&feeding);
        (self.start_thread)(
            format!("pty-read-{}", id.as_str()),
            Box::new(move || read_all(&mut reader, &*terminal, &tell, &busy)),
        )?;
        Ok(Progress { read, feeding })
    }
}

impl PtySpawn for PortablePtySpawn {
    fn spawn(
        &self,
        plan: &LaunchPlan,
        id: AgentId,
        terminal: Arc<dyn TerminalSink>,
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
        let Ok(progress) = self.start_reader(&id, &mut child, Arc::clone(&terminal)) else {
            end_unwatched(child);
            return Err(SpawnError);
        };
        // The waiter gets the child once it runs: a thread that cannot start leaves the child here.
        let (hand_over, receive) = mpsc::channel::<PtyChild>();
        let ended = Arc::clone(&terminal);
        let started = (self.start_thread)(
            format!("pty-wait-{}", id.as_str()),
            Box::new(move || {
                if let Ok(child) = receive.recv() {
                    wait_out(child, on_exit, &progress, &*ended);
                }
            }),
        );
        if started.is_err() {
            end_unwatched(child);
            return Err(SpawnError);
        }
        // Before the child is handed over, so that the terminal is connected before it can end.
        terminal.connect(
            Box::new(PtyInput(child.take_writer())),
            Box::new(PtySizer(child.resizer())),
        );
        terminal.program(Arc::new(PtyEnd(child.ender())));
        // The waiter has gone already (it panicked before it asked): the child comes back.
        if let Err(mpsc::SendError(child)) = hand_over.send(child) {
            end_unwatched(child);
            return Err(SpawnError);
        }
        Ok(spawned)
    }
}

/// What the waiter sees of the reader.
struct Progress {
    /// A value after a read, and the end of the channel when the reader has ended.
    read: Receiver<()>,
    /// Whether the reader is giving the terminal bytes, which may wait.
    feeding: Arc<AtomicBool>,
}

impl Progress {
    /// Returns once no byte has come for [`QUIET`] and the reader holds none, or the reader has
    /// ended; after [`DRAIN_MAX`] at the latest.
    fn quiet(&self) {
        let deadline = Instant::now() + DRAIN_MAX;
        while Instant::now() < deadline {
            match self.read.recv_timeout(QUIET) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) if self.feeding.load(Ordering::SeqCst) => {}
                Err(_) => break,
            }
        }
    }

    /// Returns once the reader has ended; after [`DRAIN_MAX`] at the latest, which a process that
    /// keeps the terminal open can bring about.
    fn finished(&self) {
        let deadline = Instant::now() + DRAIN_MAX;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.read.recv_timeout(left) {
                Ok(()) if !left.is_zero() => {}
                _ => break,
            }
        }
    }
}

/// Ends the terminal when it is dropped, which a panic does too.
struct EndOnDrop<'a>(&'a dyn TerminalSink);

impl Drop for EndOnDrop<'_> {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// The waiter: waits for the program, tells `on_exit` at once, and then ends the terminal with
/// all the output. A panic on the way ends the terminal too.
fn wait_out(child: PtyChild, on_exit: OnExit, progress: &Progress, terminal: &dyn TerminalSink) {
    // Declared before the child, so dropped after it, also when this unwinds.
    let _end = EndOnDrop(terminal);
    let mut child = child;
    // A wait that fails does not say how the program ended: told as no code.
    let code = child.wait().unwrap_or(None);
    on_exit(code);
    // Lets the reader take what is left before the terminal is dropped, which may lose it.
    progress.quiet();
    // The reader ends with the terminal, which ends with the child, and so does a write that waits.
    drop(child);
    progress.finished();
}

/// Ends a program that nobody will wait for, and removes it: killed, then waited for, so that it
/// is not left running or as a zombie. A program that cannot be killed or waited for is left to the
/// OS, and the caller has its error either way.
fn end_unwatched(mut child: PtyChild) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Gives `terminal` what `reader` reads until it ends, and tells `tell` after each read.
fn read_all(
    reader: &mut dyn Read,
    terminal: &dyn TerminalSink,
    tell: &SyncSender<()>,
    feeding: &AtomicBool,
) {
    let mut chunk = vec![0_u8; READ];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => {
                feeding.store(true, Ordering::SeqCst);
                if let Some(bytes) = chunk.get(..count) {
                    terminal.feed(bytes);
                }
                feeding.store(false, Ordering::SeqCst);
                // A full channel holds a value that the waiter has not taken: that is enough.
                let _ = tell.try_send(());
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

/// What a failed write means: only one that would wait leaves the program there to read later.
fn write_error(error: &io::Error) -> TermIoError {
    match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => TermIoError::Full,
        _ => TermIoError::Closed,
    }
}

/// What a refused size means: `NotFound` is a terminal that is gone, and anything else is the
/// system refusing this size, which ends nothing.
fn resize_error(error: &io::Error) -> TermIoError {
    match error.kind() {
        ErrorKind::NotFound => TermIoError::Closed,
        _ => TermIoError::Full,
    }
}

/// The input of a program in a terminal.
struct PtyInput(Box<dyn Write + Send>);

impl TermInput for PtyInput {
    fn write(&mut self, bytes: &[u8]) -> Result<(), TermIoError> {
        let written = self.0.write_all(bytes).and_then(|()| self.0.flush());
        written.map_err(|error| write_error(&error))
    }
}

/// What ends a program by force: its process group, or its job on Windows.
struct PtyEnd(PtyEnder);

impl ProgramEnd for PtyEnd {
    fn end(&self) -> Result<(), TermIoError> {
        self.0.end().map_err(|_| TermIoError::Closed)
    }
}

/// The size of a program's terminal.
struct PtySizer(PtyResizer);

impl TermResize for PtySizer {
    fn resize(&mut self, size: TermSize) -> Result<(), TermIoError> {
        let size = PtySize {
            rows: size.rows(),
            cols: size.cols(),
        };
        self.0.resize(size).map_err(|error| resize_error(&error))
    }
}

#[cfg(test)]
mod tests;
