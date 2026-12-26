//! Where the host is: the one place the command line and the desktop app take it from. It says
//! where the host listens, who may answer there and how one is started.
//!
//! The host that answers is checked before anything is sent: it must run for this user and be the
//! program a host here is started from ([`SiblingExeCheck`], the check the host itself uses).

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(windows)]
use crate::channel::resolve_pipe_name;
use crate::channel::{
    Conn, ConnectError, Endpoint, SiblingExeCheck, connect_checked, connect_or_start,
};
#[cfg(windows)]
use crate::paths::pipe_base_name;
use crate::paths::{Paths, PathsError};
#[cfg(unix)]
use crate::paths::{SocketFallback, unix_socket_path};
use crate::private_fs::FsError;
use crate::process::{HOST_ENV_KEEP, spawn_detached};
use crate::procinfo::own_exe_realpath;
use crate::user::{Owner, current_owner};

/// Why it cannot be told where the host is. `Display` gives fixed words, numbers and error
/// kinds, never a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceError {
    /// The path of this program cannot be read.
    OwnPath(io::ErrorKind),
    /// nika's folders cannot be computed.
    Folders(PathsError),
    /// The user cannot be read.
    User(io::ErrorKind),
    /// The place the host listens at cannot be named.
    Endpoint(EndpointFault),
    /// There is no `nika` program beside the one that asked.
    NoProgram,
}

impl fmt::Display for PlaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OwnPath(kind) => write!(f, "cannot read the path of this program: {kind}"),
            Self::Folders(error) => error.fmt(f),
            Self::User(kind) => write!(f, "cannot read who you are: {kind}"),
            Self::Endpoint(fault) => fault.fmt(f),
            Self::NoProgram => f.write_str("the nika program is not beside this program"),
        }
    }
}

impl std::error::Error for PlaceError {}

/// Why the endpoint of a host cannot be named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointFault {
    /// No socket path fits.
    Paths(PathsError),
    /// (Windows) The user's identity cannot be read.
    Owner(FsError),
    /// (Windows) The user's identity is not a security id.
    NotASid,
}

impl fmt::Display for EndpointFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Paths(error) => error.fmt(f),
            Self::Owner(error) => error.fmt(f),
            Self::NotASid => write!(f, "channel error: {}", io::ErrorKind::Unsupported),
        }
    }
}

/// Where the host of `paths` listens: the one place that decides it, for the host and for every
/// client. On Unix the socket is in the run folder, or in a private fallback folder when that path
/// is too long.
///
/// # Errors
///
/// [`EndpointFault::Paths`] when no path fits.
#[cfg(unix)]
pub fn endpoint_for(paths: &Paths) -> Result<Endpoint, EndpointFault> {
    let socket =
        unix_socket_path(paths, &SocketFallback::detect()).map_err(EndpointFault::Paths)?;
    Ok(Endpoint::Unix(socket))
}

/// Where the host of `paths` listens: the one place that decides it, for the host and for every
/// client. The pipe is named for the user.
///
/// # Errors
///
/// [`EndpointFault::Owner`] when the user's identity cannot be read, [`EndpointFault::NotASid`]
/// when it is not a security id.
#[cfg(all(windows, not(feature = "test-fakes")))]
pub fn endpoint_for(_paths: &Paths) -> Result<Endpoint, EndpointFault> {
    let owner = current_owner().map_err(|e| EndpointFault::Owner(FsError::from(e)))?;
    match owner {
        Owner::Sid(sid) => Ok(Endpoint::Pipe(pipe_base_name(&sid))),
        Owner::Uid(_) => Err(EndpointFault::NotASid),
    }
}

/// Where the host of `paths` listens: the one place that decides it, for the host and for every
/// client. A test build names the pipe for the state folder: the release name is one for the
/// whole user, so tests that run beside each other (or beside a real host) would meet.
///
/// # Errors
///
/// None; the signature is the one of the release build.
#[cfg(all(windows, feature = "test-fakes"))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "every build of this function has the same signature"
)]
pub fn endpoint_for(paths: &Paths) -> Result<Endpoint, EndpointFault> {
    Ok(Endpoint::Pipe(pipe_base_name(&format!(
        "test:{}",
        paths.state.display()
    ))))
}

/// The host of this environment's folders: where it listens and what says it is the host.
#[derive(Debug)]
pub struct HostPlace {
    /// The program a host here runs.
    exe: PathBuf,
    paths: Paths,
    /// The user a host here runs for.
    me: Owner,
    /// Where the host listens when nothing else holds that name.
    base: Endpoint,
    /// The check a host passes before anything is sent to it.
    check: SiblingExeCheck,
}

