//! The PTY adapter against real processes.
//!
//! The test binary starts itself again as the agent: a helper is an ignored test (a plain run
//! skips it) that a test picks by its name. A helper tells what it saw through a file in its
//! test's folder, never through the terminal, because a terminal changes what is written to it
//! (Unix adds carriage returns, `ConPTY` redraws the screen). Readiness and output are short markers
//! the test looks for as a substring, and every read of the terminal is bounded: whether it ever
//! ends depends on who still holds the other side. The Windows tests run only in CI.

use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use nika_platform::procinfo::start_time;
#[cfg(windows)]
use nika_platform::procinfo::{JobHandle, ProcStart, ProcessHandle};
use nika_platform::pty::{PtyChild, PtyCommand, PtyError, PtySize, spawn_pty};
#[cfg(windows)]
use nika_platform::pty::{host_job, host_job_kill_on_close};
use nika_platform::testing::TempDir;

/// What a helper writes when it is ready, and what the one that only prints writes.
const READY: &str = "PTY-READY-MARK";
const OUTPUT: &str = "PTY-OUTPUT-MARK";
/// The longest wait for anything a helper does, or for a terminal to show something.
const WAIT: Duration = Duration::from_secs(30);
/// The longest a helper holds on for its stop file; a test that fails leaves nothing behind longer.
const HOLD_CAP: Duration = Duration::from_secs(60);
/// What libtest takes before the arguments that are the helper's own: the program name is
/// separate, then `--ignored --exact <name> --nocapture`.
const LIBTEST_ARGS: usize = 4;

// ---------------------------------------------------------------------------------------------
// The helpers: this binary run again.

/// Writes what this process sees to the file named by the first argument of its own.
#[test]
#[ignore = "helper process of the pty tests, started by them"]
fn pty_child_report() {
    let own = own_args();
    let mut lines: Vec<String> = std::env::args()
        .skip(1)
        .map(|arg| format!("arg:{}", arg.escape_debug()))
        .collect();
    lines.push(format!(
        "cwd:{}",
        std::env::current_dir().unwrap().display()
    ));
    let mut env: Vec<(String, String)> = std::env::vars().collect();
    env.sort();
    lines.extend(
        env.iter()
            .map(|(name, value)| format!("env:{}={}", name.escape_debug(), value.escape_debug())),
    );
    fs::write(&own[0], lines.join("\n")).unwrap();
}

/// Exits with the code 3.
#[test]
#[ignore = "helper process of the pty tests, started by them"]
#[allow(clippy::exit, reason = "the exit code is what the test reads back")]
fn pty_child_exit3() {
    std::process::exit(3);
}

/// Prints a marker, then writes the file named by its first argument and exits at once.
#[test]
#[ignore = "helper process of the pty tests, started by them"]
fn pty_child_output() {
    let own = own_args();
    say(OUTPUT);
    fs::write(&own[0], "").unwrap();
}

/// Ends itself with a signal.
#[cfg(unix)]
#[test]
#[ignore = "helper process of the pty tests, started by them"]
#[allow(unsafe_code, reason = "raise takes a plain signal number")]
fn pty_child_signal() {
    // SAFETY: `raise` takes a signal number and no pointer; SIGTERM ends this process.
    unsafe { libc::raise(libc::SIGTERM) };
}

/// Reads one line from its terminal and writes it to the file named by its first argument.
#[test]
#[ignore = "helper process of the pty tests, started by them"]
fn pty_child_input() {
    let own = own_args();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    fs::write(&own[0], format!("got:{}", line.trim_end())).unwrap();
}

/// Says it is ready, then waits for the file named by its first argument.
#[test]
#[ignore = "helper process of the pty tests, started by them"]
fn pty_child_hold() {
    let own = own_args();
    say(READY);
    hold_until(Path::new(&own[0]));
}

