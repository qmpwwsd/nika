//! The commands of `nika` that people type, run as processes: `--version`, `help` and `status`.
//! `status` starts a host when none answers. Every host and every file lives in the test's own
//! temp folder (see `common`).
//!
//! Most runs write to files, so a host that kept a handle of its starter could hang no test. The
//! one test that reads pipes, with a deadline, shows that the host keeps none.

#[allow(dead_code, reason = "this test uses only a part of the shared helper")]
mod common;

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use nika_kernel::proto::PROTO;
#[cfg(windows)]
use nika_platform::channel::{Endpoint, Listener};
use nika_platform::paths::Paths;
#[cfg(windows)]
use nika_platform::paths::pipe_base_name;
#[cfg(unix)]
use nika_platform::paths::{SocketFallback, unix_socket_path};
#[cfg(windows)]
use nika_platform::private_fs::{ensure_private_dir, write_private_atomic};
#[cfg(windows)]
use nika_platform::user::current_owner;

use common::{DEADLINE, Sandbox, TestResult, hello, wait_until};

/// The longest a `nika` command may run: the command itself waits at most 5 s for a host.
const COMMAND_DEADLINE: Duration = Duration::from_secs(10);

/// How long a host must be seen not to appear before a test believes that none was started.
const SETTLE: Duration = Duration::from_millis(500);

/// The one line of a usage error.
const USAGE_LINE: &str = "nika: usage: nika <status [--json] | spawn <name> <model> <brief> | \
                          attach <name> | projects <list [--json] | add <dir> | remove <key>> | \
                          help | --version>\n";

/// What `nika` says when the process that answers is not this nika, and what it adds.
const NOT_THIS_NIKA: &str = "is not this nika";
const OTHER_INSTALL: &str =
    "if another nika install or version runs a host, it exits after 60 s idle";

/// What a finished `nika` left behind.
struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Runs `nika` with `args` to its end, within [`COMMAND_DEADLINE`].
fn run(sandbox: &Sandbox, args: &[&str]) -> TestResult<Ran> {
    let stdout = sandbox.root().join("stdout");
    let stderr = sandbox.root().join("stderr");
    let mut child = sandbox
        .nika(args)
        .stdout(File::create(&stdout)?)
        .stderr(File::create(&stderr)?)
        .spawn()?;
    if let Err(late) = wait_until(COMMAND_DEADLINE, || Ok(child.try_wait()?.is_some())) {
        child.kill()?;
        child.wait()?;
        return Err(late);
    }
    Ok(Ran {
        code: child.wait()?.code(),
        stdout: fs::read_to_string(&stdout)?,
        stderr: fs::read_to_string(&stderr)?,
    })
}

/// Listens where the host of the folders `host` would, as a program that is not nika, and tells
/// what the one client that connects says before it closes.
#[cfg(unix)]
fn fake_listener(host: &Paths) -> TestResult<Receiver<io::Result<Vec<u8>>>> {
    use std::os::unix::net::UnixListener;

    let listener = UnixListener::bind(unix_socket_path(host, &SocketFallback::detect())?)?;
    let (heard, told) = mpsc::channel();
    thread::spawn(move || {
        let said = listener.accept().and_then(|(mut conn, _)| {
            let mut all = Vec::new();
            conn.read_to_end(&mut all).map(|_| all)
        });
        drop(heard.send(said));
    });
    Ok(told)
}

/// Listens where the host of the folders `host` would, as a program that is not nika, and tells
/// what the one client that connects says before it closes.
#[cfg(windows)]
fn fake_listener(host: &Paths) -> TestResult<Receiver<io::Result<Vec<u8>>>> {
    // The name a test build of `nika` uses for this state folder.
    let name = pipe_base_name(&format!("test:{}", host.state.display()));
    let listener = Listener::bind(&Endpoint::Pipe(name))?;
    let (heard, told) = mpsc::channel();
    thread::spawn(move || {
        let said = listener
            .accept()
            .map_err(|e| io::Error::other(e.to_string()))
            .and_then(|mut accepted| {
                let mut all = Vec::new();
                accepted.conn.read_to_end(&mut all).map(|_| all)
            });
        drop(heard.send(said));
    });
    Ok(told)
}

/// Makes `link` lead to the folder `target`. Windows needs the right to make links, which CI
/// runners have: a test that cannot make one fails, it is never skipped.
fn link_to_dir(target: &Path, link: &Path) -> TestResult {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link)?;
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(target, link)?;
    Ok(())
}

#[test]
fn pos_version_prints_the_package_version() -> TestResult {
    let sandbox = Sandbox::new()?;
    let ran = run(&sandbox, &["--version"])?;
    assert_eq!(ran.code, Some(0), "stderr: {}", ran.stderr);
    assert_eq!(ran.stdout, format!("nika {}\n", env!("CARGO_PKG_VERSION")));
    assert_eq!(ran.stderr, "");
    assert!(!sandbox.state_dir().exists(), "--version starts nothing");
    Ok(())
}

