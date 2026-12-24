//! Sessions, guards, spawn and limits, hooks, stores and the local channel server.
#![forbid(unsafe_code)]

mod compose;
mod features;
mod shared;

use std::convert::Infallible;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

#[cfg(feature = "test-fakes")]
use nika_kernel::ids::ProjectKey;
use nika_kernel::proto::Proto;
use nika_platform::channel::{Endpoint, Listener, ServerCheck};
use nika_platform::paths::{Paths, PathsError};
use nika_platform::private_fs::FsError;
use nika_platform::user::Owner;

pub use features::host::HardeningError;

/// How long a connection that is not the verified app's may send nothing before the host closes
/// it, unless the host is given another time.
pub const DEFAULT_CONN_IDLE: Duration = Duration::from_secs(60);

/// How long a held permission request waits before the host lets it go with an empty answer,
/// unless the host is given another time: what Claude itself waits for the hook (spec 3.7).
pub const DEFAULT_HOLD_TIMEOUT: Duration = features::hooks::HOLD_TIMEOUT;

/// What a host runs with.
#[derive(Debug, Clone)]
pub struct HostConfig {
    /// nika's folders.
    pub paths: Paths,
    /// Where the host listens. A Windows pipe name is the base name: when it is taken the host
    /// binds a suffixed one.
    pub endpoint: Endpoint,
    /// How long the host stays up with no connection open and no live agent: a live agent keeps
    /// it up.
    pub idle_exit: Duration,
    /// How often the host looks whether its lock and its socket are still at their paths.
    pub inode_check_every: Duration,
    /// The protocol the host announces in `hello` and in `host.json`. Only tests give another
    /// than [`PROTO`](nika_kernel::proto::PROTO).
    pub proto: Proto,
    /// The program a client has to run to be the verified app, as a real path:
    /// [`default_app_exe`], which only tests replace. `None` when no app is installed, and then no
    /// client is the verified app.
    pub app_exe: Option<PathBuf>,
    /// How long a connection may send nothing before the host closes it, unless it is the
    /// verified app's. [`serve`] takes [`DEFAULT_CONN_IDLE`].
    pub conn_idle: Duration,
    /// How long a held permission request waits before the host lets it go: [`DEFAULT_HOLD_TIMEOUT`]
    /// unless a test gives a shorter time. [`serve`] starts no hook listener, so it holds no
    /// request and takes no such time.
    pub hold_timeout: Duration,
    /// How the hooks of the agents the host starts reach it.
    pub transport: Transport,
    /// Claude's folder, for a test with a synthetic one. `None` is the folder `CLAUDE_CONFIG_DIR`
    /// names, else `.claude` in the home folder. With a folder given here the host also reads no
    /// scratchpad of the machine.
    pub claude_dir: Option<PathBuf>,
    /// Projects a test puts in the host's list at its start, by key, with the folder of each. Only
    /// a build for tests has this.
    #[cfg(feature = "test-fakes")]
    pub seed_projects: Vec<(ProjectKey, PathBuf)>,
    /// The program the host takes for its own when it starts an agent, so that a test can give one
    /// in a folder of its own; `None` is the running program. Only a build for tests has this.
    #[cfg(feature = "test-fakes")]
    pub own_exe: Option<PathBuf>,
}

/// How the hooks of an agent reach the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Transport {
    /// Over HTTP to the host's listener on the loopback (`H1`).
    #[default]
    H1,
    /// Through a command that runs the host's own `nika` (`H2`).
    H2,
}

/// The desktop app that belongs to this program: the real path of `nika-app` (`nika-app.exe` on
/// Windows) in the folder of the program's own real path.
///
/// `None` when no such file resolves, as in an install of the command line alone, or when the
/// program's own path cannot be read.
#[must_use]
pub fn default_app_exe() -> Option<PathBuf> {
    compose::default_app_exe()
}

/// How a [`run`] that worked ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOutcome {
    /// The host stayed idle for its limit, or the app shut it down, and left.
    Exited,
    /// Another host has the place: this one never served, or gave way.
    AnotherHostRunning,
}

