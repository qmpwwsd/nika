//! `nika _host`: be the one host of this user's state folder until it is idle.

#[cfg(all(windows, not(feature = "test-fakes")))]
use std::io;

use nika_host::{HostConfig, HostError, RunOutcome, default_app_exe, run as run_host};
use nika_platform::channel::{Endpoint, SiblingExeCheck};
use nika_platform::paths::Paths;
#[cfg(all(windows, not(feature = "test-fakes")))]
use nika_platform::paths::pipe_base_name;
#[cfg(unix)]
use nika_platform::paths::{SocketFallback, unix_socket_path};
#[cfg(all(windows, not(feature = "test-fakes")))]
use nika_platform::private_fs::FsError;
use nika_platform::procinfo::own_exe_realpath;
#[cfg(all(windows, not(feature = "test-fakes")))]
use nika_platform::user::{Owner, current_owner};

use crate::args::Timing;
use crate::{exit, out};

/// Runs the host and returns the exit code. A host that finds another one running has done its
/// job, so it ends with 0 too.
pub(crate) fn run(timing: Timing) -> u8 {
    let own = match own_exe_realpath() {
        Ok(path) => path,
        Err(e) => {
            out::error(format_args!(
                "cannot read the path of this program: {}",
                e.kind()
            ));
            return exit::RUNTIME;
        }
    };
    match host(timing, SiblingExeCheck::new(own)) {
        Ok(RunOutcome::Exited | RunOutcome::AnotherHostRunning) => exit::OK,
        Err(error) => {
            out::error(format_args!("{error}"));
            exit::RUNTIME
        }
    }
}

/// Runs a host for this environment's folders, with `check` to tell whether a host still runs.
fn host(timing: Timing, check: SiblingExeCheck) -> Result<RunOutcome, HostError> {
    let paths = Paths::from_process_env()?;
    let endpoint = endpoint_for(&paths)?;
    let config = HostConfig {
        paths,
        endpoint,
        idle_exit: timing.idle_exit,
        inode_check_every: timing.inode_check_every,
        proto: timing.proto,
        app_exe: timing.app_exe.or_else(default_app_exe),
        conn_idle: timing.conn_idle,
        hold_timeout: timing.hold_timeout,
        transport: timing.transport,
        claude_dir: None,
        #[cfg(feature = "test-fakes")]
        seed_projects: timing.projects,
        #[cfg(feature = "test-fakes")]
        own_exe: None,
    };
    run_host(config, Box::new(check))
}

/// Where the host of `paths` listens: the one place that decides it, for the host and for every
/// client. On Unix the socket is in the run folder, or in a private fallback folder when that path
/// is too long.
///
/// # Errors
///
/// No path fits, or (Windows) the user's identity cannot be read.
#[cfg(unix)]
pub(crate) fn endpoint_for(paths: &Paths) -> Result<Endpoint, HostError> {
    let socket = unix_socket_path(paths, &SocketFallback::detect())?;
    Ok(Endpoint::Unix(socket))
}

/// Where the host of `paths` listens: the one place that decides it, for the host and for every
/// client. The pipe is named for the user.
///
/// # Errors
///
/// The user's identity cannot be read.
#[cfg(all(windows, not(feature = "test-fakes")))]
pub(crate) fn endpoint_for(_paths: &Paths) -> Result<Endpoint, HostError> {
    match current_owner().map_err(FsError::from)? {
        Owner::Sid(sid) => Ok(Endpoint::Pipe(pipe_base_name(&sid))),
        Owner::Uid(_) => Err(HostError::Channel(io::ErrorKind::Unsupported)),
    }
}

/// Where the host of `paths` listens: the one place that decides it, for the host and for every
/// client. A test build names the pipe for the state folder.
///
/// # Errors
///
/// None; the signature is the one of the release build.
#[cfg(all(windows, feature = "test-fakes"))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "every build of this function has the same signature"
)]
pub(crate) fn endpoint_for(paths: &Paths) -> Result<Endpoint, HostError> {
    Ok(Endpoint::Pipe(crate::cmd::host_fakes::pipe_base(paths)))
}
