//! Who is on the other end of the channel, checked before anything is sent (S10), and the
//! connect that starts a host when none answers.
//!
//! A client never trusts a socket or a pipe because of its name: [`connect_checked`] reads who
//! listens (the user, and through a [`ServerCheck`] whether it is this nika) and only then hands
//! the connection back, so the first byte a client writes goes to a host that runs this program.

use std::fmt;
#[cfg(unix)]
use std::fs;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::{ChannelError, Conn, Endpoint, ServerPeer};
use crate::procinfo::{self, ProcError, ProcStart};
use crate::user::Owner;

/// Why a process is not accepted as the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerCheckError {
    /// The process does not run the program it should: nika's own binary.
    NotNika {
        /// The real path of the program it runs, when that could be read.
        exe: Option<PathBuf>,
    },
    /// The process, or the socket file it listens behind, belongs to another user.
    ForeignOwner,
    /// The OS gave no usable answer about the process, so nothing is known about it. This is
    /// never a pass.
    Unreadable,
}

impl fmt::Display for ServerCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotNika { .. } => "the process at the other end does not run this nika",
            Self::ForeignOwner => "the process at the other end belongs to another user",
            Self::Unreadable => "the process at the other end cannot be read",
        })
    }
}

impl std::error::Error for ServerCheckError {}

/// Decides whether a process is the host. The port the channel checks the other end through.
pub trait ServerCheck {
    /// Whether the process at the server end of a connection is accepted. The user is already
    /// checked by the caller.
    ///
    /// # Errors
    ///
    /// [`ServerCheckError::NotNika`] when it runs another program, [`ServerCheckError::Unreadable`]
    /// when that cannot be told.
    fn check_peer(&self, peer: &ServerPeer) -> Result<(), ServerCheckError>;

    /// Whether the process `pid` that started at `start` is a live host.
    ///
    /// # Errors
    ///
    /// [`ServerCheckError::Unreadable`] when the OS refuses or gives no usable answer, so the
    /// caller can tell "not a host" from "unknown".
    fn is_live_host(&self, pid: u32, start: ProcStart) -> Result<bool, ServerCheckError>;
}

/// Accepts a process that runs one given program: the binary of the client itself, which is the
/// host's binary too, because the client starts the host from its own path.
#[derive(Debug, Clone)]
pub struct SiblingExeCheck {
    expected_exe: PathBuf,
}

impl SiblingExeCheck {
    /// A check for the program at `expected_exe`, a real path (every link resolved), as
    /// [`own_exe_realpath`](crate::procinfo::own_exe_realpath) gives it.
    #[must_use]
    pub fn new(expected_exe: PathBuf) -> Self {
        Self { expected_exe }
    }
}

impl ServerCheck for SiblingExeCheck {
    /// The program of the peer must be the expected one on every OS. A program that cannot be
    /// read is [`ServerCheckError::Unreadable`], never a pass.
    fn check_peer(&self, peer: &ServerPeer) -> Result<(), ServerCheckError> {
        exe_verdict(procinfo::executable(peer.pid), &self.expected_exe)
    }

    /// Live when the process started at `start` and runs the expected program.
    fn is_live_host(&self, pid: u32, start: ProcStart) -> Result<bool, ServerCheckError> {
        live_host(
            &self.expected_exe,
            pid,
            start,
            procinfo::start_time,
            procinfo::executable,
        )
    }
}

/// A check for tests: it accepts the pids it was given and nothing else.
#[cfg(any(test, feature = "test-fakes"))]
#[derive(Debug, Clone, Default)]
pub struct FakeServerCheck {
    /// The pids of the processes that count as the host.
    pub allowed: Vec<u32>,
}

#[cfg(any(test, feature = "test-fakes"))]
impl ServerCheck for FakeServerCheck {
    fn check_peer(&self, peer: &ServerPeer) -> Result<(), ServerCheckError> {
        if self.allowed.contains(&peer.pid) {
            Ok(())
        } else {
            Err(ServerCheckError::NotNika { exe: None })
        }
    }

    fn is_live_host(&self, pid: u32, _start: ProcStart) -> Result<bool, ServerCheckError> {
        Ok(self.allowed.contains(&pid))
    }
}

