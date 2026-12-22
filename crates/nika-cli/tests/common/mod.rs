//! What the tests that run the `nika` binary share: one temp folder for the whole environment of
//! the child, the child itself, and the host it starts (Ruling E: nothing here reads or writes the
//! user's real config or state).
//!
//! A test connects to the endpoint the host wrote to `host.json`, never to a computed one.

use std::collections::HashMap;
use std::env::consts::EXE_SUFFIX;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::proto::{ClientKind, HelloArgs, HelloReply, Proto};
use nika_platform::channel::{Conn, Endpoint};
use nika_platform::paths::Paths;
#[cfg(unix)]
use nika_platform::paths::{SocketFallback, unix_socket_path};
use nika_platform::process::HOST_ENV_KEEP;
use nika_platform::testing::TempDir;
use nika_platform::trust::{Untrusted, trusted_chain};
use nika_platform::user::current_owner;
use serde_json::{Value, from_slice};

pub(crate) type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// The longest a test waits for something the host has to do.
pub(crate) const DEADLINE: Duration = Duration::from_secs(5);

/// How often a wait looks again.
const POLL: Duration = Duration::from_millis(10);

/// The variable that names the home folder.
const HOME_VAR: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

/// The folder a [`Sandbox`] is made in: the first of the system temp folder and
/// `CARGO_TARGET_TMPDIR` whose chain of folders the current user alone controls. When neither is,
/// the error names each candidate and the first folder of its chain that was refused, which is
/// what a CI log needs to show.
fn trusted_parent() -> TestResult<PathBuf> {
    let owner = current_owner()?;
    let mut refused = Vec::new();
    for candidate in [
        std::env::temp_dir(),
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")),
    ] {
        match trusted_chain(&candidate, &owner) {
            Ok(()) => return Ok(candidate),
            Err(Untrusted::Folder(folder)) => refused.push(format!(
                "{} (refused at {})",
                candidate.display(),
                folder.display()
            )),
        }
    }
    Err(format!(
        "no folder to make the test's sandbox in is trusted (S12): {}",
        refused.join("; ")
    )
    .into())
}

/// A copy of `program` in `folder` (made if missing), named `name` with this OS's suffix for
/// programs, and checked to pass the folder-chain check (S12): an agent is handed it. A copy, not
/// a hard link: a link keeps the access rights of the original.
pub(crate) fn copy_program(program: &Path, folder: &Path, name: &str) -> TestResult<PathBuf> {
    fs::create_dir_all(folder)?;
    let copy = folder.join(format!("{name}{EXE_SUFFIX}"));
    fs::copy(program, &copy)?;
    trusted_chain(&copy, &current_owner()?)
        .map_err(|refused| format!("the copy is not trusted: {refused:?}"))?;
    Ok(copy)
}

/// Where a [`Sandbox`] on Windows keeps the `nika` it runs.
const PROGRAM_DIR: &str = "b";

/// A temp folder that holds the whole world of one test's host.
pub(crate) struct Sandbox {
    tmp: TempDir,
}

impl Sandbox {
    /// A new folder for the world of one test. Its parent is the first of the system temp folder
    /// and the target's temp folder that passes the folder-chain check (S12), because what an
    /// agent is handed must pass it too; the check refuses a world-writable `/tmp`.
    ///
    /// On Windows the sandbox holds its own copy of `nika`, with the stand-in for claude beside
    /// it: the target folder of a CI machine is on a drive where every signed-in user may delete,
    /// which the check rightly refuses.
    pub(crate) fn new() -> TestResult<Self> {
        let sandbox = Self {
            tmp: TempDir::new_in(&trusted_parent()?)?,
        };
        if cfg!(windows) {
            let folder = sandbox.root().join(PROGRAM_DIR);
            let nika = Path::new(env!("CARGO_BIN_EXE_nika"));
            copy_program(nika, &folder, "nika")?;
            // Built with `test-fakes` only, so a release build has nothing to copy.
            #[cfg(feature = "test-fakes")]
            {
                let claude = Path::new(env!("CARGO_BIN_EXE_fake-claude"));
                copy_program(claude, &folder, "fake-claude")?;
            }
        }
        Ok(sandbox)
    }

    /// The `nika` the tests of this folder run: the built one, on Windows the sandbox's copy.
    pub(crate) fn program(&self) -> PathBuf {
        if cfg!(windows) {
            let folder = self.root().join(PROGRAM_DIR);
            folder.join(format!("nika{EXE_SUFFIX}"))
        } else {
            PathBuf::from(env!("CARGO_BIN_EXE_nika"))
        }
    }

