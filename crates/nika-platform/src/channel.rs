//! The local channel between the host and its clients: a Unix socket in a private folder, or a
//! named pipe only the user can open (rule 10).
//!
//! [`Listener`] serves one [`Endpoint`], [`Conn`] connects to it, and both ends can read who is
//! on the other side ([`PeerCred`], [`ServerPeer`]). What differs between the OSes lives in
//! `unix` and `windows`; the types and the rules every OS shares are here.
//!
//! [`Listener`] and [`Conn`] only say who the peer is. Whether it is the user and nika is decided
//! by the caller: a client connects through [`connect_checked`], which checks both before it
//! hands the connection back. A read or a write that times out is `io::ErrorKind::TimedOut` on
//! every OS.

use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(windows)]
use crate::private_fs::write_private_atomic;
use crate::private_fs::{FileId, FsError, read_private_bounded};
use crate::procinfo::{PinnedPeer, ProcStart};
#[cfg(windows)]
use crate::rand::random_bytes;
use crate::user::Owner;

mod check;
#[cfg(unix)]
mod unix;
mod until;
#[cfg(windows)]
mod windows;

pub use self::until::Until;

#[cfg(any(test, feature = "test-fakes"))]
pub use self::check::FakeServerCheck;
pub use self::check::{
    ConnectError, ServerCheck, ServerCheckError, SiblingExeCheck, connect_checked, connect_or_start,
};

#[cfg(unix)]
use self::unix as sys;
#[cfg(windows)]
use self::windows as sys;

/// The name of the file that holds a Windows pipe name other than the base name.
const PIPE_NAME_FILE: &str = "pipe.name";

/// The most bytes read from the pipe name file; a longer file is not one nika wrote.
const PIPE_NAME_MAX: u64 = 256;

/// How many suffixed names are tried when the base name is taken.
#[cfg(windows)]
const FALLBACK_TRIES: u32 = 4;

/// How many hex digits the suffix of a fallback pipe name has.
#[cfg(any(windows, test))]
const SUFFIX_HEX_DIGITS: usize = 16;

/// Where a listener listens and a client connects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// A Unix domain socket at this path (served on Unix only).
    Unix(PathBuf),
    /// A named pipe with this full name, such as `\\.\pipe\nika-…` (served on Windows only).
    Pipe(String),
}

/// Why a channel operation failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelError {
    /// A folder, FIFO, device or any other kind than a socket, a regular file or a link is at the
    /// socket path. Nothing was removed.
    NotASocketPath,
    /// Nothing listens at the endpoint: the socket file is missing or dead, or the pipe does not
    /// exist.
    NotRunning,
    /// The endpoint is of a kind this OS does not serve: a pipe on Unix, a socket on Windows.
    Unsupported,
    /// The pid or the owner of the process at the other end could not be read.
    Peer(io::ErrorKind),
    /// Any other error of the OS.
    Io(io::ErrorKind),
}

impl fmt::Display for ChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotASocketPath => {
                f.write_str("the socket path holds something other than a socket")
            }
            Self::NotRunning => f.write_str("nothing listens at the endpoint"),
            Self::Unsupported => f.write_str("this OS does not serve that kind of endpoint"),
            Self::Peer(kind) => write!(f, "the process at the other end cannot be read: {kind}"),
            Self::Io(kind) => write!(f, "channel error: {kind}"),
        }
    }
}

impl std::error::Error for ChannelError {}

impl From<io::Error> for ChannelError {
    fn from(e: io::Error) -> Self {
        Self::Io(e.kind())
    }
}

impl From<FsError> for ChannelError {
    fn from(e: FsError) -> Self {
        match e {
            FsError::Io(kind) => Self::Io(kind),
            // A path that turned into a link or another kind under the caller's feet.
            FsError::Link
            | FsError::NotRegular
            | FsError::NotADir
            | FsError::LooseMode
            | FsError::Escaped => Self::NotASocketPath,
            FsError::BadName => Self::Io(io::ErrorKind::InvalidInput),
            FsError::ForeignOwner | FsError::TooLarge | FsError::Exists => {
                Self::Io(io::ErrorKind::Other)
            }
        }
    }
}