/// Tries to start a process outside its job (a job without `BREAKAWAY_OK` refuses), writes what
/// came of it to the file named by its first argument, says it is ready and waits for the file
/// named by its second.
#[cfg(windows)]
#[test]
#[ignore = "helper process of the pty tests, started by them"]
fn pty_child_breakaway_hold() {
    use std::os::windows::process::CommandExt;

    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let own = own_args();
    let attempt = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .creation_flags(CREATE_BREAKAWAY_FROM_JOB)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    let outcome = match attempt {
        Err(e) if e.kind() == ErrorKind::PermissionDenied => "denied".to_owned(),
        Err(e) => format!("error:{:?}", e.kind()),
        Ok(mut started) => {
            let _ = started.wait();
            "started".to_owned()
        }
    };
    fs::write(&own[0], outcome).unwrap();
    say(READY);
    hold_until(Path::new(&own[1]));
}

/// After 100 ms starts a process of its own, writes its id to the file named by its first
/// argument, says it is ready and waits for the file named by its second.
#[cfg(windows)]
#[test]
#[ignore = "helper process of the pty tests, started by them"]
#[allow(
    clippy::zombie_processes,
    reason = "the grandchild must outlive this process: the test looks for it in the job"
)]
fn pty_child_grandchild() {
    let own = own_args();
    thread::sleep(Duration::from_millis(100));
    let grandchild = holder(Path::new(&own[1]));
    fs::write(&own[0], grandchild.id().to_string()).unwrap();
    say(READY);
    hold_until(Path::new(&own[1]));
}

/// Puts itself in the host's job, starts a process that stays, writes its id and start to the
/// file named by its first argument, and returns: ending is what closes the job.
#[cfg(windows)]
#[test]
#[ignore = "helper process of the pty tests, started by them"]
#[allow(
    clippy::zombie_processes,
    reason = "the grandchild must outlive this process: closing the host job is what ends it"
)]
fn pty_child_host_job() {
    let own = own_args();
    host_job_kill_on_close().unwrap();
    assert!(host_job().is_some());
    // A second call changes nothing and does not fail.
    host_job_kill_on_close().unwrap();
    let grandchild = holder(Path::new(&own[1]));
    let start = start_time(grandchild.id()).unwrap();
    fs::write(&own[0], format!("{} {}", grandchild.id(), start.0)).unwrap();
}

/// The arguments of the helper that are its own: what follows libtest's.
fn own_args() -> Vec<String> {
    std::env::args().skip(1 + LIBTEST_ARGS).collect()
}

/// Writes `text` to the terminal at once.
fn say(text: &str) {
    let mut out = std::io::stdout();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

/// Returns when `stop` exists, or when [`HOLD_CAP`] has passed.
fn hold_until(stop: &Path) {
    let until = Instant::now() + HOLD_CAP;
    while !stop.exists() && Instant::now() < until {
        thread::sleep(Duration::from_millis(20));
    }
}

/// A process that holds on until `stop` exists, started as a plain child (Windows tests).
#[cfg(windows)]
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a test binary knows its own path, and a child that does not start fails the test"
)]
fn holder(stop: &Path) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "pty_child_hold", "--nocapture"])
        .arg(stop)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

// ---------------------------------------------------------------------------------------------
// What the tests share.

/// The command that runs the helper `helper` of this binary with `extra` as its own arguments.
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a test binary always knows its own path"
)]
fn command(helper: &str, extra: &[&str], env: &[(&str, &str)], cwd: &Path) -> PtyCommand {
    let mut args: Vec<OsString> = ["--ignored", "--exact", helper, "--nocapture"]
        .into_iter()
        .map(OsString::from)
        .collect();
    args.extend(extra.iter().map(OsString::from));
    PtyCommand {
        program: std::env::current_exe().unwrap(),
        args,
        env: env
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect(),
        cwd: cwd.to_path_buf(),
    }
}

/// Starts the helper `helper` with nothing but `extra` in `cwd`.
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a child that does not start fails the test"
)]
fn start(helper: &str, extra: &[&str], cwd: &Path) -> PtyChild {
    spawn_pty(&command(helper, extra, &[], cwd), PtySize::default()).unwrap()
}

/// What a terminal has shown, read by a thread so that a read that never ends cannot hang the
/// test.
struct Drain {
    chunks: Receiver<Vec<u8>>,
    seen: Vec<u8>,
}

impl Drain {
    fn start(mut reader: Box<dyn Read + Send>) -> Self {
        let (tx, chunks) = mpsc::channel();
        thread::spawn(move || {
            let mut buf = [0_u8; 4096];
            while let Ok(read) = reader.read(&mut buf) {
                if read == 0 || tx.send(buf[..read].to_vec()).is_err() {
                    break;
                }
            }
        });
        Self {
            chunks,
            seen: Vec::new(),
        }
    }