    /// The temp folder itself.
    pub(crate) fn root(&self) -> PathBuf {
        self.tmp.path().to_path_buf()
    }

    /// The state folder of the host.
    pub(crate) fn state_dir(&self) -> PathBuf {
        self.root().join("s").join("nika")
    }

    /// `<state>/run`, the folder of the lock, the socket and `host.json`. The names are short, so
    /// a socket path below it stays within the Unix limit.
    pub(crate) fn run_dir(&self) -> PathBuf {
        self.state_dir().join("run")
    }

    pub(crate) fn lock_path(&self) -> PathBuf {
        self.run_dir().join("host.lock")
    }

    pub(crate) fn host_json(&self) -> PathBuf {
        self.run_dir().join("host.json")
    }

    /// `nika` with `args` and an environment built from nothing.
    pub(crate) fn nika(&self, args: &[&str]) -> Command {
        self.command(&self.program(), args)
    }

    /// `program` with `args` and the environment of this folder.
    fn command(&self, program: &Path, args: &[&str]) -> Command {
        let root = self.root();
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .env(HOME_VAR, root.join("h"))
            .env("NIKA_CONFIG_DIR", root.join("c"))
            .env("XDG_CONFIG_HOME", root.join("x"))
            .env("XDG_STATE_HOME", root.join("s"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        #[cfg(windows)]
        if let Some(root_of_windows) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root_of_windows);
        }
        #[cfg(target_os = "linux")]
        command.env("XDG_RUNTIME_DIR", root.join("r"));
        command
    }

    /// `nika _host` with the test keys in `config`, once its folders are known to be the test's.
    pub(crate) fn host(&self, config: &str) -> TestResult<HostProcess> {
        self.host_from(&self.program(), config)
    }

    /// [`host`](Self::host), run from `program`: `nika` or a copy of it.
    pub(crate) fn host_from(&self, program: &Path, config: &str) -> TestResult<HostProcess> {
        self.assert_socket_inside()?;
        let mut command = self.command(program, &["_host", "--test-config", config]);
        let start = Instant::now();
        // Linux does not run a copy while a process that another test forked, as the copy was
        // written, still holds it open for writing.
        let child = loop {
            match command.spawn() {
                Err(e)
                    if e.kind() == ErrorKind::ExecutableFileBusy && start.elapsed() < DEADLINE =>
                {
                    thread::sleep(POLL);
                }
                spawned => break spawned?,
            }
        };
        Ok(HostProcess { child })
    }