/// The process at the client end of an accepted connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerCred {
    /// Its process id.
    pub pid: u32,
    /// The user it runs as.
    pub owner: Owner,
}

/// The process at the server end of a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerPeer {
    /// Its process id.
    pub pid: u32,
    /// The user it runs as.
    pub owner: Owner,
}

/// A connection a [`Listener`] accepted, and who is on the other end.
#[derive(Debug)]
pub struct Accepted {
    /// The connection.
    pub conn: Conn,
    /// The client.
    pub peer: PeerCred,
    /// When the connection was accepted, on the clock of
    /// [`procinfo::start_time`](crate::procinfo::start_time). A process that started after this
    /// moment is not the one that connected.
    pub at: ProcStart,
    /// The process that connected, pinned right after the accept. Its facts (the executable, the
    /// app check) are read from the pin, never again by `peer.pid`, which the OS can give away.
    /// Keep it as long as the connection.
    pub pin: PinnedPeer,
}

/// Serves one endpoint.
///
/// Dropping a listener closes it. On Unix it leaves the socket file where it is: removing it, when
/// it is still the listener's own, is the job of whoever bound it.
#[derive(Debug)]
pub struct Listener(sys::Listener);

impl Listener {
    /// Starts listening at `endpoint`.
    ///
    /// Unix: the folder of the socket is not created or checked here (the caller makes it
    /// private first). A socket, a regular file or a link at the path is removed (the link
    /// itself, never what it leads to) and the socket is made, then set to mode 0600. Windows:
    /// binds exactly this pipe name, and fails when another pipe instance already holds it.
    ///
    /// # Errors
    ///
    /// [`ChannelError::NotASocketPath`] when the Unix path holds anything else (nothing is
    /// removed), [`ChannelError::Unsupported`] for an endpoint of the other OS's kind, and
    /// [`ChannelError::Io`] for any other failure.
    pub fn bind(endpoint: &Endpoint) -> Result<Self, ChannelError> {
        #[cfg(unix)]
        {
            match endpoint {
                Endpoint::Unix(path) => sys::Listener::bind(path).map(Self),
                Endpoint::Pipe(_) => Err(ChannelError::Unsupported),
            }
        }
        #[cfg(windows)]
        {
            match endpoint {
                Endpoint::Pipe(name) => sys::Listener::bind(name).map(Self).map_err(Into::into),
                Endpoint::Unix(_) => Err(ChannelError::Unsupported),
            }
        }
    }

    /// Waits for a client and returns the connection with the client's process.
    ///
    /// An error is about one client or one call: the listener keeps listening, and the caller
    /// may call this again.
    ///
    /// # Errors
    ///
    /// [`ChannelError::Peer`] when the client's pid or owner cannot be read (the connection is
    /// dropped), [`ChannelError::Io`] for any other failure.
    pub fn accept(&self) -> Result<Accepted, ChannelError> {
        self.0.accept()
    }

    /// The identity of the socket file this listener made, read right after it was set to 0600.
    /// `None` on Windows, where a pipe has no file.
    #[must_use]
    pub fn local_identity(&self) -> Option<FileId> {
        self.0.local_identity()
    }
}

/// One end of a connection. It reads and writes bytes; the caller frames them.
///
/// A [`try_clone`](Self::try_clone) is another handle to the same connection, for reading on one
/// thread while another writes. Dropping the last handle of an end closes it, and the other end
/// reads what was already written and then the end of the stream.
#[derive(Debug)]
pub struct Conn(sys::Conn);

