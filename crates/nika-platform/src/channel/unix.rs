//! The Unix side of the channel: a socket in a folder only the user can enter (rule 10).
//!
//! The folder is the protection: it is 0700, so no other user can reach the socket whatever its
//! mode is for the moment between `bind` and `chmod`. The mode is then set to 0600 as a second
//! lock, and the umask is left alone because it belongs to the whole process.

use std::fs;
use std::io::{self, Write};
use std::mem::size_of;
use std::net::Shutdown;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use self::wait::{recv_now, wait_readable};
use super::{Accepted, ChannelError, Conn as PublicConn, PeerCred, wait_millis};
use crate::private_fs::{FileId, file_identity};
use crate::procinfo::{PinnedPeer, clock_now};
use crate::user::Owner;

mod wait;

/// The mode of the socket file.
const SOCKET_MODE: u32 = 0o600;

/// The most bytes one write with a timeout hands to a socket that `poll` calls writable. macOS
/// says so when `SO_SNDLOWAT` bytes, 2048, are free; Linux when three quarters of the send
/// buffer are.
const WRITABLE_ROOM: usize = 2048;

/// A listening socket and the identity of its file.
#[derive(Debug)]
pub(super) struct Listener {
    inner: UnixListener,
    identity: FileId,
}

impl Listener {
    /// Removes a stale entry at `path`, binds a socket there and sets it to 0600.
    pub(super) fn bind(path: &Path) -> Result<Self, ChannelError> {
        clear_stale_entry(path)?;
        let inner = UnixListener::bind(path)?;
        // A failure from here on leaves the socket file where it is: nobody listens behind it any
        // more, so it is a dead socket file, which the next bind replaces.
        fs::set_permissions(path, fs::Permissions::from_mode(SOCKET_MODE))?;
        let identity = file_identity(path)?;
        Ok(Self { inner, identity })
    }

    pub(super) fn accept(&self) -> Result<Accepted, ChannelError> {
        let stream = loop {
            match self.inner.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        };
        let at = clock_now();
        // The pin names the process and the socket's options name its user. One source for each:
        // `peer.pid` is the pin's.
        let (_, owner) = peer_of(&stream)?;
        let pin =
            PinnedPeer::of_unix_stream(&stream, at).map_err(|e| ChannelError::Peer(e.kind()))?;
        let pid = pin.pid();
        Ok(Accepted {
            conn: PublicConn(Conn::new(stream)?),
            peer: PeerCred { pid, owner },
            at,
            pin,
        })
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "same signature as the Windows side, which has no file and gives None"
    )]
    pub(super) fn local_identity(&self) -> Option<FileId> {
        Some(self.identity)
    }
}