/// Why [`connect_checked`] or [`connect_or_start`] gave no connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectError {
    /// Nothing listens at the endpoint. Never wrapped in [`ConnectError::Channel`].
    NotRunning,
    /// Something listens, and it is not the host of this user.
    NotNika(ServerCheckError),
    /// Any other error of the channel.
    Channel(ChannelError),
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRunning => f.write_str("no host answers"),
            Self::NotNika(e) => write!(f, "the process that answers is not the host: {e}"),
            Self::Channel(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ConnectError {}

impl From<ChannelError> for ConnectError {
    fn from(e: ChannelError) -> Self {
        match e {
            ChannelError::NotRunning => Self::NotRunning,
            other => Self::Channel(other),
        }
    }
}

/// Connects to the host at `endpoint` and checks who it is before the caller sends a byte.
///
/// In this order: connect; on Unix, the socket file at the endpoint path, read without following
/// a link, must be a socket owned by `me`; the user of the process that listens must be `me`;
/// then `check` decides whether that process is the host. Nothing is written to the connection
/// before all of that passed, and on any refusal the connection is dropped.
///
/// # Errors
///
/// [`ConnectError::NotRunning`] when nothing listens there (the only error that means so),
/// [`ConnectError::NotNika`] with [`ServerCheckError::ForeignOwner`] when the socket file or
/// the server belongs to another user, and with the error of `check` when it refuses the
/// server, [`ConnectError::Channel`] for any other failure, among them a socket file that cannot
/// be read (never reported as "nothing listens", which would start a second host).
pub fn connect_checked(
    endpoint: &Endpoint,
    me: &Owner,
    check: &dyn ServerCheck,
) -> Result<Conn, ConnectError> {
    let conn = Conn::connect(endpoint)?;
    #[cfg(unix)]
    socket_file_is_mine(endpoint, me)?;
    check_server(&conn, me, check)?;
    Ok(conn)
}

/// [`connect_checked`], and when no host answers, starts one and tries again.
///
/// Each try asks `resolve` where the host listens: the host that is started may record a name of
/// its own (S19). `base` is the name it has when nothing else holds that name.
///
/// Two results of a try count as "no host answers": [`ConnectError::NotRunning`], and a pipe of
/// another user at `base`, which is sent nothing (a started host takes a suffixed name and
/// records it). Such a pipe shows as [`ServerCheckError::ForeignOwner`] or, when it lets nobody
/// look, as a [`ChannelError::Peer`] or [`ChannelError::Io`] of
/// [`io::ErrorKind::PermissionDenied`]. Then `start` runs once and the connect is tried again at
/// once and every 100 ms, each try with every check of [`connect_checked`], until `wait` has
/// passed. Every other error, a refused check included, is returned at once and never starts a
/// host; so is another user's pipe at any other name, and another user's socket.
///
/// # Errors
///
/// [`ConnectError::Channel`] with [`ChannelError::Io`] of the kind of the error `start` returned,
/// [`ConnectError::NotRunning`] when no host answered within `wait` of the start, and any other
/// error of [`connect_checked`].
pub fn connect_or_start(
    base: &Endpoint,
    resolve: &dyn Fn() -> Endpoint,
    me: &Owner,
    check: &dyn ServerCheck,
    start: &dyn Fn() -> io::Result<()>,
    wait: Duration,
) -> Result<Conn, ConnectError> {
    let attempt = || {
        let endpoint = resolve();
        connect_checked(&endpoint, me, check).map_err(|e| {
            if counts_as_not_running(&e, &endpoint, base) {
                ConnectError::NotRunning
            } else {
                e
            }
        })
    };
    match attempt() {
        Err(ConnectError::NotRunning) => {}
        answered => return answered,
    }
    start().map_err(|e| ConnectError::Channel(ChannelError::Io(e.kind())))?;
    let deadline = Instant::now() + wait;
    loop {
        match attempt() {
            Err(ConnectError::NotRunning) => {}
            answered => return answered,
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ConnectError::NotRunning);
        }
        thread::sleep(left.min(RETRY_EVERY));
    }
}

