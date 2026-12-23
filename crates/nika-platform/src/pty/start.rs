//! The steps of [`spawn_pty`](super::spawn_pty): what is refused, the terminal's two ends, what
//! is started and how the child is identified.

use std::io::{Read, Write};
#[cfg(target_os = "linux")]
use std::os::fd::BorrowedFd;
#[cfg(windows)]
use std::sync::{Arc, Mutex};

use portable_pty::{Child, CommandBuilder, MasterPty};

#[cfg(windows)]
use super::cursor_reply::{CursorReply, SharedWriter};
#[cfg(target_os = "linux")]
use super::linux_io;
use super::{PtyCommand, PtyError};
use crate::procinfo::{self, ProcError, ProcStart};

/// The host's ends of a terminal.
pub(super) struct Ends {
    pub(super) reader: Box<dyn Read + Send>,
    pub(super) writer: Box<dyn Write + Send>,
    /// Closing it, which dropping the child does, ends the reader and a write that waits.
    #[cfg(target_os = "linux")]
    pub(super) closing: std::io::PipeWriter,
}

/// The ends of `master` (Linux): the host's own, not the library's, which end with the child and
/// send nothing when they are dropped. The library's are never made: its writer sends an end of
/// input when it is dropped.
#[cfg(target_os = "linux")]
#[allow(unsafe_code, reason = "the library gives its descriptor as a number")]
pub(super) fn ends_of(master: &dyn MasterPty) -> Result<Ends, PtyError> {
    let Some(raw) = master.as_raw_fd() else {
        return Err(PtyError::Open("the terminal has no descriptor".to_owned()));
    };
    // SAFETY: the descriptor is the master's, which stays open while `master` is borrowed, and
    // the borrow made here does not outlive this call.
    let fd = unsafe { BorrowedFd::borrow_raw(raw) };
    let (reader, writer, closing) =
        linux_io::ends(fd).map_err(|e| PtyError::Open(e.to_string()))?;
    Ok(Ends {
        reader: Box::new(reader),
        writer: Box::new(writer),
        closing,
    })
}

/// The ends of `master`, as the library makes them.
#[cfg(not(target_os = "linux"))]
pub(super) fn ends_of(master: &dyn MasterPty) -> Result<Ends, PtyError> {
    let reader = master
        .try_clone_reader()
        .map_err(|e| PtyError::Open(e.to_string()))?;
    let writer = master
        .take_writer()
        .map_err(|e| PtyError::Open(e.to_string()))?;
    #[cfg(windows)]
    let (reader, writer) = share_input(reader, writer);
    Ok(Ends { reader, writer })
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

/// Why `cmd` is refused before anything is made, let alone started: its program is not an absolute
/// path, its working folder is not a folder, or its environment is empty.
pub(super) fn refuse_unusable(cmd: &PtyCommand) -> Result<(), PtyError> {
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

/// What the terminal library starts: the program, its arguments, nothing of the host's environment
/// but what `cmd` gives, and the folder.
pub(super) fn builder_for(cmd: &PtyCommand) -> CommandBuilder {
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
pub(super) fn identify(
    child: &mut (dyn Child + Send + Sync),
) -> Result<(u32, Option<ProcStart>), PtyError> {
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
pub(super) fn end_and_reap(child: &mut (dyn Child + Send + Sync)) {
    let _ = child.kill();
    let _ = child.wait();
}

/// The start of a process just started, as [`PtyChild::start`](super::PtyChild::start) has it: a
/// process that is gone is not an error, it ended before it could be read, and it has no start.
/// Any other failure on a process this host started is one.
pub(super) fn start_of(read: Result<ProcStart, ProcError>) -> Result<Option<ProcStart>, ProcError> {
    match read {
        Ok(start) => Ok(Some(start)),
        Err(ProcError::Gone) => Ok(None),
        Err(other) => Err(other),
    }
}