    /// Whether `needle` shows within [`WAIT`].
    fn shows(&mut self, needle: &str) -> bool {
        let deadline = Instant::now() + WAIT;
        loop {
            if self
                .seen
                .windows(needle.len())
                .any(|window| window == needle.as_bytes())
            {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.chunks.recv_timeout(left) {
                Ok(chunk) => self.seen.extend(chunk),
                Err(_) => return false,
            }
        }
    }
}

/// Returns when `file` exists; fails after [`WAIT`]. A helper's own file is the only sign that it
/// has printed, so this is a bounded poll.
fn wait_for_file(file: &Path) {
    let deadline = Instant::now() + WAIT;
    while !file.exists() {
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            file.display()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

/// The file that lets the helpers that hold on go: written when dropped too, so a failed test
/// leaves none of them waiting.
struct Stop(PathBuf);

impl Stop {
    fn in_folder(folder: &Path) -> Self {
        Self(folder.join("stop"))
    }

    #[allow(
        clippy::unwrap_used,
        reason = "a test helper: the test folder's path is UTF-8 text"
    )]
    fn arg(&self) -> &str {
        self.0.to_str().unwrap()
    }

    fn release(&self) {
        let _ = fs::write(&self.0, "");
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        self.release();
    }
}

// ---------------------------------------------------------------------------------------------
// The tests.

#[test]
fn pos_child_sees_exactly_the_given_args_env_and_cwd() {
    let temp = TempDir::new().unwrap();
    let work = temp.path().join("work dir ünï");
    fs::create_dir(&work).unwrap();
    let report = temp.path().join("report.txt");
    let extra = [report.to_str().unwrap(), "two words", "ünï \"quoted\""];
    let mut env: Vec<(String, String)> = vec![
        ("NIKA_PTY_ONE".to_owned(), "1".to_owned()),
        ("NIKA_PTY_TWO".to_owned(), "a b = c ünï".to_owned()),
    ];
    // A Windows process started with no environment at all may fail to load its libraries, so the
    // test gives `SystemRoot` as one of its names, the way the peer tests do; the child must see
    // these names and no other. Only CI shows whether the OS adds any.
    #[cfg(windows)]
    env.push((
        "SystemRoot".to_owned(),
        std::env::var("SystemRoot").unwrap(),
    ));
    // On Unix the library always sets `SHELL` and keeps a value it is given, so the host's agent
    // environment gives it, and the child then sees exactly the given pairs.
    #[cfg(unix)]
    env.push(("SHELL".to_owned(), "/bin/sh".to_owned()));
    env.sort();
    let given: Vec<(&str, &str)> = env
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let cmd = command("pty_child_report", &extra, &given, &work);
    let mut child = spawn_pty(&cmd, PtySize::default()).unwrap();
    let _drain = Drain::start(child.take_reader());

    assert_eq!(child.wait().unwrap(), Some(0));

    let seen = fs::read_to_string(&report).unwrap();
    let lines = |prefix: &str| -> Vec<String> {
        seen.lines()
            .filter_map(|line| line.strip_prefix(prefix))
            .map(str::to_owned)
            .collect()
    };
    let expected_args: Vec<String> = cmd
        .args
        .iter()
        .map(|arg| arg.to_str().unwrap().escape_debug().to_string())
        .collect();
    assert_eq!(lines("arg:"), expected_args);
    let expected_env: Vec<String> = env
        .iter()
        .map(|(name, value)| format!("{}={}", name.escape_debug(), value.escape_debug()))
        .collect();
    assert_eq!(lines("env:"), expected_env);
    let cwd = lines("cwd:");
    assert_eq!(
        fs::canonicalize(&cwd[0]).unwrap(),
        fs::canonicalize(&work).unwrap()
    );
}

#[test]
fn pos_exit_code_is_reported() {
    let temp = TempDir::new().unwrap();
    let mut child = start("pty_child_exit3", &[], temp.path());
    let _drain = Drain::start(child.take_reader());

    assert_eq!(child.wait().unwrap(), Some(3));
}

#[test]
fn pos_output_is_readable_after_a_fast_exit() {
    let temp = TempDir::new().unwrap();
    let done = temp.path().join("done");
    let mut child = start("pty_child_output", &[done.to_str().unwrap()], temp.path());
    let reader = child.take_reader();

    // The child has printed and is ending before anything reads (macOS even keeps it from
    // ending until its output is read, so the exit itself is waited for after the read): what it
    // printed must still be there.
    wait_for_file(&done);
    let mut drain = Drain::start(reader);

    assert!(
        drain.shows(OUTPUT),
        "{:?}",
        String::from_utf8_lossy(&drain.seen)
    );
    assert_eq!(child.wait().unwrap(), Some(0));
}

#[cfg(unix)]
#[test]
fn pos_a_signal_has_no_exit_code() {
    let temp = TempDir::new().unwrap();
    let mut child = start("pty_child_signal", &[], temp.path());
    let _drain = Drain::start(child.take_reader());

    assert_eq!(child.wait().unwrap(), None);
}

#[test]
fn pos_what_the_host_writes_reaches_the_child() {
    let temp = TempDir::new().unwrap();
    let report = temp.path().join("input.txt");
    let mut child = start("pty_child_input", &[report.to_str().unwrap()], temp.path());
    let _drain = Drain::start(child.take_reader());
    let mut writer = child.take_writer();

    // A carriage return is the Enter key of every terminal.
    writer.write_all(b"hello\r").unwrap();
    writer.flush().unwrap();

    assert_eq!(child.wait().unwrap(), Some(0));
    assert_eq!(fs::read_to_string(&report).unwrap(), "got:hello");
}

#[test]
fn pos_pid_and_start_name_the_running_child() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let mut child = start("pty_child_hold", &[stop.arg()], temp.path());
    let mut drain = Drain::start(child.take_reader());
    assert!(drain.shows(READY));