impl Conn {
    /// Connects to the listener at `endpoint`.
    ///
    /// On Windows the client lets the server identify it but never impersonate it.
    ///
    /// # Errors
    ///
    /// [`ChannelError::NotRunning`] when nothing listens there (a missing or dead socket file, a
    /// pipe that does not exist), [`ChannelError::Unsupported`] for an endpoint of the other
    /// OS's kind, [`ChannelError::Io`] for any other failure (`TimedOut` when every pipe
    /// instance stayed busy for 2 s).
    pub fn connect(endpoint: &Endpoint) -> Result<Self, ChannelError> {
        #[cfg(unix)]
        {
            match endpoint {
                Endpoint::Unix(path) => sys::Conn::connect(path).map(Self),
                Endpoint::Pipe(_) => Err(ChannelError::Unsupported),
            }
        }
        #[cfg(windows)]
        {
            match endpoint {
                Endpoint::Pipe(name) => sys::Conn::connect(name).map(Self),
                Endpoint::Unix(_) => Err(ChannelError::Unsupported),
            }
        }
    }

    /// The process that listens at the other end.
    ///
    /// # Errors
    ///
    /// [`ChannelError::Peer`] when its pid or owner cannot be read.
    pub fn server_peer(&self) -> Result<ServerPeer, ChannelError> {
        self.0
            .server_peer()
            .map(|(pid, owner)| ServerPeer { pid, owner })
    }

    /// Another handle to the same connection. The read and write timeouts are shared with it.
    ///
    /// # Errors
    ///
    /// The error of the OS when the handle cannot be duplicated.
    pub fn try_clone(&self) -> io::Result<Self> {
        self.0.try_clone().map(Self)
    }

