//! What a test needs to run a real host on the folders of its own temp folder, for `wire.rs` and
//! the link tests. This is what keeps such a host away from the user's files.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use nika_host::{DEFAULT_HOLD_TIMEOUT, HostConfig, Transport};
use nika_kernel::proto::PROTO;
use nika_platform::channel::Endpoint;
use nika_platform::paths::Paths;
use nika_platform::procinfo::own_exe_realpath;

fn paths(root: &Path) -> Paths {
    let state = root.join("s").join("nika");
    Paths {
        config: root.join("c").join("nika"),
        run: state.join("run"),
        state,
    }
}

/// Where the host of `root` listens. `pipe_prefix` starts the name of its pipe on Windows.
pub(crate) fn endpoint(root: &Path, pipe_prefix: &str) -> Endpoint {
    if cfg!(windows) {
        let name = root.file_name().unwrap_or_default().to_string_lossy();
        Endpoint::Pipe(format!(r"\\.\pipe\{pipe_prefix}-{name}"))
    } else {
        Endpoint::Unix(paths(root).run.join("host.sock"))
    }
}

pub(crate) fn config(root: &Path, pipe_prefix: &str) -> io::Result<HostConfig> {
    Ok(HostConfig {
        paths: paths(root),
        endpoint: endpoint(root, pipe_prefix),
        // A second end for a host whose test went away.
        idle_exit: Duration::from_secs(5),
        inode_check_every: Duration::from_secs(60),
        proto: PROTO,
        // The test is this same program, which makes it the verified app.
        app_exe: Some(own_exe_realpath()?),
        conn_idle: Duration::from_secs(60),
        hold_timeout: DEFAULT_HOLD_TIMEOUT,
        transport: Transport::H1,
        claude_dir: Some(root.join("claude")),
        seed_projects: Vec::new(),
        own_exe: None,
    })
}

/// This test binary again, to run the ignored test `helper` with `root` in `root_var`. Its
/// environment is cleared, and every folder a host looks for is below `root`.
pub(crate) fn command(root: &Path, helper: &str, root_var: &str) -> io::Result<Command> {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["--ignored", "--exact", helper, "--nocapture"])
        .env_clear()
        .env(root_var, root)
        .env(home, root.join("h"))
        .env("TMPDIR", root.join("t"))
        .env("NIKA_CONFIG_DIR", root.join("c"))
        .env("XDG_STATE_HOME", root.join("s"))
        .env("CLAUDE_CONFIG_DIR", root.join("claude"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // A Windows process started with no environment at all may fail to load its libraries.
    #[cfg(windows)]
    if let Some(system) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", system);
    }
    Ok(command)
}