    assert_ne!(child.pid(), std::process::id());
    // A running child has a start, and it is the one the OS names for that id.
    let start = child.start().expect("a running child has a start");
    assert_eq!(start_time(child.pid()), Ok(start));

    stop.release();
    assert_eq!(child.wait().unwrap(), Some(0));
}

#[test]
fn neg_missing_program_is_a_spawn_error() {
    let temp = TempDir::new().unwrap();
    let mut cmd = command("pty_child_hold", &[], &[], temp.path());
    cmd.program = temp.path().join("no-such-program");

    assert!(matches!(
        spawn_pty(&cmd, PtySize::default()),
        Err(PtyError::Spawn(_))
    ));
}

#[test]
fn neg_a_relative_program_is_refused() {
    let temp = TempDir::new().unwrap();
    let report = temp.path().join("report.txt");
    // A real program, reachable from the working folder by a relative path: it would run if
    // nothing refused it. Windows would search the host's PATH for a bare name.
    let link = temp.path().join("agent-link");
    link_to_this_binary(&link);
    for program in [
        PathBuf::from("agent-link"),
        Path::new(".").join("agent-link"),
        Path::new("some").join("relative").join("program"),
    ] {
        let mut cmd = command(
            "pty_child_report",
            &[report.to_str().unwrap()],
            &[],
            temp.path(),
        );
        cmd.program = program.clone();

        match spawn_pty(&cmd, PtySize::default()) {
            Err(PtyError::Spawn(why)) => assert!(why.contains("absolute"), "{program:?}: {why}"),
            other => panic!("{program:?}: {other:?}"),
        }
    }
    assert!(!report.exists(), "a relative program was started");
}

/// Makes `link` name this test binary (Unix: a symbolic link; Windows: a copy).
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a test binary knows its own path"
)]
fn link_to_this_binary(link: &Path) {
    let exe = std::env::current_exe().unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&exe, link).unwrap();
    #[cfg(windows)]
    fs::copy(&exe, link.with_extension("exe")).unwrap();
}

#[test]
fn neg_a_working_folder_that_is_not_a_folder_is_refused() {
    let temp = TempDir::new().unwrap();
    let file = temp.path().join("file");
    fs::write(&file, "").unwrap();
    // The library would start the child in the home folder instead; the host must not.
    for cwd in [temp.path().join("missing"), file] {
        let cmd = command("pty_child_hold", &[], &[], &cwd);
        assert!(
            matches!(spawn_pty(&cmd, PtySize::default()), Err(PtyError::Cwd)),
            "{cwd:?}"
        );
    }
}