/// Removes what a socket, a regular file or a link at `path` leaves behind (the link itself, never
/// what it leads to), and refuses anything else (a folder, a FIFO, a device) without removing it.
/// A path that is not there is fine. The caller holds the host lock, so no live host owns it.
fn clear_stale_entry(path: &Path) -> Result<(), ChannelError> {
    let kind = match fs::symlink_metadata(path) {
        Ok(meta) => meta.file_type(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    if !(kind.is_socket() || kind.is_file() || kind.is_symlink()) {
        return Err(ChannelError::NotASocketPath);
    }
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        // Removed, or gone a moment ago.
        Ok(()) | Err(_) => Ok(()),
    }
}

/// One end of a connection. Its clones share all of it, so a connection holds three descriptors
/// however many handles it has, and the last one to go closes them.
#[derive(Debug)]
pub(super) struct Conn(Arc<Shared>);

/// What the handles of one end share.
#[derive(Debug)]
struct Shared {
    stream: UnixStream,
    /// The two ends of the wake pair: a shutdown ends `wake`, and `woken`, which a read watches
    /// beside the socket, is readable from then on. No byte ever goes through them.
    wake: UnixStream,
    woken: UnixStream,
    /// Whether this end was shut down. The socket alone would answer a read after a shutdown
    /// with the end of the stream.
    closed: AtomicBool,
}

impl Conn {
    fn new(stream: UnixStream) -> io::Result<Self> {
        let (wake, woken) = UnixStream::pair()?;
        Ok(Self(Arc::new(Shared {
            stream,
            wake,
            woken,
            closed: AtomicBool::new(false),
        })))
    }

    pub(super) fn connect(path: &Path) -> Result<Self, ChannelError> {
        match UnixStream::connect(path) {
            Ok(stream) => Ok(Self::new(stream)?),
            // No socket file, or a socket file nobody listens behind.
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                Err(ChannelError::NotRunning)
            }
            Err(e) => Err(e.into()),
        }
    }

    pub(super) fn server_peer(&self) -> Result<(u32, Owner), ChannelError> {
        peer_of(&self.0.stream)
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "same signature as the Windows side, which duplicates a handle"
    )]
    pub(super) fn try_clone(&self) -> io::Result<Self> {
        Ok(Self(Arc::clone(&self.0)))
    }

    /// The timeout is kept in the socket, which a clone shares; [`read`](Self::read) asks for it.
    pub(super) fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.stream.set_read_timeout(timeout)
    }

    /// The timeout belongs to the socket, which a clone shares.
    pub(super) fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.stream.set_write_timeout(timeout)
    }

    /// Ends both directions of the socket, which wakes a write that waits on it, then the wake
    /// pair, which wakes a read.
    pub(super) fn shutdown(&self) -> io::Result<()> {
        self.0.closed.store(true, Ordering::SeqCst);
        let socket = end(&self.0.stream, Shutdown::Both);
        end(&self.0.wake, Shutdown::Write).and(socket)
    }

    /// `NotConnected` once this end was shut down.
    fn check_open(&self) -> io::Result<()> {
        if self.0.closed.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::NotConnected.into());
        }
        Ok(())
    }

    /// Waits in [`wait_readable`], never in the socket. A read that a shutdown of this end woke
    /// answers with the end of the stream.
    pub(super) fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.check_open()?;
        if buf.is_empty() {
            return Ok(0);
        }
        let socket = self.0.stream.as_raw_fd();
        // A limit too long for the clock is none.
        let deadline = self
            .0
            .stream
            .read_timeout()?
            .and_then(|limit| Instant::now().checked_add(limit));
        loop {
            if !wait_readable(socket, self.0.woken.as_raw_fd(), deadline)? {
                return Ok(0);
            }
            match recv_now(socket, buf) {
                // A clone took the bytes first, or a signal came.
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                done => return done,
            }
        }
    }

    /// The socket and the two ends of the wake pair.
    #[cfg(test)]
    pub(super) fn descriptors(&self) -> [RawFd; 3] {
        [&self.0.stream, &self.0.wake, &self.0.woken].map(AsRawFd::as_raw_fd)
    }

    /// Without a timeout the socket's own blocking write. With one, a single blocking write is
    /// not bounded by it: the kernel starts the socket's timeout anew each time the peer takes
    /// some bytes. So this waits for room for the whole timeout at once, then writes only what
    /// the room holds, which cannot wait. A clone that writes at the same time can use up the
    /// room; the socket's timeout then still ends each wait.
    pub(super) fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.check_open()?;
        let mut stream = &self.0.stream;
        let Some(limit) = stream.write_timeout()? else {
            return stream.write(buf);
        };
        wait_writable(stream.as_raw_fd(), limit)?;
        let piece = &buf[..buf.len().min(WRITABLE_ROOM)];
        stream.write(piece).map_err(timed_out)
    }

    pub(super) fn flush(&mut self) -> io::Result<()> {
        (&self.0.stream).flush()
    }
}

/// Shuts `stream` down; one that has ended already is no error (macOS says `NotConnected`).
fn end(stream: &UnixStream, how: Shutdown) -> io::Result<()> {
    match stream.shutdown(how) {
        Err(e) if e.kind() == io::ErrorKind::NotConnected => Ok(()),
        done => done,
    }
}

/// A read or a write that ran into the socket's timeout fails with `WouldBlock` on Unix; the
/// channel says `TimedOut` on every OS.
fn timed_out(e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::WouldBlock {
        io::Error::from(io::ErrorKind::TimedOut)
    } else {
        e
    }
}

