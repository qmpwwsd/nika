//! Runs a program in a pseudo-terminal the host owns: a PTY on Unix, `ConPTY` on Windows.
//!
//! The host starts an agent here, reads what it prints, may write to it, and waits for it to
//! end. The child gets exactly the environment and the working folder it is given. On Windows
//! each child is also put in a job object of its own, so that a process it starts, however deep,
//! can be traced back to it (see `PtyChild::job`), and the host puts itself in a job that ends
//! everything it started when it ends ([`host_job_kill_on_close`]). A child's job ends what is in
//! it too, when its last handle closes, which the host does once the child has ended.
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
#[cfg(windows)]
use std::sync::{Arc, Mutex};

use portable_pty::{Child, CommandBuilder, MasterPty, SlavePty, native_pty_system};

#[cfg(windows)]
use self::cursor_reply::{CursorReply, SharedWriter};
#[cfg(windows)]
use crate::procinfo::JobHandle;
use crate::procinfo::{self, ProcError, ProcStart};

#[cfg(any(windows, test))]
mod cursor_reply;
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
/// hung up (nor does the reader end) until those are dropped too. On Windows the job of the
/// program is released with it, and ends what is in it when no other handle of it is left.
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
    /// The terminal itself: it ends when this and the slave are dropped.
    _master: Box<dyn MasterPty + Send>,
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

    /// What the program prints, once. The terminal turns line feeds into carriage return and line
    /// feed. A second call gives a reader that is at its end.
    ///
    /// What the program printed stays readable after it has ended, as long as the child is held.
    /// The reader itself ends only when the child is dropped, on every OS, so a reader thread
    /// ends by dropping the child once the program has ended and the thread has read what it
    /// needs: on macOS what is unread when the child is dropped is lost.
    ///
    /// On Windows `ConPTY` asks where the cursor is when it starts, and holds the program back
    /// until it is told. The reader answers the first such query (`ESC [ 6 n`) with `ESC [ 1 ; 1 R`
    /// on the terminal's input, once, as the output passes through it unchanged, the query
    /// included: the program does not start until the reader is read. A later query is not
    /// answered.
    pub fn take_reader(&mut self) -> Box<dyn Read + Send> {
        self.reader.take().unwrap_or_else(|| Box::new(io::empty()))
    }

    /// What goes to the program's input, once. An Enter is a carriage return. Dropping the writer
    /// sends the program an end of input on Unix; on Windows it does not close the terminal's
    /// input while the reader still holds it (the reader answers `ConPTY`'s cursor query on the
    /// same input, see [`PtyChild::take_reader`]). A second call gives a writer that always fails
    /// with `BrokenPipe`.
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
        let status = self.child.wait().map_err(PtyError::Wait)?;
        if status.signal().is_some() {
            return Ok(None);
        }
        Ok(Some(i32::from_ne_bytes(status.exit_code().to_ne_bytes())))
    }

    /// Ends the program by force (a kill signal on Unix, `TerminateProcess` on Windows), for a
    /// caller that cannot go on with it. The program is over once [`PtyChild::wait`] returns: until
    /// then it may be a zombie, which only a wait removes.
    ///
    /// # Errors
    ///
    /// The OS's error when the signal cannot be sent (it may also be one for a program that has
    /// ended already).
    pub fn kill(&mut self) -> io::Result<()> {
        self.child.kill()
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
    // Both ends are taken before the program starts, so a failure here leaves no program behind.
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| PtyError::Open(e.to_string()))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| PtyError::Open(e.to_string()))?;
    #[cfg(windows)]
    let (reader, writer) = share_input(reader, writer);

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
    Ok(PtyChild {
        child,
        pid,
        start,
        reader: Some(reader),
        writer: Some(writer),
        _slave: pair.slave,
        _master: pair.master,
        #[cfg(windows)]
        job,
    })
}

/// Why `cmd` is refused before anything is made, let alone started: its program is not an absolute
/// path, its working folder is not a folder, or its environment is empty.
fn refuse_unusable(cmd: &PtyCommand) -> Result<(), PtyError> {
    if !cmd.program.is_absolute() {
        return Err(PtyError::Spawn(format!(
            "the program must be given as an absolute path: {}",
            cmd.program.display()
        )));
    }
    if !cmd.cwd.is_dir() {
        return Err(PtyError::Cwd);
    }
    if cmd.env.is_empty() {
        return Err(PtyError::Spawn(
            "the environment must not be empty: give the program the names it needs (on Windows, SystemRoot)"
                .to_owned(),
        ));
    }
    Ok(())
}

