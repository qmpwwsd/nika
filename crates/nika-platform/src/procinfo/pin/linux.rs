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
//! (owner R-29, part of the S17 residual). The choice between the two pidfds is a plain
//! function, tested on every Unix; the calls are built only for Linux.

#[cfg(unix)]
use std::io;

#[cfg(target_os = "linux")]
pub(super) use self::os::Pin;

/// The pidfd to pin with, and whether it still needs the start check: the one `SO_PEERPIDFD`
/// gave (`option`), or, only when the kernel has no such option (before 6.5, `ENOPROTOOPT`), the
/// one `open` gives by process id. Every other error of the option stays an error.
#[cfg(unix)]
pub(super) fn pidfd_or_open<H>(
    option: io::Result<H>,
    open: impl FnOnce() -> io::Result<H>,
) -> io::Result<(H, bool)> {
    match option {
        Ok(pidfd) => Ok((pidfd, false)),
        Err(e) if e.raw_os_error() == Some(libc::ENOPROTOOPT) => Ok((open()?, true)),
        Err(e) => Err(e),
    }
}

#[cfg(target_os = "linux")]
mod os {
    use std::fs;
    use std::io;
    use std::mem::size_of;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;

    use super::super::not_started_after;
    use super::pidfd_or_open;
    use crate::procinfo::{ProcError, ProcStart, error_of_io, start_time};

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
        if pidfd < 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        // Owned before any further check, so no failed check leaks it.
        // SAFETY: the call succeeded and returned a new descriptor that nothing else owns.
        let pidfd = unsafe { OwnedFd::from_raw_fd(pidfd) };
        if usize::try_from(len).ok() != Some(want) {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        Ok(pidfd)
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
        pub(crate) fn of_unix_stream(stream: &UnixStream, accepted: ProcStart) -> io::Result<Self> {
            Self::with_option(stream, accepted, peer_pidfd(stream.as_raw_fd()))
        }

        /// The pin of the peer of `stream`, with `option` as what the socket answered when it was
        /// asked for `SO_PEERPIDFD`. A test gives the answer of a kernel without the option.
        fn with_option(
            stream: &UnixStream,
            accepted: ProcStart,
            option: io::Result<OwnedFd>,
        ) -> io::Result<Self> {
            let pid = peer_pid(stream.as_raw_fd())?;
            let (pidfd, checked_by_start) = pidfd_or_open(option, || pidfd_open(pid))?;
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

    /// The fallback of a kernel without `SO_PEERPIDFD`, over a real socket whose peer is this
    /// process. The kernel of the CI runner has the option, so the answer of the option is given.
    #[cfg(test)]
    mod tests {
        use std::io;
        use std::os::unix::net::UnixStream;

        use super::Pin;
        use crate::procinfo::{ProcStart, own_exe_realpath, start_time};

        /// What a kernel before 6.5 answers when it is asked for the option.
        fn no_such_option() -> io::Error {
            io::Error::from_raw_os_error(libc::ENOPROTOOPT)
        }

        #[test]
        fn pos_without_so_peerpidfd_the_pin_has_the_pid_the_start_and_the_program() {
            let (ours, _peer) = UnixStream::pair().unwrap();
            let own = std::process::id();
            let accepted = crate::procinfo::clock_now();

            let pin = Pin::with_option(&ours, accepted, Err(no_such_option())).unwrap();

            assert_eq!(pin.pid(), own);
            assert_eq!(pin.start(), Some(start_time(own).unwrap()));
            assert_eq!(pin.executable(), Ok(own_exe_realpath().unwrap()));
        }

        #[test]
        fn neg_without_so_peerpidfd_a_peer_that_started_after_the_accept_is_not_pinned() {
            let (ours, _peer) = UnixStream::pair().unwrap();
            let ProcStart(started) = start_time(std::process::id()).unwrap();

            let got = Pin::with_option(&ours, ProcStart(started - 1), Err(no_such_option()));

            assert_eq!(got.unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::io;

    use super::pidfd_or_open;

    fn os_error(code: i32) -> io::Result<u8> {
        Err(io::Error::from_raw_os_error(code))
    }

    #[test]
    fn pos_a_kernel_without_so_peerpidfd_takes_pidfd_open_and_asks_for_the_start_check() {
        let got = pidfd_or_open(os_error(libc::ENOPROTOOPT), || Ok(7)).unwrap();
        assert_eq!(got, (7, true));
    }

    #[test]
    fn pos_the_pidfd_of_the_socket_needs_no_start_check() {
        let got = pidfd_or_open(Ok(3), || panic!("pidfd_open was called")).unwrap();
        assert_eq!(got, (3, false));
    }

    #[test]
    fn neg_any_other_error_of_so_peerpidfd_takes_no_fallback() {
        for code in [libc::EPERM, libc::ESRCH, libc::EINVAL] {
            let got = pidfd_or_open(os_error(code), || panic!("pidfd_open was called"));
            assert_eq!(got.unwrap_err().raw_os_error(), Some(code));
        }
    }

    #[test]
    fn neg_a_failed_pidfd_open_fails_the_fallback() {
        let got = pidfd_or_open(os_error(libc::ENOPROTOOPT), || os_error(libc::ESRCH));
        assert_eq!(got.unwrap_err().raw_os_error(), Some(libc::ESRCH));
    }
}
