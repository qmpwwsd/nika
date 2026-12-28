//! Runs a program in a pseudo-terminal the host owns: a PTY on Unix, `ConPTY` on Windows.
//!
//! The host starts an agent here, reads what it prints, may write to it, changes its size, and
//! waits for it to end. The child gets exactly the environment and the working folder it is
//! given. On Windows each child is also put in a job object of its own, so that a process it
//! starts, however deep, can be traced back to it (see `PtyChild::job`), and the host puts itself
//! in a job that ends everything it started when it ends ([`host_job_kill_on_close`]). A child's
//! job ends what is in it too, when its last handle closes, which the host does once the child
//! has ended.
//!
//! On Windows `ConPTY` asks the host where the cursor is when it starts, and the child waits for the
//! answer: the reader the host gets answers it (`cursor_reply`). So the consumer of a terminal
//! reads it from the start: no deadline runs on the start of a program (Ruling T6-9), and a
//! program whose terminal is not read does not run (Windows) or cannot end (macOS).
//!
//! portable-pty cannot start a child suspended, so on Windows the child runs for a moment before
//! it is in its job. A process it starts in that moment is in the host's job and in no agent's, and
//! the peer check refuses it (a client in the host's job but in no agent's job is unresolved). A
//! child that ends in that moment gets an empty job and keeps its exit code.

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use portable_pty::{Child, MasterPty, SlavePty, native_pty_system};

pub use self::end::PtyEnder;
use self::resize::Master;
pub use self::resize::PtyResizer;
#[cfg(windows)]
use self::start::end_and_reap;
use self::start::{Ends, builder_for, ends_of, identify, refuse_unusable};
#[cfg(windows)]
use crate::procinfo::JobHandle;
use crate::procinfo::ProcStart;

#[cfg(any(windows, test))]
mod cursor_reply;
mod end;
// Linux only in a build; on the other Unixes its tests run too, over a socket pair.
#[cfg(any(target_os = "linux", all(test, unix)))]
mod linux_io;
mod resize;
mod start;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows_job;

#[cfg(windows)]
pub use self::windows_job::{host_job, host_job_kill_on_close};

/// Puts the host in a job that ends everything in it when the host ends. Only Windows has one:
/// elsewhere the host ends its agents' terminals, which hang them up, and this does nothing. A
/// child that ignores the hang-up or has detached from the terminal survives (ADR 0023 RES-9).
///
/// # Errors
///
/// Never, off Windows.
#[cfg(not(windows))]
pub fn host_job_kill_on_close() -> io::Result<()> {
    Ok(())
}

/// The size of the terminal, in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtySize {
    /// The number of lines.
    pub rows: u16,
    /// The number of columns.
    pub cols: u16,
}

impl Default for PtySize {
    /// 40 lines of 120 columns.
    fn default() -> Self {
        Self {
            rows: 40,
            cols: 120,
        }
    }
}

/// A program to run in a terminal, with everything it is told.
#[derive(Debug, Clone)]
pub struct PtyCommand {
    /// The program, as the absolute path of its file. [`spawn_pty`] refuses any other path: a bare
    /// name would be searched for in the host's `PATH` (Windows).
    pub program: PathBuf,
    /// Its arguments, each one as it is: nothing is split, quoted or expanded for it.
    pub args: Vec<OsString>,
    /// Its whole environment: the child sees these names and no other. It must not be empty:
    /// [`spawn_pty`] refuses an empty one on every OS, because Windows cannot start a program
    /// whose environment is empty (`CreateProcessW` fails with "the parameter is incorrect"). A
    /// caller gives the names the program needs, on Windows at least `SystemRoot`. On Unix the
    /// terminal library always sets `SHELL`, so a caller that wants exactly its own names gives
    /// `SHELL` too (see [`spawn_pty`]).
    pub env: Vec<(OsString, OsString)>,
    /// The folder it starts in. It must be a folder.
    pub cwd: PathBuf,
}

/// Why a program could not be started in a terminal, or waited for.
#[derive(Debug)]
pub enum PtyError {
    /// The working folder is not a folder. The terminal library would start the program in the
    /// user's home folder instead, which the host never wants.
    Cwd,
    /// The terminal could not be opened.
    Open(String),
    /// The program could not be started (its path is not absolute, it is not there, not
    /// executable, or the OS refused).
    Spawn(String),
    /// The program could not be put in its job (Windows).
    Job(io::Error),
    /// Waiting for the program failed.
    Wait(io::Error),
}

impl fmt::Display for PtyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cwd => f.write_str("the working folder is not a folder"),
            Self::Open(why) => write!(f, "could not open a terminal: {why}"),
            Self::Spawn(why) => write!(f, "could not start the program: {why}"),
            Self::Job(error) => write!(f, "could not put the program in its job: {error}"),
            Self::Wait(error) => write!(f, "could not wait for the program: {error}"),
        }
    }
}