/// Why a host could not run, or stopped. No variant holds text of the OS or a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    /// A folder or the socket path could not be computed.
    Paths(PathsError),
    /// A private folder or file could not be used.
    Fs(FsError),
    /// nika's config folder or state folder could not be made private.
    Folders(FsError),
    /// The channel could not be bound or served.
    Channel(io::ErrorKind),
    /// The log could not be opened.
    Log(FsError),
    /// The host process could not be hardened, so nothing was claimed or bound.
    Hardening(HardeningError),
    /// The hook listener could not be bound or started. The host does not serve then: an agent
    /// would be given hook URLs for a port that nobody listens on.
    Hooks(io::ErrorKind),
    /// A project a test seeds the host with could not be listed under its key.
    #[cfg(feature = "test-fakes")]
    BadSeed(ProjectKey),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Paths(error) => write!(f, "{error}"),
            Self::Fs(error) => write!(f, "{error}"),
            Self::Folders(FsError::BadName) => f.write_str(
                "nika folders: a folder cannot be used (a network path, a part that is . or .., \
                 or a path that is too long); check NIKA_CONFIG_DIR, XDG_CONFIG_HOME, \
                 XDG_STATE_HOME and USERPROFILE",
            ),
            Self::Folders(error) => write!(f, "nika folders: {error}"),
            Self::Channel(kind) => write!(f, "channel error: {kind}"),
            Self::Log(error) => write!(f, "log error: {error}"),
            Self::Hardening(error) => write!(f, "{error}"),
            Self::Hooks(kind) => write!(f, "hook listener error: {kind}"),
            #[cfg(feature = "test-fakes")]
            Self::BadSeed(key) => write!(
                f,
                "test seed {} does not match, or its folder was refused",
                key.as_str()
            ),
        }
    }
}

impl std::error::Error for HostError {}

impl From<PathsError> for HostError {
    fn from(error: PathsError) -> Self {
        Self::Paths(error)
    }
}

impl From<FsError> for HostError {
    fn from(error: FsError) -> Self {
        Self::Fs(error)
    }
}

impl From<HardeningError> for HostError {
    fn from(error: HardeningError) -> Self {
        Self::Hardening(error)
    }
}

/// Runs a host, on the calling thread, until it has idled for [`HostConfig::idle_exit`], the
/// verified app has shut it down or it has to give way.
///
/// The host first hardens its own process (S3, `nika_platform::hardening`). It then makes its
/// config and state folders private, claims its state folder (private folders, `host.lock`, a
/// `host.json` that names no live host, `check` deciding that), listens, writes `host.json`, and
/// serves as [`serve`] does. It takes again a lock or a socket that was moved away. An allowed
/// `shutdown` is answered first and then ends the run, whoever is still connected. On the way out
/// it removes its socket and its `host.json`. It never ends the process: that is the caller's job,
/// and the threads that still wait for clients end with it, as do the connections that are still
/// open.
///
/// # Errors
///
/// [`HostError`] when the process cannot be hardened (nothing is then claimed or bound: the host
/// makes only the folder of the logs and `host.log`, with one `hardening_failed` line in it, and
/// gives the same error if even that log cannot be opened), when a top folder cannot be made
/// private, or when the claim cannot be made or can no longer be held.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the host owns its configuration and its check"
)]
pub fn run(config: HostConfig, check: Box<dyn ServerCheck>) -> Result<RunOutcome, HostError> {
    compose::run(&config, check.as_ref())
}

/// Serves the host's channel on the calling thread, for ever.
///
/// Every client that connects to `listener` gets a thread of its own, and its frames go through the
/// host's stage pipeline. A connection whose peer runs as a user other than `owner` is dropped
/// before a frame is read. A failure with one client, whether its accept, its frames or its
/// thread, ends that connection only. The function never returns: the host stops by ending its
/// process.
#[allow(
    clippy::must_use_candidate,
    reason = "the function never returns, so there is no value to use"
)]
pub fn serve(listener: &Listener, owner: &Owner) -> Infallible {
    compose::serve(listener, owner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_a_folder_path_that_cannot_be_used_says_what_to_check() {
        assert_eq!(
            HostError::Folders(FsError::BadName).to_string(),
            "nika folders: a folder cannot be used (a network path, a part that is . or .., \
             or a path that is too long); check NIKA_CONFIG_DIR, XDG_CONFIG_HOME, \
             XDG_STATE_HOME and USERPROFILE"
        );
    }

    #[test]
    fn neg_any_other_folder_error_shows_the_error_itself() {
        for error in [FsError::Link, FsError::ForeignOwner, FsError::NotADir] {
            assert_eq!(
                HostError::Folders(error).to_string(),
                format!("nika folders: {error}")
            );
        }
    }
}