impl HostPlace {
    /// The place of a host that runs this program: what the command line uses. Starts and connects
    /// to nothing.
    ///
    /// # Errors
    ///
    /// [`PlaceError`] for what cannot be read.
    pub fn of_this_program() -> Result<Self, PlaceError> {
        let exe = own_exe_realpath().map_err(|e| PlaceError::OwnPath(e.kind()))?;
        let paths = Paths::from_process_env().map_err(PlaceError::Folders)?;
        Self::at(exe, paths)
    }

    /// The place of a host that runs the `nika` program in the folder of `own`, the real path of
    /// this program: what the desktop app uses. Nowhere else is looked in. Starts and connects to
    /// nothing.
    ///
    /// # Errors
    ///
    /// [`PlaceError::NoProgram`] when `own` names no folder or there is no regular file `nika`
    /// in it, else [`PlaceError`] for what cannot be read.
    pub fn beside(own: &Path) -> Result<Self, PlaceError> {
        let exe = program_beside(own).ok_or(PlaceError::NoProgram)?;
        let paths = Paths::from_process_env().map_err(PlaceError::Folders)?;
        Self::at(exe, paths)
    }

    /// The place of a host that runs `exe` for the folders `paths`.
    fn at(exe: PathBuf, paths: Paths) -> Result<Self, PlaceError> {
        let me = current_owner().map_err(|e| PlaceError::User(e.kind()))?;
        let base = endpoint_for(&paths).map_err(PlaceError::Endpoint)?;
        let check = SiblingExeCheck::new(exe.clone());
        Ok(Self {
            exe,
            paths,
            me,
            base,
            check,
        })
    }

    /// The folders of this place.
    #[must_use]
    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// The user a host here runs for.
    #[must_use]
    pub fn me(&self) -> &Owner {
        &self.me
    }

    /// Where the host listens when nothing else holds that name.
    #[must_use]
    pub fn base(&self) -> &Endpoint {
        &self.base
    }

    /// The check a host passes before anything is sent to it.
    #[must_use]
    pub fn check(&self) -> &SiblingExeCheck {
        &self.check
    }

    /// Where the host listens now: on Windows the pipe it recorded, when it had to take another
    /// name than [`base`](Self::base) (S19).
    #[cfg(windows)]
    #[must_use]
    pub fn endpoint(&self) -> Endpoint {
        match &self.base {
            Endpoint::Pipe(name) => {
                Endpoint::Pipe(resolve_pipe_name(name, &self.paths.run, &self.me))
            }
            Endpoint::Unix(_) => self.base.clone(),
        }
    }

    /// Where the host listens now: only a Windows pipe can have another name than
    /// [`base`](Self::base).
    #[cfg(not(windows))]
    #[must_use]
    pub fn endpoint(&self) -> Endpoint {
        self.base.clone()
    }

    /// Starts a host: the program of this place, with `_host`, detached.
    ///
    /// # Errors
    ///
    /// The OS error of the start.
    pub fn start(&self) -> io::Result<()> {
        spawn_detached(&self.exe, &["_host"], HOST_ENV_KEEP)
    }

    /// Connects to the host that runs, and checks who it is. Starts none.
    ///
    /// # Errors
    ///
    /// The errors of [`connect_checked`].
    pub fn connect(&self) -> Result<Conn, ConnectError> {
        connect_checked(&self.endpoint(), &self.me, &self.check)
    }

    /// [`connect`](Self::connect), and when no host answers, starts one and tries again for
    /// `wait`.
    ///
    /// # Errors
    ///
    /// The errors of [`connect_or_start`].
    pub fn connect_or_start(&self, wait: Duration) -> Result<Conn, ConnectError> {
        connect_or_start(
            &self.base,
            &|| self.endpoint(),
            &self.me,
            &self.check,
            &|| self.start(),
            wait,
        )
    }
}