impl std::error::Error for PtyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Job(error) | Self::Wait(error) => Some(error),
            Self::Cwd | Self::Open(_) | Self::Spawn(_) => None,
        }
    }
}

/// A program running in a terminal. Dropping it lets go of the host's ends of the terminal and
/// does not wait for the program. That hangs the program up only when nothing else holds the
/// terminal: while the reader or the writer that [`PtyChild::take_reader`] and
/// [`PtyChild::take_writer`] gave is still alive, it holds its end open, and the program is not
/// hung up until those are dropped too. Nor does the reader end while they are alive, except on
/// Linux, where dropping the child ends it. On Windows the job of the program is released with
/// it, and ends what is in it when no other handle of it is left.
pub struct PtyChild {
    child: Box<dyn Child + Send + Sync>,
    pid: u32,
    start: Option<ProcStart>,
    reader: Option<Box<dyn Read + Send>>,
    writer: Option<Box<dyn Write + Send>>,
    /// The host's end of the program's side of the terminal, kept for as long as the child. macOS
    /// drops what a program printed and nobody read when the last of its ends closes, so closing
    /// it when the program ends would lose the output of a program that ends at once. The cost is
    /// that a reader never sees the end of the terminal while this is held: it ends when the child
    /// is dropped, on every OS (`ConPTY` ends it only then too). Listed before the master so that it
    /// is dropped first.
    _slave: Box<dyn SlavePty + Send>,
    /// The terminal itself: it ends when this and the slave are dropped. A [`PtyResizer`] holds
    /// it only for as long as one of its calls runs.
    master: Arc<Master>,
    /// Told before the program is reaped, so that nothing signals its id after.
    ender: PtyEnder,
    /// Closing it ends the reader and a write that waits (Linux).
    #[cfg(target_os = "linux")]
    _closing: io::PipeWriter,
    #[cfg(windows)]
    job: Arc<JobHandle>,
}

impl fmt::Debug for PtyChild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PtyChild")
            .field("pid", &self.pid)
            .field("start", &self.start)
            .finish_non_exhaustive()
    }
}

impl PtyChild {
    /// The process id of the program.
    #[must_use]
    pub const fn pid(&self) -> u32 {
        self.pid
    }

    /// When the program started, read right after it did, so that its id and this name one
    /// process even if the OS reuses the id. `None` when the program had already ended by then:
    /// an ended process has no start to read, and such a child is no agent's root.
    /// [`PtyChild::wait`] says how it ended.
    #[must_use]
    pub const fn start(&self) -> Option<ProcStart> {
        self.start
    }

    /// What changes the size of this child's terminal, for as long as the child is held.
    #[must_use]
    pub fn resizer(&self) -> PtyResizer {
        PtyResizer::new(Arc::downgrade(&self.master))
    }

    /// What ends this program and all it started by force.
    #[must_use]
    pub fn ender(&self) -> PtyEnder {
        self.ender.clone()
    }

    /// What the program prints, once. The terminal turns line feeds into carriage return and line
    /// feed. A second call gives a reader that is at its end.
    ///
    /// What the program printed stays readable after it has ended, as long as the child is held.
    /// The reader itself ends only when the child is dropped, on every OS, so a reader thread
    /// ends by dropping the child once the program has ended and the thread has read what it
    /// needs: on macOS what is unread when the child is dropped is lost.
    ///
    /// On Linux dropping the child ends the reader even when another process holds the terminal:
    /// it gives what can be read at once, at most 256 KiB, and then its end. On macOS and Windows
    /// a process that holds the terminal may keep the reader waiting.
    ///
    /// On Windows `ConPTY` asks where the cursor is when it starts, and holds the program back
    /// until it is told. The reader answers the first such query (`ESC [ 6 n`) with `ESC [ 1 ; 1 R`
    /// on the terminal's input, once, as the output passes through it unchanged, the query
    /// included: the program does not start until the reader is read. A later query is not
    /// answered.
    pub fn take_reader(&mut self) -> Box<dyn Read + Send> {
        self.reader.take().unwrap_or_else(|| Box::new(io::empty()))
    }

