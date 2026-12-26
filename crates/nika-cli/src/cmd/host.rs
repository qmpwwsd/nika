//! `nika _host`: be the one host of this user's state folder until it is idle.

use std::io;

use nika_host::{HostConfig, HostError, RunOutcome, default_app_exe, run as run_host};
use nika_platform::channel::SiblingExeCheck;
use nika_platform::host_place::{EndpointFault, endpoint_for};
use nika_platform::paths::Paths;
use nika_platform::procinfo::own_exe_realpath;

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
    let endpoint = endpoint_for(&paths).map_err(host_error)?;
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

/// The host's own error for an endpoint that cannot be named, with the same words.
fn host_error(fault: EndpointFault) -> HostError {
    match fault {
        EndpointFault::Paths(e) => HostError::Paths(e),
        EndpointFault::Owner(e) => HostError::Fs(e),
        EndpointFault::NotASid => HostError::Channel(io::ErrorKind::Unsupported),
    }
}

#[cfg(test)]
mod tests {
    use nika_platform::paths::PathsError;
    use nika_platform::private_fs::FsError;

    use super::*;

    #[test]
    fn neg_an_endpoint_fault_keeps_its_words_as_a_host_error() {
        for fault in [
            EndpointFault::Paths(PathsError::NoHome),
            EndpointFault::Owner(FsError::Link),
            EndpointFault::NotASid,
        ] {
            assert_eq!(host_error(fault).to_string(), fault.to_string());
        }
    }
}