    /// Sets how long a read waits for data, for this handle and every clone of it: `None` waits
    /// for ever. A read that waits this long fails with `io::ErrorKind::TimedOut`.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a timeout of zero, as `std` does; otherwise the error of the OS.
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(timeout)
    }

    /// Sets how long one write waits for the peer to take bytes, for this handle and every clone
    /// of it: `None` waits for ever. A write that waits this long fails with
    /// `io::ErrorKind::TimedOut`.
    ///
    /// The limit is of one `write` call, so a caller that bounds a whole message sets the time
    /// that is left before each call. A call with a limit may write less than it was given.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a timeout of zero, as `std` does; otherwise the error of the OS.
    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(timeout)
    }

    /// Ends the connection for this handle and every clone of it, at this end. A read or a write
    /// that waits in another thread returns, and every later one fails with
    /// `io::ErrorKind::NotConnected`. Ending a connection that has ended is not an error.
    ///
    /// The socket's own shutdown does not keep this for a read on every OS (macOS can lose the
    /// wakeup), so on Unix a waiting read also watches a wake pair that the clones share.
    ///
    /// The other end reads the end of the stream. Windows: a shutdown by the client ends its own
    /// calls only, and the server is told when the client's last handle closes. A shutdown by
    /// the server drops what the client has not read yet.
    ///
    /// # Errors
    ///
    /// The error of the OS when the connection cannot be ended (Unix).
    pub fn shutdown(&self) -> io::Result<()> {
        self.0.shutdown()
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// The longest wait a Win32 call takes as a number of milliseconds: one less than `INFINITE`,
/// which is `u32::MAX` and means for ever.
const MAX_WAIT_MS: u32 = u32::MAX - 1;

/// `timeout` as the milliseconds of a Win32 wait or a `poll`: rounded up, never 0 (which means
/// "do not wait" to one call and "use the default" to another), and never `INFINITE`.
fn wait_millis(timeout: Duration) -> u32 {
    let millis = timeout.as_nanos().div_ceil(1_000_000);
    u32::try_from(millis)
        .unwrap_or(MAX_WAIT_MS)
        .clamp(1, MAX_WAIT_MS)
}

/// `base` and `-` and the 16 hex digits of `random`: the name a pipe gets when the base name is
/// taken.
#[cfg(any(windows, test))]
fn suffixed_pipe_name(base: &str, random: [u8; 8]) -> String {
    format!("{base}-{:016x}", u64::from_be_bytes(random))
}

/// The pipe name the bytes of the name file hold, when they are exactly `base`, `-` and 16
/// lowercase hex digits: no trimming, no other text. Anything else is not a name nika wrote.
#[cfg(any(windows, test))]
fn pipe_name_from_file(base: &str, bytes: &[u8]) -> Option<String> {
    let suffix = bytes.strip_prefix(base.as_bytes())?.strip_prefix(b"-")?;
    let is_hex = suffix.len() == SUFFIX_HEX_DIGITS
        && suffix
            .iter()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if is_hex {
        String::from_utf8(bytes.to_vec()).ok()
    } else {
        None
    }
}

/// Binds the pipe `base`, or, when another process holds that name, a name of its own, and
/// writes the name it got to `<run>/pipe.name` for clients to find.
///
/// The base name is tried first, with a guarantee that no other pipe instance exists. When it
/// binds, an old `pipe.name` is removed. When the name is taken (a process of another user, or
/// one that squats the name), `base`, `-` and 16 random hex digits are tried up to 4 times, and
/// the one that binds is written to `pipe.name` (the exact bytes, no newline) in `run`, which the
/// caller made private. Returns the listener and the name it serves.
///
/// # Errors
///
/// [`ChannelError::Io`] when the name cannot be bound (`PermissionDenied` when every name tried
/// was taken) or the name file cannot be written or an old one removed.
#[cfg(windows)]
pub fn bind_pipe_with_fallback(
    base: &str,
    run: &Path,
    owner: &Owner,
) -> Result<(Listener, String), ChannelError> {
    match sys::Listener::bind(base) {
        Ok(listener) => {
            remove_pipe_name_file(run)?;
            return Ok((Listener(listener), base.to_owned()));
        }
        Err(sys::BindError::NameTaken(_)) => {}
        Err(other) => return Err(other.into()),
    }
    let mut last = io::ErrorKind::PermissionDenied;
    for _ in 0..FALLBACK_TRIES {
        let name = suffixed_pipe_name(base, random_bytes::<8>()?);
        match sys::Listener::bind(&name) {
            Ok(listener) => {
                write_private_atomic(run, PIPE_NAME_FILE, name.as_bytes(), owner)?;
                return Ok((Listener(listener), name));
            }
            Err(sys::BindError::NameTaken(kind)) => last = kind,
            Err(other) => return Err(other.into()),
        }
    }
    Err(ChannelError::Io(last))
}

/// Removes `<run>/pipe.name`; a file that is not there is fine.
#[cfg(windows)]
fn remove_pipe_name_file(run: &Path) -> Result<(), ChannelError> {
    match std::fs::remove_file(run.join(PIPE_NAME_FILE)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// The name of the pipe to connect to: the one in `<run>/pipe.name` when that file holds exactly
/// `base`, `-` and 16 lowercase hex digits and is a private file of `owner`, else `base`.
///
/// Any error and any other content (no trimming) gives `base`: the file is agent-writable, and
/// a client never connects to a name nika did not write.
#[cfg(windows)]
#[must_use]
pub fn resolve_pipe_name(base: &str, run: &Path, owner: &Owner) -> String {
    read_private_bounded(&run.join(PIPE_NAME_FILE), PIPE_NAME_MAX, owner)
        .ok()
        .and_then(|bytes| pipe_name_from_file(base, &bytes))
        .unwrap_or_else(|| base.to_owned())
}

/// Removes `<run>/pipe.name` when it still holds exactly `name`, the suffixed name a host wrote
/// there and is about to let go of, so that no client is sent to a pipe that is gone.
///
/// Another content, a file that is not a private file of `owner`, and no file are left as they
/// are. This is a best effort: a record that stays is one a client gets past, as a started host
/// writes or removes it anew.
pub fn forget_pipe_name(run: &Path, name: &str, owner: &Owner) {
    let path = run.join(PIPE_NAME_FILE);
    if read_private_bounded(&path, PIPE_NAME_MAX, owner).is_ok_and(|held| held == name.as_bytes()) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests;