    /// What goes to the program's input, once. An Enter is a carriage return. A second call gives
    /// a writer that always fails with `BrokenPipe`.
    ///
    /// A write waits while the program does not read and the terminal is full. What ends it:
    ///
    /// - Linux: dropping the child, which fails it with `BrokenPipe`. Dropping the writer sends
    ///   the program nothing.
    /// - macOS: the end of the program and of the child takes the terminal away. Dropping the
    ///   writer sends the program an end of input.
    /// - Windows: dropping the child, which closes the pseudo console. Dropping the writer does
    ///   not close the terminal's input while the reader still holds it (the reader answers
    ///   `ConPTY`'s cursor query on the same input, see [`PtyChild::take_reader`]).
    pub fn take_writer(&mut self) -> Box<dyn Write + Send> {
        self.writer.take().unwrap_or_else(|| Box::new(Taken))
    }

    /// Waits until the program has ended: its exit code, or `None` when a signal ended it (Unix).
    /// On Windows a code is the 32 bits the OS gave, as a signed number.
    ///
    /// Something must read the terminal meanwhile ([`PtyChild::take_reader`]): macOS does not let
    /// a program that has printed end until its output is read, so a wait with no reader running
    /// can wait for ever.
    ///
    /// # Errors
    ///
    /// [`PtyError::Wait`] when the OS cannot say.
    pub fn wait(&mut self) -> Result<Option<i32>, PtyError> {
        let status = self
            .ender
            .reap(self.child.as_mut())
            .map_err(PtyError::Wait)?;
        if status.signal().is_some() {
            return Ok(None);
        }
        Ok(Some(i32::from_ne_bytes(status.exit_code().to_ne_bytes())))
    }

    /// Ends the program by force (a kill signal on Unix, `TerminateProcess` on Windows), for a
    /// caller that cannot go on with it. It ends only the program, not what the program started
    /// ([`PtyChild::ender`] ends that too).
    /// The program is over once [`PtyChild::wait`] returns: until then it may be a zombie, which
    /// only a wait removes. On macOS that wait needs a running reader, or it can wait for ever.
    ///
    /// # Errors
    ///
    /// The OS's error when the signal cannot be sent (it may also be one for a program that has
    /// ended already).
    pub fn kill(&mut self) -> io::Result<()> {
        self.ender.kill(self.child.as_mut())
    }

    /// The job this program, and everything it starts, is in (Windows).
    #[cfg(windows)]
    #[must_use]
    pub fn job(&self) -> Arc<JobHandle> {
        Arc::clone(&self.job)
    }
}

/// The writer of a terminal whose writer was taken before.
struct Taken;

impl Write for Taken {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Starts `cmd` in a new terminal of `size`.
///
/// The child gets the environment of `cmd` and nothing else of the host's, and `cmd.env` must not
/// be empty (on every OS: Windows cannot start a program with an empty environment, and the same
/// call must mean the same everywhere). On Unix the child always has `SHELL`: give it, or the
/// library sets the user's login shell. On Windows the program does not run until the host reads
/// the terminal's output, because `ConPTY` waits for an answer to its cursor query, which the
/// reader of [`PtyChild::take_reader`] gives.
///
/// # Errors
///
/// [`PtyError::Spawn`] when the program's path is not absolute or the environment is empty
/// (nothing is started then) or the program cannot be started, [`PtyError::Cwd`] when the
/// working folder is not a folder, [`PtyError::Open`] when the terminal cannot be opened, and on
/// Windows [`PtyError::Job`] when the program cannot be put in its job (it is ended then).
pub fn spawn_pty(cmd: &PtyCommand, size: PtySize) -> Result<PtyChild, PtyError> {
    refuse_unusable(cmd)?;
    let pair = native_pty_system()
        .openpty(portable_pty::PtySize {
            rows: size.rows,
            cols: size.cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| PtyError::Open(e.to_string()))?;
    // Both ends are made before the program starts, so a failure here leaves no program behind.
    let master: Box<dyn MasterPty + Send> = pair.master;
    let Ends {
        reader,
        writer,
        #[cfg(target_os = "linux")]
        closing,
    } = ends_of(master.as_ref())?;

    let mut child = pair
        .slave
        .spawn_command(builder_for(cmd))
        .map_err(|e| PtyError::Spawn(e.to_string()))?;
    let (pid, start) = identify(child.as_mut())?;
    #[cfg(windows)]
    let job = match windows_job::agent_job(child.as_mut()) {
        Ok(job) => job,
        Err(error) => {
            end_and_reap(child.as_mut());
            return Err(PtyError::Job(error));
        }
    };
    #[cfg(unix)]
    let ender = PtyEnder::of_child(pid);
    #[cfg(windows)]
    let ender = PtyEnder::of_job(&job);
    Ok(PtyChild {
        ender,
        child,
        pid,
        start,
        reader: Some(reader),
        writer: Some(writer),
        _slave: pair.slave,
        master: Arc::new(Mutex::new(master)),
        #[cfg(target_os = "linux")]
        _closing: closing,
        #[cfg(windows)]
        job,
    })
}
