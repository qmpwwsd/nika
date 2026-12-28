//! Tests of the PTY adapter. The ones that run a program use `/bin/sh` and run on Unix, macOS
//! locally and Linux in CI; the refusals run everywhere. Windows has no local run of its own: the
//! job that is filed before `spawn` returns is checked there by CI's clippy only.

use std::ffi::OsString;
use std::io;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

use nika_kernel::ids::AgentId;
#[cfg(unix)]
use nika_platform::procinfo::{self, ProcError};
use nika_platform::testing::TempDir;

use super::PortablePtySpawn;
#[cfg(unix)]
use super::Starter;
use crate::features::sessions::domain::runtime::LaunchPlan;
use crate::features::sessions::domain::start::{PtySpawn, SpawnError, Spawned};
#[cfg(unix)]
use crate::features::sessions::domain::terminal::TerminalSink;
use crate::features::sessions::infra::peer::OsPeerIdentity;

mod terminal;

use self::terminal::Sink;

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
        Arc::new(Sink::default()),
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
fn pos_the_terminal_gets_what_ends_the_program_by_force() {
    let dir = TempDir::new().unwrap();
    let sink = Arc::new(Sink::default());
    let (tx, rx) = mpsc::channel();
    let started = spawner().spawn(
        &sh("exec sleep 30", dir.path(), &[]),
        id(),
        Arc::clone(&sink) as Arc<dyn TerminalSink>,
        Box::new(move |code| {
            let _ = tx.send(code);
        }),
    );
    started.unwrap();
    let end = sink.told().program.clone().expect("what ends the program");

    assert_eq!(end.end(), Ok(()));

    // Well before the program would end by itself: a signal, so no code.
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(None));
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

/// The id a program wrote to `file`, once it has.
#[cfg(unix)]
fn pid_in(file: &Path) -> Option<u32> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

/// Whether the OS still has a process `pid`, a zombie that nobody has waited for included: `kill
/// -0` of the shell finds it as long as it is in the table.
#[cfg(unix)]
fn process_exists(pid: u32) -> bool {
    std::process::Command::new("/bin/sh")
        .args(["-c", "kill -0 \"$0\" 2>/dev/null"])
        .arg(pid.to_string())
        .status()
        .unwrap()
        .success()
}

/// Spawns a program that ignores the hang-up (dropping its terminal does not end it, only a kill
/// does) while the `nth` thread the spawner asks for (1 the reader, 2 the waiter) cannot start. The
/// program has written its id by the time that thread fails. Gives the answer of `spawn`, what
/// `on_exit` was told, and the program's id.
#[cfg(unix)]
fn spawn_with_no_thread(nth: usize) -> (Ran, u32) {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("pid");
    // Far longer than `LONG`: a program that is waited for without being killed holds `spawn`.
    let script = format!("trap '' HUP; echo $$ > {}; exec sleep 120", file.display());
    let asked = Arc::new(AtomicUsize::new(0));
    let noted = file.clone();
    let starter: Starter = Arc::new(move |name, body| {
        if asked.fetch_add(1, Ordering::SeqCst) + 1 != nth {
            return thread::Builder::new().name(name).spawn(body).map(drop);
        }
        let deadline = Instant::now() + LONG;
        while pid_in(&noted).is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        Err(io::Error::from(io::ErrorKind::WouldBlock))
    });
    let (tx, rx) = mpsc::channel();
    let plan = sh(&script, dir.path(), &[]);
    // On a thread of its own, so that a `spawn` that waits for a program nobody ended is a failure
    // of this test and not a hang of it.
    let (answer, answered) = mpsc::channel();
    thread::spawn(move || {
        let spawned = PortablePtySpawn::with_starter(&OsPeerIdentity::default(), starter).spawn(
            &plan,
            id(),
            Arc::new(Sink::default()),
            Box::new(move |code| {
                let _ = tx.send((code, thread::current().id()));
            }),
        );
        let _ = answer.send(spawned);
    });
    let spawned = answered
        .recv_timeout(LONG)
        .expect("`spawn` ended the program it could not watch");
    let pid = pid_in(&file).expect("the program wrote its id");
    ((spawned, rx), pid)
}

#[test]
#[cfg(unix)]
fn neg_a_reader_that_cannot_start_ends_and_reaps_the_program_before_spawn_fails() {
    let ((spawned, rx), pid) = spawn_with_no_thread(1);

    assert_eq!(spawned.unwrap_err(), SpawnError);
    assert_eq!(rx.recv_timeout(LONG), Err(RecvTimeoutError::Disconnected));
    // Gone, not a zombie: it was killed (it ignores the hang-up) and waited for.
    assert!(!process_exists(pid));
    assert_eq!(procinfo::start_time(pid), Err(ProcError::Gone));
}

#[test]
#[cfg(unix)]
fn neg_a_waiter_that_cannot_start_ends_and_reaps_the_program_before_spawn_fails() {
    let ((spawned, rx), pid) = spawn_with_no_thread(2);

    assert_eq!(spawned.unwrap_err(), SpawnError);
    assert_eq!(rx.recv_timeout(LONG), Err(RecvTimeoutError::Disconnected));
    assert!(!process_exists(pid));
    assert_eq!(procinfo::start_time(pid), Err(ProcError::Gone));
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