#[test]
fn pos_help_lists_the_e1_commands() -> TestResult {
    let sandbox = Sandbox::new()?;
    let ran = run(&sandbox, &["help"])?;
    assert_eq!(ran.code, Some(0), "stderr: {}", ran.stderr);
    for command in ["status [--json]", "help", "--version"] {
        assert!(
            ran.stdout.contains(command),
            "{command} in {:?}",
            ran.stdout
        );
    }
    // `_host` is for nika itself, not for people.
    assert!(!ran.stdout.contains("_host"), "{:?}", ran.stdout);
    assert_eq!(ran.stderr, "");
    assert!(!sandbox.state_dir().exists(), "help starts nothing");
    Ok(())
}

/// What `nika help` printed before its lines came from the command table.
const HELP_TEXT: &str = "\
nika: the agents of this machine, from a terminal

usage:
  nika status [--json]   list the agents; starts the host when none runs
  nika spawn <name> <model> <brief>
                         start an agent in the project of this folder;
                         <brief> is a file, or - to read stdin
  nika attach <name>     show the running agent <name> of this folder's project in this
                         terminal and type to it; Ctrl-] leaves, the agent goes on
  nika projects list [--json]
                         list the projects nika knows
  nika projects add <dir>
                         add a folder as a project
  nika projects remove <key>
                         take a project off the list; its folder stays
  nika help              show this text
  nika --version         show the version
";

#[test]
fn pos_help_is_the_same_text_byte_for_byte() -> TestResult {
    let sandbox = Sandbox::new()?;
    let ran = run(&sandbox, &["help"])?;
    assert_eq!(ran.code, Some(0), "stderr: {}", ran.stderr);
    assert_eq!(ran.stdout, HELP_TEXT);
    Ok(())
}

/// The command gets no terminal: its stdin is null and its output goes to files.
#[test]
fn neg_attach_without_a_terminal_is_refused_and_starts_nothing() -> TestResult {
    let sandbox = Sandbox::new()?;
    let ran = run(&sandbox, &["attach", "demo"])?;
    assert_eq!(ran.code, Some(3), "stderr: {}", ran.stderr);
    assert_eq!(ran.stdout, "");
    assert_eq!(ran.stderr, "nika attach needs a terminal\n");
    assert!(!sandbox.state_dir().exists(), "nothing was started");
    Ok(())
}

#[test]
fn neg_unknown_command_exits_2_with_usage() -> TestResult {
    let sandbox = Sandbox::new()?;
    let bad: [&[&str]; 6] = [
        &["wat"],
        &[],
        &["spawn"],
        &["Status"],
        &["help", "status"],
        &["--version", "x"],
    ];
    for args in bad {
        let ran = run(&sandbox, args)?;
        assert_eq!(ran.code, Some(2), "{args:?}: {}", ran.stderr);
        assert_eq!(ran.stdout, "", "{args:?}");
        assert_eq!(ran.stderr, USAGE_LINE, "{args:?}");
    }
    assert!(!sandbox.state_dir().exists(), "nothing was started");
    Ok(())
}

#[test]
fn neg_unknown_option_exits_2() -> TestResult {
    let sandbox = Sandbox::new()?;
    let bad: [&[&str]; 5] = [
        &["status", "--ended"],
        &["status", "--json=1"],
        &["status", "--json", "--json"],
        &["status", "--json", "--ended"],
        &["status", "x"],
    ];
    for args in bad {
        let ran = run(&sandbox, args)?;
        assert_eq!(ran.code, Some(2), "{args:?}: {}", ran.stderr);
        assert_eq!(ran.stdout, "", "{args:?}");
        assert_eq!(ran.stderr, USAGE_LINE, "{args:?}");
    }
    assert!(!sandbox.state_dir().exists(), "nothing was started");
    Ok(())
}

#[test]
fn pos_status_starts_the_host_and_prints_no_agents() -> TestResult {
    let sandbox = Sandbox::new()?;
    sandbox.assert_socket_inside()?;
    let ran = run(&sandbox, &["status"])?;
    assert_eq!(ran.code, Some(0), "stderr: {}", ran.stderr);
    assert_eq!(ran.stdout, "No agents.\n");
    assert_eq!(ran.stderr, "");
    // The host it started stays, in the test's folder; it ends once the folder is gone.
    let started = sandbox.record()?.ok_or("status left no host behind")?;
    sandbox.assert_inside(&started);
    // A second run uses that host and starts no other.
    let again = run(&sandbox, &["status"])?;
    assert_eq!(again.code, Some(0), "stderr: {}", again.stderr);
    assert_eq!(
        sandbox.record()?.map(|record| record.pid),
        Some(started.pid)
    );
    Ok(())
}

/// Reads `pipe` to its end on a thread of its own, so a pipe that never ends is a wait that runs
/// out and not a hung test.
fn read_to_end_apart(mut pipe: impl Read + Send + 'static) -> Receiver<io::Result<Vec<u8>>> {
    let (done, told) = mpsc::channel();
    thread::spawn(move || {
        let mut all = Vec::new();
        drop(done.send(pipe.read_to_end(&mut all).map(|_| all)));
    });
    told
}

