//! Tests of the PTY adapter. The ones that run a program use `/bin/sh` and run on Unix, macOS
//! locally and Linux in CI; the refusals run everywhere. Windows has no local run of its own: the
//! job that is filed before `spawn` returns is checked there by CI's clippy only.

use std::ffi::OsString;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use nika_kernel::ids::AgentId;
use nika_platform::testing::TempDir;

use super::PortablePtySpawn;
use crate::features::sessions::domain::runtime::LaunchPlan;
use crate::features::sessions::domain::start::{PtySpawn, SpawnError, Spawned};
use crate::features::sessions::infra::peer::OsPeerIdentity;

/// More than any program of these tests runs for.
const LONG: Duration = Duration::from_secs(30);

fn spawner() -> PortablePtySpawn {
    PortablePtySpawn::new(&OsPeerIdentity::default())
}

fn id() -> AgentId {
    AgentId::from_bytes([0x42; 8])
}

/// What a program needs in its env to start at all: `SystemRoot` on Windows, and on Unix `SHELL`
/// (the terminal library sets one otherwise) and a `PATH` for what the script runs.
fn base_env() -> Vec<(OsString, OsString)> {
    if cfg!(windows) {
        vec![("SystemRoot".into(), std::env::var_os("SystemRoot").unwrap())]
    } else {
        vec![
            ("SHELL".into(), "/bin/sh".into()),
            ("PATH".into(), "/usr/bin:/bin".into()),
        ]
    }
}

/// `/bin/sh -c <script>` in `cwd` with the base env and `extra`.
#[cfg(unix)]
fn sh(script: &str, cwd: &Path, extra: &[(&str, &str)]) -> LaunchPlan {
    let mut env = base_env();
    env.extend(
        extra
            .iter()
            .map(|(n, v)| (OsString::from(n), OsString::from(v))),
    );
    LaunchPlan {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".into(), script.into()],
        env,
        cwd: cwd.to_path_buf(),
    }
}

/// What a run gives: the answer of `spawn`, and what `on_exit` was told with the thread that told
/// it.
type Ran = (
    Result<Spawned, SpawnError>,
    Receiver<(Option<i32>, thread::ThreadId)>,
);

/// Runs `plan`; the receiver gets what `on_exit` was told, or is disconnected when `on_exit` was
/// dropped without running.
fn run(plan: &LaunchPlan) -> Ran {
    let (tx, rx) = mpsc::channel();
    let spawned = spawner().spawn(
        plan,
        id(),
        Box::new(move |code| {
            let _ = tx.send((code, thread::current().id()));
        }),
    );
    (spawned, rx)
}

#[test]
#[cfg(unix)]
fn pos_a_program_that_ends_with_a_code_tells_on_exit_that_code_once() {
    let dir = TempDir::new().unwrap();
    let (spawned, rx) = run(&sh("exit 3", dir.path(), &[]));
    let spawned = spawned.unwrap();
    assert_ne!(spawned.pid, 0);
    let (code, _) = rx.recv_timeout(LONG).unwrap();
    assert_eq!(code, Some(3));
    // It ran once: nothing more arrives, and the closure is gone, so the channel is closed.
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(200)),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
#[cfg(unix)]
fn pos_on_exit_runs_on_a_thread_of_its_own() {
    let dir = TempDir::new().unwrap();
    let (spawned, rx) = run(&sh("exit 0", dir.path(), &[]));
    spawned.unwrap();
    let (code, thread) = rx.recv_timeout(LONG).unwrap();
    assert_eq!(code, Some(0));
    assert_ne!(thread, thread::current().id());
}

#[test]
#[cfg(unix)]
fn pos_a_program_that_prints_much_is_read_and_still_ends() {
    // Some 200 KB through the terminal: with nobody reading it, the program would stop on a full
    // buffer and `on_exit` would never run.
    let script = "i=0; while [ $i -lt 3000 ]; do \
                  echo 0123456789012345678901234567890123456789012345678901234567890123; \
                  i=$((i+1)); done; exit 0";
    let dir = TempDir::new().unwrap();
    let (spawned, rx) = run(&sh(script, dir.path(), &[]));
    spawned.unwrap();
    assert_eq!(rx.recv_timeout(LONG).unwrap().0, Some(0));
}