#[test]
fn neg_taking_the_reader_or_the_writer_twice_gives_nothing() {
    let temp = TempDir::new().unwrap();
    let done = temp.path().join("done");
    let mut child = start("pty_child_output", &[done.to_str().unwrap()], temp.path());
    let mut first = Drain::start(child.take_reader());
    let _writer = child.take_writer();

    let mut second_reader = child.take_reader();
    let mut second_writer = child.take_writer();

    assert_eq!(second_reader.read(&mut [0_u8; 8]).unwrap(), 0);
    assert_eq!(
        second_writer.write(b"x").unwrap_err().kind(),
        ErrorKind::BrokenPipe
    );
    // The first reader is the one that works: the second call took nothing from it.
    assert!(first.shows(OUTPUT));
    assert_eq!(child.wait().unwrap(), Some(0));
}

#[cfg(windows)]
#[test]
fn pos_agent_is_in_its_own_job_without_breakaway() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let mut agents = Vec::new();
    for name in ["a", "b"] {
        let report = temp.path().join(format!("{name}.txt"));
        let extra = [report.to_str().unwrap(), stop.arg()];
        let mut child = start("pty_child_breakaway_hold", &extra, temp.path());
        let mut drain = Drain::start(child.take_reader());
        assert!(drain.shows(READY), "{name}");
        // A job that allows breakaway would let it start a process outside the job.
        assert_eq!(fs::read_to_string(&report).unwrap(), "denied", "{name}");
        agents.push((child, drain));
    }
    let (a, b) = (&agents[0].0, &agents[1].0);
    let (process_a, process_b) = (
        ProcessHandle::open(a.pid()).unwrap(),
        ProcessHandle::open(b.pid()).unwrap(),
    );

    assert!(a.job().contains(&process_a).unwrap());
    assert!(b.job().contains(&process_b).unwrap());
    assert!(!a.job().contains(&process_b).unwrap());
    assert!(!b.job().contains(&process_a).unwrap());

    stop.release();
    for (child, _) in &mut agents {
        assert_eq!(child.wait().unwrap(), Some(0));
    }
}

#[cfg(windows)]
#[test]
fn pos_grandchild_started_after_100_ms_is_in_the_job() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let report = temp.path().join("grandchild.txt");
    let extra = [report.to_str().unwrap(), stop.arg()];
    let mut child = start("pty_child_grandchild", &extra, temp.path());
    let mut drain = Drain::start(child.take_reader());
    assert!(drain.shows(READY));
    let pid: u32 = fs::read_to_string(&report).unwrap().parse().unwrap();
    let grandchild = ProcessHandle::open(pid).unwrap();

    assert!(child.job().contains(&grandchild).unwrap());
    // The check tells jobs apart: a job nobody was put in does not hold it.
    assert!(!JobHandle::create().unwrap().contains(&grandchild).unwrap());

    stop.release();
    assert_eq!(child.wait().unwrap(), Some(0));
}

/// The host's job ends what is in it when the host ends. A process that does it in the test's
/// own process would end the test run, so a helper does, as a plain child.
#[cfg(windows)]
#[test]
fn pos_host_job_kills_on_close() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let report = temp.path().join("host-job.txt");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "pty_child_host_job", "--nocapture"])
        .arg(&report)
        .arg(stop.arg())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "{status:?}");
    let written = fs::read_to_string(&report).unwrap();
    let (pid, start) = written.split_once(' ').unwrap();
    let (pid, start): (u32, u64) = (pid.parse().unwrap(), start.parse().unwrap());

    // The helper has ended, and with it the last handle of its job: the process it started is
    // ended by the job, shortly after. Its id may be reused, so the start is compared too.
    let deadline = Instant::now() + WAIT;
    let mut gone = false;
    while !gone && Instant::now() < deadline {
        gone = start_time(pid) != Ok(ProcStart(start));
        if !gone {
            thread::sleep(Duration::from_millis(20));
        }
    }
    stop.release();

    assert!(gone, "the process in the host's job outlived the host");
}