/// Waits until `fd` can take [`WRITABLE_ROOM`] bytes without waiting, or has failed (the write
/// that follows then says how), for `limit` at most; `TimedOut` when the limit passed first.
#[allow(
    unsafe_code,
    reason = "poll reads and writes one pollfd this function owns"
)]
fn wait_writable(fd: RawFd, limit: Duration) -> io::Result<()> {
    let deadline = Instant::now() + limit;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let millis = i32::try_from(wait_millis(left)).unwrap_or(i32::MAX);
        let mut fds = libc::pollfd {
            fd,
            events: libc::POLLOUT,
            revents: 0,
        };
        // SAFETY: `fds` is one live `pollfd`, as the count says, for the length of the call;
        // `fd` is a socket borrowed from a `UnixStream` that outlives the call.
        let ready = unsafe { libc::poll(&raw mut fds, 1, millis) };
        match ready {
            0 => return Err(io::ErrorKind::TimedOut.into()),
            n if n > 0 => return Ok(()),
            _ => {
                let e = io::Error::last_os_error();
                if e.kind() != io::ErrorKind::Interrupted {
                    return Err(e);
                }
            }
        }
    }
}

/// The process id and the user of the process at the other end of `stream`.
fn peer_of(stream: &UnixStream) -> Result<(u32, Owner), ChannelError> {
    let (pid, uid) = peer_ids(stream.as_raw_fd()).map_err(|e| ChannelError::Peer(e.kind()))?;
    // A pid that is not a positive number names no process (Linux gives 0 for a peer in another
    // pid namespace).
    let pid = u32::try_from(pid)
        .ok()
        .filter(|pid| *pid != 0)
        .ok_or(ChannelError::Peer(io::ErrorKind::InvalidData))?;
    Ok((pid, Owner::Uid(uid)))
}

/// The pid and the user id of the peer of the connected socket `fd`, from `SO_PEERCRED`.
#[cfg(target_os = "linux")]
#[allow(
    unsafe_code,
    reason = "SO_PEERCRED is read with getsockopt into a struct this function owns"
)]
fn peer_ids(fd: RawFd) -> io::Result<(i32, u32)> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = socket_len::<libc::ucred>()?;
    // SAFETY: `cred` is writable for `len` bytes and `len` is a live in-out pointer, both for the
    // length of the call; `fd` is a socket borrowed from a `UnixStream` that outlives the call.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    };
    check(rc, len, size_of::<libc::ucred>())?;
    Ok((cred.pid, cred.uid))
}

/// The pid and the user id of the peer of the connected socket `fd`, from `LOCAL_PEERPID` and
/// `getpeereid`.
#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "LOCAL_PEERPID and getpeereid fill integers this function owns"
)]
fn peer_ids(fd: RawFd) -> io::Result<(i32, u32)> {
    let mut pid: libc::pid_t = 0;
    let mut len = socket_len::<libc::pid_t>()?;
    // SAFETY: `pid` is writable for `len` bytes and `len` is a live in-out pointer, both for the
    // length of the call; `fd` is a socket borrowed from a `UnixStream` that outlives the call.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &raw mut len,
        )
    };
    check(rc, len, size_of::<libc::pid_t>())?;
    let mut uid: libc::uid_t = 0;
    let mut gid: libc::gid_t = 0;
    // SAFETY: both out pointers are live for the length of the call; `fd` is as above.
    let rc = unsafe { libc::getpeereid(fd, &raw mut uid, &raw mut gid) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((pid, uid))
}

/// `size_of::<T>()` as the length type of the socket calls.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn socket_len<T>() -> io::Result<libc::socklen_t> {
    libc::socklen_t::try_from(size_of::<T>()).map_err(|_| io::Error::other("struct too large"))
}

/// Turns the result of `getsockopt` into an error: its own, or a length other than `want`.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn check(rc: libc::c_int, len: libc::socklen_t, want: usize) -> io::Result<()> {
    if rc != 0 {
        Err(io::Error::last_os_error())
    } else if usize::try_from(len).ok() != Some(want) {
        Err(io::Error::from(io::ErrorKind::InvalidData))
    } else {
        Ok(())
    }
}