#[test]
#[cfg(unix)]
fn pos_a_program_ended_by_a_signal_is_told_as_none() {
    let dir = TempDir::new().unwrap();
    let (spawned, rx) = run(&sh("kill -9 $$", dir.path(), &[]));
    spawned.unwrap();
    assert_eq!(rx.recv_timeout(LONG).unwrap().0, None);
}

#[test]
#[cfg(unix)]
fn pos_the_input_of_a_running_program_stays_open() {
    // The shell waits for a line. Nobody writes one: an input closed by the host would end the read
    // at once with a failure (exit 2). Something else ends the shell after a second.
    let dir = TempDir::new().unwrap();
    let (spawned, rx) = run(&sh(
        "(sleep 1; kill -9 $$) & if read line; then exit 1; else exit 2; fi",
        dir.path(),
        &[],
    ));
    spawned.unwrap();
    assert_eq!(rx.recv_timeout(LONG).unwrap().0, None);
}

#[test]
#[cfg(unix)]
fn pos_the_program_gets_its_folder_and_exactly_the_env_it_was_given() {
    let dir = TempDir::new().unwrap();
    let want = dir.path().canonicalize().unwrap();
    // The test's own env has this name (cargo sets it); the program must not.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let script = "[ \"$ONLY\" = yes ] && [ \"$(pwd -P)\" = \"$WANT\" ] \
                  && [ -z \"${CARGO_MANIFEST_DIR+set}\" ]; exit $?";
    let (spawned, rx) = run(&sh(
        script,
        dir.path(),
        &[("ONLY", "yes"), ("WANT", want.to_str().unwrap())],
    ));
    spawned.unwrap();
    assert_eq!(rx.recv_timeout(LONG).unwrap().0, Some(0));
}

#[test]
fn neg_a_program_that_is_not_an_absolute_path_is_refused_and_on_exit_never_runs() {
    let dir = TempDir::new().unwrap();
    let plan = LaunchPlan {
        program: PathBuf::from("claude"),
        args: vec![],
        env: base_env(),
        cwd: dir.path().to_path_buf(),
    };
    let (spawned, rx) = run(&plan);
    assert_eq!(spawned.unwrap_err(), SpawnError);
    assert_eq!(rx.recv_timeout(LONG), Err(RecvTimeoutError::Disconnected));
}

#[test]
fn neg_a_program_that_is_not_there_is_refused_and_on_exit_never_runs() {
    let dir = TempDir::new().unwrap();
    let plan = LaunchPlan {
        program: dir.path().join("no-such-program"),
        args: vec![],
        env: base_env(),
        cwd: dir.path().to_path_buf(),
    };
    let (spawned, rx) = run(&plan);
    assert_eq!(spawned.unwrap_err(), SpawnError);
    assert_eq!(rx.recv_timeout(LONG), Err(RecvTimeoutError::Disconnected));
}

#[test]
#[cfg(unix)]
fn neg_a_working_folder_that_is_not_a_folder_is_refused_and_on_exit_never_runs() {
    let dir = TempDir::new().unwrap();
    let (spawned, rx) = run(&sh("exit 0", &dir.path().join("absent"), &[]));
    assert_eq!(spawned.unwrap_err(), SpawnError);
    assert_eq!(rx.recv_timeout(LONG), Err(RecvTimeoutError::Disconnected));
}

#[test]
#[cfg(unix)]
fn neg_an_empty_env_is_refused_and_on_exit_never_runs() {
    let dir = TempDir::new().unwrap();
    let mut plan = sh("exit 0", dir.path(), &[]);
    plan.env.clear();
    let (spawned, rx) = run(&plan);
    assert_eq!(spawned.unwrap_err(), SpawnError);
    assert_eq!(rx.recv_timeout(LONG), Err(RecvTimeoutError::Disconnected));
}
