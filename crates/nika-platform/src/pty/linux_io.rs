//! The reader and the writer of a terminal on Linux, which come to an end with the child even
//! when another process still holds the terminal.
//!
//! Both work on the terminal itself with `O_NONBLOCK` (their descriptors share one open file
//! description, so both know it) and wait in `poll` for the terminal and for a pipe whose write
//! end the [`PtyChild`](super::PtyChild) holds. That end closing is what tells them that the
//! child is gone. Neither sends anything when it is dropped.

use std::fs::File;
use std::io::{self, ErrorKind, PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};

/// The most a reader still gives once the child is gone: a process that holds the terminal and
/// never stops printing would otherwise keep it for good.
const LAST_MAX: usize = 256 * 1024;

/// What the program prints.
pub(super) struct TerminalReader {
    terminal: File,
    closed: PipeReader,
    /// What may still be given once the child is gone.
    left: usize,
}

/// What goes to the program's input.
pub(super) struct TerminalWriter {
    terminal: File,
    closed: PipeReader,
}

/// A reader and a writer of the terminal `master`, and the end of the pipe whose closing ends
/// them. Each owns descriptors of its own, all with close-on-exec, and `master` stays the
/// caller's. It becomes non-blocking, for whoever shares its open file description.
pub(super) fn ends(
    master: BorrowedFd<'_>,
) -> io::Result<(TerminalReader, TerminalWriter, PipeWriter)> {
    set_nonblocking(master)?;
    let (closed, closing) = io::pipe()?;
    let reader = TerminalReader {
        terminal: File::from(master.try_clone_to_owned()?),
        closed: closed.try_clone()?,
        left: LAST_MAX,
    };
    let writer = TerminalWriter {
        terminal: File::from(master.try_clone_to_owned()?),
        closed,
    };
    Ok((reader, writer, closing))
}

#[allow(unsafe_code, reason = "fcntl reads and sets the flags of a descriptor")]
fn set_nonblocking(fd: BorrowedFd<'_>) -> io::Result<()> {
    // SAFETY: `fd` is open for as long as it is borrowed, and F_GETFL takes no pointer.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: as above; F_SETFL takes the flags as a number.
    let set = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) };
    if set == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// What [`wait`] found.
struct Ready {
    /// The pipe is closed.
    gone: bool,
    /// The terminal is hung up or has an error.
    hung: bool,
}

/// Waits until `terminal` is ready for `events`, is hung up or has an error, or the pipe is
/// closed.
#[allow(unsafe_code, reason = "poll fills an array this function owns")]
fn wait(terminal: &File, events: libc::c_short, closed: &PipeReader) -> io::Result<Ready> {
    let watch = |fd: BorrowedFd<'_>, events| libc::pollfd {
        fd: fd.as_raw_fd(),
        events,
        revents: 0,
    };
    let mut fds = [
        watch(terminal.as_fd(), events),
        watch(closed.as_fd(), libc::POLLIN),
    ];
    loop {
        // SAFETY: `fds` is an array of two `pollfd` and the count says two; both descriptors are
        // open for as long as `terminal` and `closed` are borrowed.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        if ready >= 0 {
            let [terminal, pipe] = fds;
            return Ok(Ready {
                gone: pipe.revents != 0,
                hung: terminal.revents & (libc::POLLHUP | libc::POLLERR) != 0,
            });
        }
        let error = io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

impl Read for TerminalReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            // Asked before every read, so that output that never pauses cannot hide the end.
            // A hang-up is not the end: the last output may still be there to read.
            let gone = wait(&self.terminal, libc::POLLIN, &self.closed)?.gone;
            if gone && self.left == 0 {
                return Ok(0);
            }
            let most = if gone {
                buf.len().min(self.left)
            } else {
                buf.len()
            };
            match self.terminal.read(&mut buf[..most]) {
                Ok(read) => {
                    if gone {
                        self.left = self.left.saturating_sub(read);
                    }
                    return Ok(read);
                }
                // How Linux says that the last holder of the terminal has closed it.
                Err(error) if error.raw_os_error() == Some(libc::EIO) => return Ok(0),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    if gone {
                        return Ok(0);
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }
}

impl Write for TerminalWriter {
    /// Writes what the terminal takes now, which may be less than `buf`.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let ready = wait(&self.terminal, libc::POLLOUT, &self.closed)?;
            // A hung-up terminal that is full would else say "writable" and "would block" in turn
            // for as long as the pipe is open.
            if ready.gone || ready.hung {
                return Err(ErrorKind::BrokenPipe.into());
            }
            match self.terminal.write(buf) {
                Ok(written) => return Ok(written),
                Err(error) if error.raw_os_error() == Some(libc::EIO) => {
                    return Err(ErrorKind::BrokenPipe.into());
                }
                Err(error)
                    if matches!(error.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
