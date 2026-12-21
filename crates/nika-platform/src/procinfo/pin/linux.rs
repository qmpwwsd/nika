//! Linux: a pidfd of the peer.
//!
//! `SO_PEERPIDFD` (kernel 6.5 and later) gives a pidfd that the kernel ties to the connection.
//! Before it, `pidfd_open` of the id `SO_PEERCRED` gives is checked against the moment of the
//! accept: a process that started after it is not the one that connected. Either way the pidfd
//! shows whether the process still runs (it becomes readable when the process exits), so a fact
//! read from `/proc/<pid>` counts only while the pidfd shows the process alive: the id is not
//! given to another process before the old one is reaped.
//!
//! The kernel has no exec marker: a program that connects and then execs shows its new program
//! (owner R-29, part of the S17 residual). The start check is a pure function, tested on every
//! OS; the calls are built only for Linux.

use crate::procinfo::ProcStart;

#[cfg(target_os = "linux")]
pub(super) use self::os::Pin;

/// Whether a process that started at `start` can be the one that connected at `accepted`: it
/// started at or before the accept, never after. A start within the same clock tick of the accept
/// passes.
pub(super) fn not_started_after(start: ProcStart, accepted: ProcStart) -> bool {
    start <= accepted
}

#[cfg(target_os = "linux")]
mod os {
    use std::fs;
    use std::io;
    use std::mem::size_of;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;

    use super::not_started_after;
    use crate::procinfo::{ProcError, ProcStart, clock_now, error_of_io, start_time};

    /// The process id of the peer of the connected socket `fd`, from `SO_PEERCRED`. A pid that
    /// is not a positive number names no process (0 for a peer in another pid namespace).
    #[allow(
        unsafe_code,
        reason = "SO_PEERCRED is read with getsockopt into a struct this function owns"
    )]
    fn peer_pid(fd: RawFd) -> io::Result<u32> {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let want = size_of::<libc::ucred>();
        let mut len =
            libc::socklen_t::try_from(want).map_err(|_| io::Error::other("struct too large"))?;
        // SAFETY: `cred` is writable for `len` bytes and `len` is a live in-out pointer, both
        // for the length of the call; `fd` is a socket borrowed from a `UnixStream` that
        // outlives the call.
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &raw mut len,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        if usize::try_from(len).ok() != Some(want) {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        u32::try_from(cred.pid)
            .ok()
            .filter(|pid| *pid != 0)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))
    }

    /// A pidfd of the peer of the connected socket `fd`, from `SO_PEERPIDFD`.
    #[allow(
        unsafe_code,
        reason = "SO_PEERPIDFD is read with getsockopt into an integer this function owns; the fd it returns is owned here"
    )]
    fn peer_pidfd(fd: RawFd) -> io::Result<OwnedFd> {
        let mut pidfd: libc::c_int = -1;
        let want = size_of::<libc::c_int>();
        let mut len =
            libc::socklen_t::try_from(want).map_err(|_| io::Error::other("int too large"))?;
        // SAFETY: `pidfd` is writable for `len` bytes and `len` is a live in-out pointer, both
        // for the length of the call; `fd` is a socket borrowed from a `UnixStream` that
        // outlives the call.
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERPIDFD,
                (&raw mut pidfd).cast(),
                &raw mut len,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        if usize::try_from(len).ok() != Some(want) || pidfd < 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        // SAFETY: the call succeeded and returned a new descriptor that nothing else owns.
        Ok(unsafe { OwnedFd::from_raw_fd(pidfd) })
    }

    /// A pidfd of the process `pid`, from `pidfd_open`.
    #[allow(
        unsafe_code,
        reason = "pidfd_open has no libc wrapper, so the raw syscall is called; the fd it returns is owned here"
    )]
    fn pidfd_open(pid: u32) -> io::Result<OwnedFd> {
        // SAFETY: `pidfd_open` takes the pid and the flags 0 as integers and no pointer.
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, libc::c_long::from(pid), 0) };
        let fd = i32::try_from(raw)
            .ok()
            .filter(|fd| *fd >= 0)
            .ok_or_else(io::Error::last_os_error)?;
        // SAFETY: the syscall succeeded and returned a new descriptor that nothing else owns.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    /// The peer of one connection, as its pidfd names it.
    #[derive(Debug)]
    pub(crate) struct Pin {
        pid: u32,
        pidfd: OwnedFd,
        start: Option<ProcStart>,
    }

    impl Pin {
        pub(crate) fn of_unix_stream(stream: &UnixStream) -> io::Result<Self> {
            let accepted = clock_now();
            let socket = stream.as_raw_fd();
            let pid = peer_pid(socket)?;
            let (pidfd, checked_by_start) = match peer_pidfd(socket) {
                Ok(pidfd) => (pidfd, false),
                // A kernel before 6.5 has no such option.
                Err(e) if e.raw_os_error() == Some(libc::ENOPROTOOPT) => (pidfd_open(pid)?, true),
                Err(e) => return Err(e),
            };
            let mut pin = Self {
                pid,
                pidfd,
                start: None,
            };
            // Read, then confirm the process is still alive: its id is not given to another
            // process before the old one is reaped, so the read was of the pinned process.
            let start = start_time(pid).ok().filter(|_| pin.alive().is_ok());
            if checked_by_start && !start.is_some_and(|start| not_started_after(start, accepted)) {
                return Err(io::Error::from(io::ErrorKind::InvalidData));
            }
            pin.start = start;
            Ok(pin)
        }

        pub(crate) fn pid(&self) -> u32 {
            self.pid
        }

        pub(crate) fn start(&self) -> Option<ProcStart> {
            self.start
        }

        /// Whether the pinned process still runs: its pidfd becomes readable when it exits.
        #[allow(unsafe_code, reason = "poll is given one pollfd this function owns")]
        fn alive(&self) -> Result<(), ProcError> {
            let mut poll = libc::pollfd {
                fd: self.pidfd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `poll` is a live, writable pollfd and the count is 1; the timeout is 0, so
            // the call only reports.
            let ready = unsafe { libc::poll(&raw mut poll, 1, 0) };
            match ready {
                0 => Ok(()),
                1 if poll.revents & libc::POLLIN != 0 => Err(ProcError::Gone),
                _ => Err(ProcError::Unreadable),
            }
        }

        pub(crate) fn executable(&self) -> Result<PathBuf, ProcError> {
            self.alive()?;
            let target = fs::read_link(format!("/proc/{}/exe", self.pid));
            // The link was read by id: the process must still be there after, or the id may
            // already name another.
            self.alive()?;
            let target = target.map_err(|e| match error_of_io(&e) {
                // The process runs and has no program link: a kernel thread, not a gone process.
                ProcError::Gone => ProcError::Unreadable,
                other => other,
            })?;
            // A deleted program reads as `<path> (deleted)`, which does not resolve.
            fs::canonicalize(target).map_err(|_| ProcError::Unreadable)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::not_started_after;
    use crate::procinfo::ProcStart;

    #[test]
    fn pos_a_process_that_started_before_or_at_the_accept_may_be_the_peer() {
        assert!(not_started_after(ProcStart(100), ProcStart(101)));
        assert!(not_started_after(ProcStart(101), ProcStart(101)));
    }

    #[test]
    fn neg_a_process_that_started_after_the_accept_is_not_the_peer() {
        assert!(!not_started_after(ProcStart(102), ProcStart(101)));
        assert!(!not_started_after(ProcStart(u64::MAX), ProcStart(0)));
    }
}