/// How long [`connect_or_start`] waits between two tries.
const RETRY_EVERY: Duration = Duration::from_millis(100);

/// Whether `error`, from a try at `endpoint`, means that no host of this user answers, so that
/// one may be started: nothing listens, or `endpoint` is the pipe name `base` and another user
/// holds it (S19), seen as another owner or as a refused open or process read. Everything else is
/// a refusal, so another program, an older nika included, is never doubled (S10).
fn counts_as_not_running(error: &ConnectError, endpoint: &Endpoint, base: &Endpoint) -> bool {
    match error {
        ConnectError::NotRunning => true,
        ConnectError::NotNika(ServerCheckError::ForeignOwner)
        | ConnectError::Channel(
            ChannelError::Peer(io::ErrorKind::PermissionDenied)
            | ChannelError::Io(io::ErrorKind::PermissionDenied),
        ) => matches!(endpoint, Endpoint::Pipe(_)) && endpoint == base,
        ConnectError::NotNika(_) | ConnectError::Channel(_) => false,
    }
}

/// What `found` says about a program that must be `expected`: the same path passes, another path
/// is named in the refusal, and anything the OS would not say is never a pass.
fn exe_verdict(found: Result<PathBuf, ProcError>, expected: &Path) -> Result<(), ServerCheckError> {
    match found {
        Ok(exe) if exe == expected => Ok(()),
        Ok(exe) => Err(ServerCheckError::NotNika { exe: Some(exe) }),
        Err(ProcError::Gone | ProcError::Denied | ProcError::Unreadable) => {
            Err(ServerCheckError::Unreadable)
        }
    }
}

/// Whether the process `pid` is the host that started at `start`: it started then (the pair
/// names one process even when the OS reuses the id) and it runs `expected`.
///
/// A process that is gone, started at another time or runs another program is `Ok(false)`; its
/// program is not read when its start already differs. A refusal or an unusable answer of the OS
/// is [`ServerCheckError::Unreadable`]: nothing is known, which is not "no".
fn live_host(
    expected: &Path,
    pid: u32,
    start: ProcStart,
    start_of: impl Fn(u32) -> Result<ProcStart, ProcError>,
    exe_of: impl Fn(u32) -> Result<PathBuf, ProcError>,
) -> Result<bool, ServerCheckError> {
    match start_of(pid) {
        Ok(found) if found == start => {}
        Ok(_) | Err(ProcError::Gone) => return Ok(false),
        Err(ProcError::Denied | ProcError::Unreadable) => {
            return Err(ServerCheckError::Unreadable);
        }
    }
    match exe_of(pid) {
        Ok(exe) => Ok(exe == expected),
        Err(ProcError::Gone) => Ok(false),
        Err(ProcError::Denied | ProcError::Unreadable) => Err(ServerCheckError::Unreadable),
    }
}

/// The user of the process at the server end of `conn` must be `me`, and `check` must accept it.
fn check_server(conn: &Conn, me: &Owner, check: &dyn ServerCheck) -> Result<(), ConnectError> {
    let peer = conn.server_peer()?;
    if peer.owner != *me {
        return Err(ConnectError::NotNika(ServerCheckError::ForeignOwner));
    }
    check.check_peer(&peer).map_err(ConnectError::NotNika)
}

/// The socket file of a Unix endpoint must be a socket owned by `me`. It is read without following
/// a link: a link, a regular file and anything else is refused as not being the host's socket,
/// whoever owns it. A file that cannot be read is a channel error, never `NotRunning`.
#[cfg(unix)]
fn socket_file_is_mine(endpoint: &Endpoint, me: &Owner) -> Result<(), ConnectError> {
    let Endpoint::Unix(path) = endpoint else {
        return Ok(());
    };
    let meta = fs::symlink_metadata(path).map_err(|e| ChannelError::Io(e.kind()))?;
    if meta.file_type().is_socket() && Owner::Uid(meta.uid()) == *me {
        Ok(())
    } else {
        Err(ConnectError::NotNika(ServerCheckError::ForeignOwner))
    }
}

#[cfg(test)]
mod tests;