/// `ConPTY` asks where the cursor is and waits for the answer on the terminal's input: the reader
/// answers, so the reader and the host's writer share the one input (Windows).
#[cfg(windows)]
fn share_input(
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
) -> (Box<dyn Read + Send>, Box<dyn Write + Send>) {
    let shared = Arc::new(Mutex::new(writer));
    (
        Box::new(CursorReply::new(reader, Arc::clone(&shared))),
        Box::new(SharedWriter::new(shared)),
    )
}

/// What the terminal library starts: the program, its arguments, nothing of the host's environment
/// but what `cmd` gives, and the folder.
fn builder_for(cmd: &PtyCommand) -> CommandBuilder {
    let mut builder = CommandBuilder::new(&cmd.program);
    builder.args(&cmd.args);
    builder.env_clear();
    for (name, value) in &cmd.env {
        builder.env(name, value);
    }
    builder.cwd(&cmd.cwd);
    builder
}

/// The id and the start of a child just started. While `child` is held, an unreaped child keeps
/// its id (Unix) and its handle keeps it (Windows), so the start read here belongs to the child.
/// A child that cannot be identified is ended and reaped: dropped alone it would stay a zombie
/// (Unix) until the host ends.
fn identify(child: &mut (dyn Child + Send + Sync)) -> Result<(u32, Option<ProcStart>), PtyError> {
    let Some(pid) = child.process_id() else {
        end_and_reap(child);
        return Err(PtyError::Spawn("the program has no process id".to_owned()));
    };
    match start_of(procinfo::start_time(pid)) {
        Ok(start) => Ok((pid, start)),
        Err(error) => {
            end_and_reap(child);
            Err(PtyError::Spawn(format!(
                "the start of the program could not be read: {error}"
            )))
        }
    }
}

/// Ends a child that is not going to be used, and waits for it, so that no zombie is left. Both
/// are best effort: a child that has ended already refuses the first, and nothing is left to do
/// when the second fails.
fn end_and_reap(child: &mut (dyn Child + Send + Sync)) {
    let _ = child.kill();
    let _ = child.wait();
}

/// The start of a process just started, as [`PtyChild::start`] has it: a process that is gone is
/// not an error, it ended before it could be read, and it has no start. Any other failure on a
/// process this host started is one.
fn start_of(read: Result<ProcStart, ProcError>) -> Result<Option<ProcStart>, ProcError> {
    match read {
        Ok(start) => Ok(Some(start)),
        Err(ProcError::Gone) => Ok(None),
        Err(other) => Err(other),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use portable_pty::{ChildKiller, ExitStatus};

    use super::*;

    /// What was done to a [`Idless`], in order.
    type Calls = Arc<Mutex<Vec<&'static str>>>;

    /// A signal sender that does nothing.
    #[derive(Debug)]
    struct NoKiller;

    impl ChildKiller for NoKiller {
        fn kill(&mut self) -> io::Result<()> {
            Ok(())
        }

        fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
            Box::new(Self)
        }
    }

    /// A child that has no process id and keeps what it is asked to do.
    #[derive(Debug)]
    struct Idless(Calls);

    impl ChildKiller for Idless {
        fn kill(&mut self) -> io::Result<()> {
            self.0.lock().unwrap().push("kill");
            Ok(())
        }

        fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
            Box::new(NoKiller)
        }
    }

    impl Child for Idless {
        fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            Ok(None)
        }

        fn wait(&mut self) -> io::Result<ExitStatus> {
            self.0.lock().unwrap().push("wait");
            Ok(ExitStatus::with_exit_code(0))
        }

        fn process_id(&self) -> Option<u32> {
            None
        }

        #[cfg(windows)]
        fn as_raw_handle(&self) -> Option<std::os::windows::io::RawHandle> {
            None
        }
    }

    #[test]
    fn neg_a_child_that_cannot_be_identified_is_killed_and_then_waited_for() {
        let calls = Calls::default();

        let refused = identify(&mut Idless(Arc::clone(&calls)));

        assert!(matches!(refused, Err(PtyError::Spawn(_))), "{refused:?}");
        // Killed alone it would stay a zombie until the host ends: it is reaped.
        assert_eq!(*calls.lock().unwrap(), ["kill", "wait"]);
    }

    #[test]
    fn pos_a_child_that_ended_before_its_start_was_read_has_no_start() {
        assert_eq!(start_of(Err(ProcError::Gone)), Ok(None));
        assert_eq!(start_of(Ok(ProcStart(7))), Ok(Some(ProcStart(7))));
    }

    #[test]
    fn neg_an_unreadable_start_of_a_running_child_is_an_error() {
        assert_eq!(start_of(Err(ProcError::Denied)), Err(ProcError::Denied));
        assert_eq!(
            start_of(Err(ProcError::Unreadable)),
            Err(ProcError::Unreadable)
        );
    }

    #[test]
    fn pos_the_default_size_is_40_by_120() {
        let size = PtySize::default();
        assert_eq!((size.rows, size.cols), (40, 120));
    }
}