/// The real path of the regular file `nika` in the folder of `own`, when `own` is an absolute path
/// (a relative one would be looked for from the current folder).
fn program_beside(own: &Path) -> Option<PathBuf> {
    if !own.is_absolute() {
        return None;
    }
    let name = format!("nika{}", std::env::consts::EXE_SUFFIX);
    let real = std::fs::canonicalize(own.parent()?.join(name)).ok()?;
    real.is_file().then_some(real)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    #[cfg(any(unix, feature = "test-fakes"))]
    use crate::channel::ChannelError;
    use crate::testing::TempDir;

    /// The file name of the `nika` program on this OS.
    fn program() -> String {
        format!("nika{}", std::env::consts::EXE_SUFFIX)
    }

    /// Folders of their own below `root`.
    fn paths_in(root: &Path) -> Paths {
        Paths {
            config: root.join("config"),
            state: root.join("state"),
            run: root.join("state").join("run"),
        }
    }

    #[test]
    fn pos_the_host_of_the_app_is_nika_beside_it() {
        let temp = TempDir::new().unwrap();
        let app = temp.path().join("nika-app");
        fs::write(&app, "").unwrap();
        fs::write(temp.path().join(program()), "").unwrap();

        let place = HostPlace::beside(&app).unwrap();

        assert_eq!(
            place.exe,
            fs::canonicalize(temp.path().join(program())).unwrap()
        );
    }

    #[test]
    fn neg_no_nika_beside_the_app() {
        let temp = TempDir::new().unwrap();
        let app = temp.path().join("nika-app");
        let no_program = || HostPlace::beside(&app).map(|_| ());

        assert_eq!(no_program(), Err(PlaceError::NoProgram));

        fs::create_dir(temp.path().join(program())).unwrap();
        assert_eq!(no_program(), Err(PlaceError::NoProgram));

        #[cfg(unix)]
        {
            fs::remove_dir(temp.path().join(program())).unwrap();
            std::os::unix::fs::symlink(temp.path().join("gone"), temp.path().join(program()))
                .unwrap();
            assert_eq!(no_program(), Err(PlaceError::NoProgram));
        }
    }

    #[test]
    fn neg_a_program_path_with_no_folder_looks_nowhere() {
        // A bare name would be looked for in the current folder.
        for own in ["nika-app", ""] {
            assert_eq!(
                HostPlace::beside(Path::new(own)).map(|_| ()),
                Err(PlaceError::NoProgram),
                "{own:?}"
            );
        }
    }

    // On Windows only a test build names the pipe for the state folder.
    #[cfg(any(unix, feature = "test-fakes"))]
    #[test]
    fn pos_both_ends_name_the_same_endpoint() {
        let temp = TempDir::new().unwrap();
        let one = paths_in(&temp.path().join("a"));
        let two = paths_in(&temp.path().join("b"));

        assert_eq!(endpoint_for(&one), endpoint_for(&one));
        assert_ne!(endpoint_for(&one), endpoint_for(&two));
    }

    #[cfg(any(unix, feature = "test-fakes"))]
    #[test]
    fn neg_a_connect_starts_nothing() {
        let temp = TempDir::new().unwrap();
        let paths = paths_in(temp.path());
        let place = HostPlace::at(temp.path().join(program()), paths).unwrap();

        assert_eq!(place.connect().map(|_| ()), Err(ConnectError::NotRunning));
        assert!(!place.paths().run.exists());
    }

    #[cfg(any(unix, feature = "test-fakes"))]
    #[test]
    fn neg_a_host_that_cannot_be_started_is_said() {
        let temp = TempDir::new().unwrap();
        let paths = paths_in(temp.path());
        let place = HostPlace::at(temp.path().join(program()), paths).unwrap();

        let none = place.connect_or_start(Duration::ZERO).map(|_| ());

        assert_eq!(
            none,
            Err(ConnectError::Channel(ChannelError::Io(
                io::ErrorKind::NotFound
            )))
        );
    }

    #[cfg(unix)]
    #[test]
    fn neg_a_socket_path_that_is_too_long_is_said_in_the_same_words() {
        let paths = paths_in(&Path::new("/").join("x".repeat(120)));
        let error = unix_socket_path(&paths, &SocketFallback { runtime_dir: None }).unwrap_err();

        assert_eq!(
            PlaceError::Endpoint(EndpointFault::Paths(error)).to_string(),
            "the socket path is 141 bytes, over the limit of 100; run \"nika doctor\" to see why"
        );
    }

    #[test]
    fn neg_every_other_failure_is_said_in_the_commands_words() {
        let denied = io::ErrorKind::PermissionDenied;
        for (error, words) in [
            (
                PlaceError::OwnPath(denied),
                "cannot read the path of this program: permission denied",
            ),
            (
                PlaceError::User(denied),
                "cannot read who you are: permission denied",
            ),
            (
                PlaceError::Folders(PathsError::NotUtf8),
                "the path is not valid UTF-8",
            ),
            (
                PlaceError::Endpoint(EndpointFault::Owner(FsError::Link)),
                "the path is a link",
            ),
            (
                PlaceError::Endpoint(EndpointFault::NotASid),
                "channel error: unsupported",
            ),
            (
                PlaceError::NoProgram,
                "the nika program is not beside this program",
            ),
        ] {
            assert_eq!(error.to_string(), words);
        }
    }
}