#[test]
fn pos_status_into_a_pipe_ends_while_the_host_it_started_runs() -> TestResult {
    // A host that kept the pipe would keep `nika status | more` waiting until it leaves, 60 s
    // after its last use.
    let sandbox = Sandbox::new()?;
    sandbox.assert_socket_inside()?;
    let mut child = sandbox.nika(&["status"]).spawn()?;
    let stdout = read_to_end_apart(child.stdout.take().ok_or("no stdout pipe")?);
    let stderr = read_to_end_apart(child.stderr.take().ok_or("no stderr pipe")?);
    let out = stdout.recv_timeout(COMMAND_DEADLINE)??;
    let err = stderr.recv_timeout(COMMAND_DEADLINE)??;
    assert_eq!(String::from_utf8_lossy(&err), "");
    assert_eq!(String::from_utf8_lossy(&out), "No agents.\n");
    assert_eq!(child.wait()?.code(), Some(0));
    // The host it started still answers: the pipes ended with the command, not with the host.
    let started = sandbox.record()?.ok_or("status left no host behind")?;
    sandbox.assert_inside(&started);
    hello(&mut started.connect()?, PROTO)?;
    Ok(())
}

#[cfg(windows)]
#[test]
fn pos_status_gets_past_a_stale_pipe_name() -> TestResult {
    // A host that had to take a suffixed pipe name, and then died, leaves `pipe.name` behind. The
    // host that `status` starts binds the base name, so the client has to look again.
    let sandbox = Sandbox::new()?;
    let paths = sandbox.assert_socket_inside()?;
    let base = pipe_base_name(&format!("test:{}", paths.state.display()));
    let me = current_owner()?;
    ensure_private_dir(&paths.run, &me)?;
    let stale = format!("{base}-0123456789abcdef");
    write_private_atomic(&paths.run, "pipe.name", stale.as_bytes(), &me)?;
    let ran = run(&sandbox, &["status"])?;
    assert_eq!(ran.code, Some(0), "stderr: {}", ran.stderr);
    assert_eq!(ran.stdout, "No agents.\n");
    assert!(
        !paths.run.join("pipe.name").exists(),
        "the stale record is gone"
    );
    Ok(())
}

#[test]
fn pos_status_json_lists_agents() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"idle_ms":2000}"#)?;
    sandbox.wait_for(&mut host)?;
    let ran = run(&sandbox, &["status", "--json"])?;
    assert_eq!(ran.code, Some(0), "stderr: {}", ran.stderr);
    assert_eq!(ran.stdout, "{\n  \"agents\": []\n}\n");
    assert_eq!(ran.stderr, "");
    assert_eq!(
        sandbox.record()?.map(|record| record.pid),
        Some(host.pid()),
        "the running host answered"
    );
    host.exits_cleanly()
}

#[test]
fn neg_status_refuses_a_fake_listener_and_starts_nothing() -> TestResult {
    let sandbox = Sandbox::new()?;
    let host = sandbox.assert_socket_inside()?;
    fs::create_dir_all(sandbox.run_dir())?;
    let heard = fake_listener(&host)?;
    let ran = run(&sandbox, &["status"])?;
    assert_eq!(ran.code, Some(1), "stderr: {}", ran.stderr);
    assert_eq!(ran.stdout, "");
    assert!(ran.stderr.contains(NOT_THIS_NIKA), "{}", ran.stderr);
    assert!(ran.stderr.contains(OTHER_INSTALL), "{}", ran.stderr);
    let said = heard.recv_timeout(DEADLINE)??;
    assert!(said.is_empty(), "the listener read {said:?}");
    thread::sleep(SETTLE);
    assert!(!sandbox.host_json().exists(), "no host was started");
    assert!(!sandbox.lock_path().exists(), "no host was started");
    Ok(())
}

#[test]
fn neg_status_when_the_host_never_answers_exits_1() -> TestResult {
    let sandbox = Sandbox::new()?;
    sandbox.assert_socket_inside()?;
    // `<state>/run` is a link: nothing answers, so a host is started, and the host refuses it.
    let elsewhere = sandbox.root().join("elsewhere");
    fs::create_dir(&elsewhere)?;
    fs::create_dir_all(sandbox.state_dir())?;
    link_to_dir(&elsewhere, &sandbox.run_dir())?;
    let ran = run(&sandbox, &["status"])?;
    assert_eq!(ran.code, Some(1), "stderr: {}", ran.stderr);
    assert_eq!(ran.stdout, "");
    assert_eq!(ran.stderr, "nika: no host answers\n");
    assert_eq!(
        fs::read_dir(&elsewhere)?.count(),
        0,
        "the host kept off the link"
    );
    Ok(())
}

#[test]
fn neg_proto_mismatch_says_restart() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(r#"{"proto":[2,0],"idle_ms":2000}"#)?;
    sandbox.wait_for(&mut host)?;
    let ran = run(&sandbox, &["status"])?;
    assert_eq!(ran.code, Some(1), "stderr: {}", ran.stderr);
    assert_eq!(ran.stdout, "");
    assert_eq!(
        ran.stderr,
        "nika was updated: restart the host (ends 0 agents)\n"
    );
    host.exits_cleanly()
}