    /// The record `host.json` holds now, or `None` while there is none.
    pub(crate) fn record(&self) -> TestResult<Option<HostRecord>> {
        match fs::read(self.host_json()) {
            Ok(bytes) => Ok(Some(HostRecord::parse(&bytes)?)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Waits until `host.json` names one of `pids`: one of two racing hosts has started.
    pub(crate) fn wait_for_one_of(&self, pids: [u32; 2]) -> TestResult<HostRecord> {
        let mut found = None;
        wait_until(DEADLINE, || {
            found = self.record()?.filter(|record| pids.contains(&record.pid));
            Ok(found.is_some())
        })?;
        let record = found.ok_or("no host.json")?;
        self.assert_inside(&record);
        Ok(record)
    }

    /// Waits until `host.json` names `host`, which is the moment it answers. A host that ends
    /// first is an error that carries its exit code and its stderr.
    pub(crate) fn wait_for(&self, host: &mut HostProcess) -> TestResult<HostRecord> {
        let start = Instant::now();
        loop {
            if let Some(record) = self.record()?.filter(|record| record.pid == host.pid()) {
                self.assert_inside(&record);
                return Ok(record);
            }
            if !host.running()? {
                let (status, stderr) = host.exit_within(DEADLINE)?;
                return Err(format!("the host ended: {status}: {stderr}").into());
            }
            if start.elapsed() > DEADLINE {
                return Err("the host wrote no host.json in time".into());
            }
            thread::sleep(POLL);
        }
    }

    /// Ruling E: on Unix the socket is inside the test's folder, so there was no fallback.
    pub(crate) fn assert_inside(&self, record: &HostRecord) {
        if cfg!(unix) {
            assert!(
                PathBuf::from(&record.endpoint).starts_with(self.root()),
                "the host listens outside the test folder"
            );
        }
    }

    /// Ruling E, before a host starts: a host that a `nika` of this environment starts keeps its
    /// state, and on Unix its socket, inside the test's folder. Gives that host's folders.
    #[allow(dead_code, reason = "only the tests that start a host need it")]
    pub(crate) fn assert_socket_inside(&self) -> TestResult<Paths> {
        // A started host gets only the variables `nika` keeps for it, so look at those.
        let command = self.nika(&[]);
        let env: HashMap<OsString, OsString> = command
            .get_envs()
            .filter(|(name, _)| HOST_ENV_KEEP.iter().any(|kept| OsStr::new(kept) == *name))
            .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
            .collect();
        let paths = Paths::resolve(&|name| env.get(OsStr::new(name)).cloned())?;
        assert!(paths.state.starts_with(self.root()));
        #[cfg(unix)]
        assert!(unix_socket_path(&paths, &SocketFallback::detect())?.starts_with(self.root()));
        Ok(paths)
    }
}

/// What `host.json` says.
pub(crate) struct HostRecord {
    pub(crate) pid: u32,
    pub(crate) start: u64,
    pub(crate) version: String,
    pub(crate) proto: (u64, u64),
    pub(crate) endpoint: String,
}

impl HostRecord {
    fn parse(bytes: &[u8]) -> TestResult<Self> {
        let value: Value = from_slice(bytes)?;
        let number = |value: &Value| value.as_u64().ok_or("not a number in host.json");
        let text = |value: &Value| value.as_str().map(str::to_owned).ok_or("not a text");
        Ok(Self {
            pid: u32::try_from(number(&value["pid"])?)?,
            start: number(&value["start"])?,
            version: text(&value["version"])?,
            proto: (number(&value["proto"][0])?, number(&value["proto"][1])?),
            endpoint: text(&value["endpoint"])?,
        })
    }

    /// The endpoint the host wrote.
    pub(crate) fn endpoint(&self) -> Endpoint {
        if cfg!(windows) {
            Endpoint::Pipe(self.endpoint.clone())
        } else {
            Endpoint::Unix(PathBuf::from(&self.endpoint))
        }
    }

    /// A connection that has said nothing yet. Its reads give up after [`DEADLINE`].
    pub(crate) fn connect(&self) -> TestResult<HostClient<Conn>> {
        let conn = Conn::connect(&self.endpoint())?;
        conn.set_read_timeout(Some(DEADLINE))?;
        Ok(HostClient::new(conn))
    }
}

/// Says hello with protocol `proto`, as the command line.
pub(crate) fn hello(
    client: &mut HostClient<Conn>,
    proto: Proto,
) -> Result<HelloReply, ClientError> {
    client.hello(&HelloArgs {
        proto,
        client: ClientKind::Cli,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        agent_token: None,
    })
}

/// A `nika` process a test started. Drop kills it, as a backstop.
pub(crate) struct HostProcess {
    child: Child,
}

impl HostProcess {
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Whether it has not ended yet.
    pub(crate) fn running(&mut self) -> TestResult<bool> {
        Ok(self.child.try_wait()?.is_none())
    }

    /// Waits for the process to end and returns how it ended and what it wrote to stderr.
    pub(crate) fn exit_within(&mut self, within: Duration) -> TestResult<(ExitStatus, String)> {
        let start = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait()? {
                break status;
            }
            if start.elapsed() > within {
                return Err(format!("the process still runs after {within:?}").into());
            }
            thread::sleep(POLL);
        };
        let mut stderr = String::new();
        if let Some(pipe) = self.child.stderr.as_mut() {
            pipe.read_to_string(&mut stderr)?;
        }
        Ok((status, stderr))
    }

    /// Waits for the process to end with code 0.
    pub(crate) fn exits_cleanly(&mut self) -> TestResult {
        let (status, stderr) = self.exit_within(DEADLINE)?;
        assert_eq!(status.code(), Some(0), "stderr: {stderr}");
        Ok(())
    }
}

impl Drop for HostProcess {
    fn drop(&mut self) {
        // Best effort: a test that already waited for the child gets an error here.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Waits until `ready` says so.
pub(crate) fn wait_until(
    within: Duration,
    mut ready: impl FnMut() -> TestResult<bool>,
) -> TestResult {
    let start = Instant::now();
    while !ready()? {
        if start.elapsed() > within {
            return Err(format!("not so within {within:?}").into());
        }
        thread::sleep(POLL);
    }
    Ok(())
}
