//! The PTY adapter against real processes.
//!
//! The test binary starts itself again as the agent: a helper is an ignored test (a plain run
//! skips it) that a test picks by its name. A helper tells what it saw through a file in its
//! test's folder, never through the terminal, because a terminal changes what is written to it
//! (Unix adds carriage returns, `ConPTY` redraws the screen). Readiness and output are short markers
//! the test looks for as a substring, and every read of the terminal is bounded: whether it ever
//! ends depends on who still holds the other side. The Windows tests run only in CI.
//!
//! The Windows tests also fail only in CI, and libtest shows a failure only when the whole binary
//! ends, so no wait here is unbounded (a child's end is waited for on a thread, by
//! [`wait_bounded`]) and every failure message says how the child ended (its exit code, also in
//! hex) and what the terminal showed, escaped ([`Drain::report`]).

use std::ffi::OsString;
use std::fmt::Debug;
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

/// The resize, and how the reader and a waiting write end.
#[path = "pty/resize_and_end.rs"]
mod resize_and_end;

/// Ending a program by force.
#[path = "pty/end.rs"]
mod end;

/// What a helper writes when it is ready, and what the one that only prints writes.
const READY: &str = "PTY-READY-MARK";
const OUTPUT: &str = "PTY-OUTPUT-MARK";
/// The longest wait for anything a helper does, or for a terminal to show something.
const WAIT: Duration = Duration::from_secs(30);
/// How long a failing test still waits for the child's end and for its last output, to tell them.
const GRACE: Duration = Duration::from_secs(2);
/// How much of what the terminal showed a failure message holds: the last bytes.
const TAIL: usize = 2048;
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

/// After 100 ms (the host puts a child in its job a moment after it has started, so before that
/// the attempt below would not meet the job at all) tries to start a process outside its job (a
/// job without `BREAKAWAY_OK` refuses), writes what came of it to the file named by its first
/// argument, says it is ready and waits for the file named by its second.
#[cfg(windows)]
#[test]
#[ignore = "helper process of the pty tests, started by them"]
fn pty_child_breakaway_hold() {
    use std::os::windows::process::CommandExt;

    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let own = own_args();
    thread::sleep(Duration::from_millis(100));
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

/// After 100 ms starts a process that is detached from the terminal (it has no console, so ending
/// the terminal does not end it: only its job can), writes its id to the file named by its first
/// argument, says it is ready and waits for the file named by its second.
#[cfg(windows)]
#[test]
#[ignore = "helper process of the pty tests, started by them"]
#[allow(
    clippy::zombie_processes,
    reason = "the grandchild must outlive this process: the test looks for it in the job"
)]
fn pty_child_detached_grandchild() {
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    let own = own_args();
    thread::sleep(Duration::from_millis(100));
    let grandchild = holder_with(Path::new(&own[1]), DETACHED_PROCESS);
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

/// Returns when `stop` exists, when its folder is gone (the test is over and has removed it), or
/// when [`HOLD_CAP`] has passed.
fn hold_until(stop: &Path) {
    let until = Instant::now() + HOLD_CAP;
    let over = || stop.exists() || stop.parent().is_some_and(|folder| !folder.exists());
    while !over() && Instant::now() < until {
        thread::sleep(Duration::from_millis(20));
    }
}

/// A process that holds on until `stop` exists, started as a plain child (Windows tests).
#[cfg(windows)]
fn holder(stop: &Path) -> std::process::Child {
    holder_with(stop, 0)
}

/// [`holder`] started with the process creation flags `flags` (Windows tests).
#[cfg(windows)]
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a test binary knows its own path, and a child that does not start fails the test"
)]
fn holder_with(stop: &Path, flags: u32) -> std::process::Child {
    use std::os::windows::process::CommandExt;

    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "pty_child_hold", "--nocapture"])
        .arg(stop)
        .creation_flags(flags)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

// ---------------------------------------------------------------------------------------------
// What the tests share.

/// What a child needs in its environment to start at all, and what every test child that does not
/// test its own environment is given: on Windows `SystemRoot` (from this test's own environment;
/// a process with no environment cannot be started there), on Unix `SHELL`, which the library
/// always sets and keeps a value it is given for.
#[cfg(windows)]
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: the test's own environment has SystemRoot on Windows"
)]
fn base_env() -> Vec<(String, String)> {
    vec![(
        "SystemRoot".to_owned(),
        std::env::var("SystemRoot").unwrap(),
    )]
}

/// What a child needs in its environment to start at all (see the Windows one).
#[cfg(unix)]
fn base_env() -> Vec<(String, String)> {
    vec![("SHELL".to_owned(), "/bin/sh".to_owned())]
}

/// The command that runs the helper `helper` of this binary with `extra` as its own arguments.
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a test binary always knows its own path"
)]
fn command(helper: &str, extra: &[&str], env: &[(String, String)], cwd: &Path) -> PtyCommand {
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

/// Starts the helper `helper` with nothing but `extra` in `cwd`, and the base environment.
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a child that does not start fails the test"
)]
fn start(helper: &str, extra: &[&str], cwd: &Path) -> PtyChild {
    spawn_pty(
        &command(helper, extra, &base_env(), cwd),
        PtySize::default(),
    )
    .unwrap()
}

/// What the thread that reads a terminal sends: bytes, and once, why it reads no more.
enum Chunk {
    Data(Vec<u8>),
    End(String),
}

/// How a child ended, as far as a wait has seen.
#[derive(Clone, Copy)]
enum Ended {
    NotSeen,
    Code(i32),
    Signal,
}

impl From<Option<i32>> for Ended {
    /// What [`PtyChild::wait`] gives: an exit code, or `None` when a signal ended the child.
    fn from(code: Option<i32>) -> Self {
        code.map_or(Self::Signal, Self::Code)
    }
}

/// What a terminal has shown, read by a thread so that a read that never ends cannot hang the
/// test. It also keeps what a failure message tells: what was shown, why the reading ended, how
/// the child ended and which files of the helper exist.
struct Drain {
    chunks: Receiver<Chunk>,
    seen: Vec<u8>,
    /// Why the reading ended, once it has.
    closed: Option<String>,
    /// How the child ended, once a wait has seen it.
    ended: Ended,
    /// The files whose presence a failure message tells.
    files: Vec<PathBuf>,
    /// Holds the reading thread back while it exists (see [`Drain::start_held`]).
    gate: Option<mpsc::Sender<()>>,
}

impl Drain {
    fn start(reader: Box<dyn Read + Send>) -> Self {
        Self::begin(reader, None)
    }

    /// A drain whose thread reads nothing of the child's output until [`Drain::release`]. On
    /// Windows `ConPTY` lets the child run only once the reader has answered its cursor query,
    /// which it does as it reads: the thread reads up to that query first, and holds back after it.
    fn start_held(reader: Box<dyn Read + Send>) -> Self {
        let (gate, held) = mpsc::channel();
        let mut drain = Self::begin(reader, Some(held));
        drain.gate = Some(gate);
        drain
    }

    /// Lets a held thread read on.
    fn release(&mut self) {
        self.gate = None;
    }

    fn begin(mut reader: Box<dyn Read + Send>, held: Option<Receiver<()>>) -> Self {
        let (tx, chunks) = mpsc::channel();
        thread::spawn(move || {
            if let Some(held) = held {
                #[cfg(windows)]
                {
                    if !read_up_to_query(reader.as_mut(), &tx) {
                        return;
                    }
                }
                // Returns when the gate is released, or dropped with it.
                let _ = held.recv();
            }
            let mut buf = [0_u8; 4096];
            let why = loop {
                match reader.read(&mut buf) {
                    Ok(0) => break "the terminal ended".to_owned(),
                    Ok(read) => {
                        if tx.send(Chunk::Data(buf[..read].to_vec())).is_err() {
                            return;
                        }
                    }
                    Err(error) => break format!("a read of the terminal failed: {error}"),
                }
            };
            let _ = tx.send(Chunk::End(why));
        });
        Self {
            chunks,
            seen: Vec::new(),
            closed: None,
            ended: Ended::NotSeen,
            files: Vec::new(),
            gate: None,
        }
    }

    /// Makes failure messages tell whether `file` exists.
    fn watching(mut self, file: &Path) -> Self {
        self.files.push(file.to_path_buf());
        self
    }

    fn take(&mut self, chunk: Chunk) {
        match chunk {
            Chunk::Data(bytes) => self.seen.extend(bytes),
            Chunk::End(why) => self.closed = Some(why),
        }
    }

    /// Whether `needle` shows within [`WAIT`].
    fn shows(&mut self, needle: &str) -> bool {
        self.shows_within(needle, WAIT)
    }

    /// Whether `needle` shows within `limit`.
    fn shows_within(&mut self, needle: &str, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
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
                Ok(chunk) => self.take(chunk),
                Err(_) => return false,
            }
        }
    }

    /// Takes in what the terminal shows for `window` (or until its reading ends).
    fn collect_for(&mut self, window: Duration) {
        let deadline = Instant::now() + window;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.chunks.recv_timeout(left) {
                Ok(chunk) => self.take(chunk),
                Err(_) => return,
            }
        }
    }

    /// What the terminal has shown so far, also after a timeout: the last [`TAIL`] bytes, escaped.
    fn seen_text(&mut self) -> String {
        while let Ok(chunk) = self.chunks.try_recv() {
            self.take(chunk);
        }
        let tail = &self.seen[self.seen.len().saturating_sub(TAIL)..];
        String::from_utf8_lossy(tail).escape_debug().to_string()
    }

    /// What every failure message ends with: how the child ended (the exit code in hex too), why
    /// the terminal's reading ended, the watched files and what the terminal showed.
    fn report(&mut self) -> String {
        let shown = self.seen_text();
        let ended = match self.ended {
            Ended::NotSeen => "the child was not seen to end".to_owned(),
            Ended::Signal => "the child ended with no exit code (a signal)".to_owned(),
            Ended::Code(code) => {
                format!("the child ended with the exit code {code} ({code:#010x})")
            }
        };
        let closed = self
            .closed
            .as_deref()
            .unwrap_or("the terminal's reading goes on");
        let files: Vec<String> = self
            .files
            .iter()
            .map(|file| {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                let state = if file.exists() { "exists" } else { "is absent" };
                format!("{name} {state}")
            })
            .collect();
        format!(
            "{ended}; {closed}; [{}]; the terminal showed (last {TAIL} bytes): \"{shown}\"",
            files.join(", ")
        )
    }
}

/// Reads from `reader` until the terminal's cursor query has gone by, sending what it reads to `tx`
/// (Windows). `false` when the terminal ended or failed first; its end is sent then.
#[cfg(windows)]
fn read_up_to_query(reader: &mut dyn Read, tx: &mpsc::Sender<Chunk>) -> bool {
    const QUERY: &[u8] = b"\x1b[6n";
    let mut seen = Vec::new();
    let mut buf = [0_u8; 4096];
    while !seen.windows(QUERY.len()).any(|window| window == QUERY) {
        let why = match reader.read(&mut buf) {
            Ok(read) if read > 0 => {
                seen.extend_from_slice(&buf[..read]);
                if tx.send(Chunk::Data(buf[..read].to_vec())).is_err() {
                    return false;
                }
                continue;
            }
            Ok(_) => "the terminal ended".to_owned(),
            Err(error) => format!("a read of the terminal failed: {error}"),
        };
        let _ = tx.send(Chunk::End(why));
        return false;
    }
    true
}

/// How a wait for a child ended: the child, back from the thread, and what the wait said.
type Waited = (PtyChild, Result<Option<i32>, PtyError>);

/// [`PtyChild::wait`] on a thread, so that a child that never ends cannot hang the test: `None`
/// when it has not ended within `limit`. The thread, and the child with it, is then left running.
fn wait_within(mut child: PtyChild, limit: Duration) -> Option<Waited> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = child.wait();
        let _ = tx.send((child, result));
    });
    rx.recv_timeout(limit).ok()
}

/// The exit code of `child` (`None`: a signal ended it), waiting for its end for at most [`WAIT`].
/// The child comes back with it. A child that does not end, or a wait that fails, fails the test
/// with the report of `drain`.
#[track_caller]
#[allow(
    clippy::panic,
    reason = "a test helper: a failing test is how it reports"
)]
fn wait_bounded(child: PtyChild, drain: &mut Drain) -> (PtyChild, Option<i32>) {
    match wait_within(child, WAIT) {
        Some((child, Ok(code))) => {
            drain.ended = Ended::from(code);
            (child, code)
        }
        Some((_, Err(error))) => {
            drain.collect_for(GRACE);
            panic!("waiting for the child failed: {error}; {}", drain.report());
        }
        None => {
            drain.collect_for(GRACE);
            panic!(
                "the child had not ended within {WAIT:?}; {}",
                drain.report()
            );
        }
    }
}

/// Fails the test with `what` and the report of `drain`. The child may have ended without the
/// test seeing it: a short wait tells how, and the last output is taken in first.
#[track_caller]
#[allow(
    clippy::panic,
    reason = "a test helper: a failing test is how it reports"
)]
fn fail(child: PtyChild, drain: &mut Drain, what: &str) -> ! {
    if let Some((_, Ok(code))) = wait_within(child, GRACE) {
        drain.ended = Ended::from(code);
    }
    drain.collect_for(GRACE);
    panic!("{what}; {}", drain.report());
}

/// Gives the child back once `needle` shows on its terminal; fails the test if it does not within
/// [`WAIT`].
#[track_caller]
fn expect_shows(child: PtyChild, drain: &mut Drain, needle: &str) -> PtyChild {
    if drain.shows(needle) {
        child
    } else {
        fail(
            child,
            drain,
            &format!("{needle:?} did not show within {WAIT:?}"),
        )
    }
}

/// The value of `result`; an error fails the test with it and the report of `drain`.
#[track_caller]
#[allow(
    clippy::panic,
    reason = "a test helper: a failing test is how it reports"
)]
fn expect_ok<T, E: Debug>(result: Result<T, E>, what: &str, drain: &mut Drain) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{what}: {error:?}; {}", drain.report()),
    }
}

/// Whether `file` exists within [`WAIT`]. A helper's own file is the only sign that it has
/// printed, so this is a bounded poll.
fn file_appears(file: &Path) -> bool {
    let deadline = Instant::now() + WAIT;
    while !file.exists() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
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
    // The base environment (`SystemRoot` on Windows, `SHELL` on Unix) is one of the names the
    // child is given, and the child must see these names and no other. Only CI shows whether
    // Windows adds any.
    let mut env: Vec<(String, String)> = base_env();
    env.push(("NIKA_PTY_ONE".to_owned(), "1".to_owned()));
    env.push(("NIKA_PTY_TWO".to_owned(), "a b = c ünï".to_owned()));
    env.sort();
    let cmd = command("pty_child_report", &extra, &env, &work);
    let mut child = spawn_pty(&cmd, PtySize::default()).unwrap();
    let mut drain = Drain::start(child.take_reader()).watching(&report);

    let (_child, code) = wait_bounded(child, &mut drain);
    assert_eq!(code, Some(0), "{}", drain.report());

    let seen = expect_ok(
        fs::read_to_string(&report),
        "reading the helper's report",
        &mut drain,
    );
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
    assert_eq!(lines("arg:"), expected_args, "{}", drain.report());
    let expected_env: Vec<String> = env
        .iter()
        .map(|(name, value)| format!("{}={}", name.escape_debug(), value.escape_debug()))
        .collect();
    // Foundation, which `press-and-hold` links into this test binary on macOS, adds this name to
    // the environment of its own process when it loads. nika does not pass it on: it is not in
    // the list the child is given.
    let foundation = "__CF_USER_TEXT_ENCODING";
    assert!(cmd.env.iter().all(|(name, _)| name != foundation));
    let mut seen_env = lines("env:");
    if cfg!(all(target_os = "macos", feature = "press-and-hold")) {
        seen_env.retain(|line| {
            line.split_once('=')
                .is_none_or(|(name, _)| name != foundation)
        });
    }
    assert_eq!(seen_env, expected_env, "{}", drain.report());
    let cwd = lines("cwd:");
    assert_eq!(
        fs::canonicalize(&cwd[0]).unwrap(),
        fs::canonicalize(&work).unwrap(),
        "{}",
        drain.report()
    );
}

#[test]
fn pos_exit_code_is_reported() {
    let temp = TempDir::new().unwrap();
    let mut child = start("pty_child_exit3", &[], temp.path());
    let mut drain = Drain::start(child.take_reader());

    let (_child, code) = wait_bounded(child, &mut drain);
    assert_eq!(code, Some(3), "{}", drain.report());
}

#[test]
fn pos_output_is_readable_after_a_fast_exit() {
    let temp = TempDir::new().unwrap();
    let done = temp.path().join("done");
    let mut child = start("pty_child_output", &[done.to_str().unwrap()], temp.path());
    let reader = child.take_reader();

    // The child has printed and is ending before anything reads of its output (macOS even keeps
    // it from ending until its output is read, so the exit itself is waited for after the read):
    // what it printed must still be there. On Windows the reader must read the cursor query
    // first, or `ConPTY` does not let the child run: the held drain does that and nothing more.
    let mut drain = Drain::start_held(reader).watching(&done);
    let appeared = file_appears(&done);
    drain.release();
    if !appeared {
        // Only now is the rest read, so the failure can tell what the terminal holds.
        fail(
            child,
            &mut drain,
            &format!("{} never appeared within {WAIT:?}", done.display()),
        );
    }

    let child = expect_shows(child, &mut drain, OUTPUT);
    let (_child, code) = wait_bounded(child, &mut drain);
    assert_eq!(code, Some(0), "{}", drain.report());
}

#[cfg(unix)]
#[test]
fn pos_a_signal_has_no_exit_code() {
    let temp = TempDir::new().unwrap();
    let mut child = start("pty_child_signal", &[], temp.path());
    let mut drain = Drain::start(child.take_reader());

    let (_child, code) = wait_bounded(child, &mut drain);
    assert_eq!(code, None, "{}", drain.report());
}

#[test]
fn pos_what_the_host_writes_reaches_the_child() {
    let temp = TempDir::new().unwrap();
    let report = temp.path().join("input.txt");
    let mut child = start("pty_child_input", &[report.to_str().unwrap()], temp.path());
    let mut drain = Drain::start(child.take_reader()).watching(&report);
    let mut writer = child.take_writer();

    // A carriage return is the Enter key of every terminal.
    if let Err(error) = writer.write_all(b"hello\r").and_then(|()| writer.flush()) {
        fail(
            child,
            &mut drain,
            &format!("writing to the child failed: {error}"),
        );
    }

    let (_child, code) = wait_bounded(child, &mut drain);
    assert_eq!(code, Some(0), "{}", drain.report());
    let got = expect_ok(
        fs::read_to_string(&report),
        "reading the helper's report",
        &mut drain,
    );
    assert_eq!(got, "got:hello", "{}", drain.report());
}

#[test]
fn pos_pid_and_start_name_the_running_child() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let mut child = start("pty_child_hold", &[stop.arg()], temp.path());
    let mut drain = Drain::start(child.take_reader());
    let child = expect_shows(child, &mut drain, READY);

    assert_ne!(child.pid(), std::process::id(), "{}", drain.report());
    // A running child has a start, and it is the one the OS names for that id.
    let Some(start) = child.start() else {
        fail(child, &mut drain, "a running child has no start")
    };
    assert_eq!(start_time(child.pid()), Ok(start), "{}", drain.report());

    stop.release();
    let (_child, code) = wait_bounded(child, &mut drain);
    assert_eq!(code, Some(0), "{}", drain.report());
}

#[test]
fn neg_missing_program_is_a_spawn_error() {
    let temp = TempDir::new().unwrap();
    let mut cmd = command("pty_child_hold", &[], &base_env(), temp.path());
    cmd.program = temp.path().join("no-such-program");

    assert!(matches!(
        spawn_pty(&cmd, PtySize::default()),
        Err(PtyError::Spawn(_))
    ));
}

#[test]
fn neg_an_empty_environment_is_refused() {
    let temp = TempDir::new().unwrap();
    let report = temp.path().join("report.txt");
    // A real helper that would write its file if it ran: Windows cannot start a program with no
    // environment (CreateProcessW fails with "the parameter is incorrect"), and on Unix the
    // library would add `SHELL` behind the host's back, so the host refuses on every OS.
    let cmd = command(
        "pty_child_report",
        &[report.to_str().unwrap()],
        &[],
        temp.path(),
    );

    match spawn_pty(&cmd, PtySize::default()) {
        Err(PtyError::Spawn(why)) => assert!(why.contains("environment"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(
        !report.exists(),
        "a program with no environment was started"
    );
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
            &base_env(),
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
        let cmd = command("pty_child_hold", &[], &base_env(), &cwd);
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
    let mut first = Drain::start(child.take_reader()).watching(&done);
    let _writer = child.take_writer();

    let mut second_reader = child.take_reader();
    let mut second_writer = child.take_writer();

    assert_eq!(
        second_reader.read(&mut [0_u8; 8]).unwrap(),
        0,
        "{}",
        first.report()
    );
    assert_eq!(
        second_writer.write(b"x").unwrap_err().kind(),
        ErrorKind::BrokenPipe,
        "{}",
        first.report()
    );
    // The first reader is the one that works: the second call took nothing from it.
    let child = expect_shows(child, &mut first, OUTPUT);
    let (_child, code) = wait_bounded(child, &mut first);
    assert_eq!(code, Some(0), "{}", first.report());
}

#[cfg(windows)]
#[test]
fn pos_agent_is_in_its_own_job_without_breakaway() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let (a, mut drain_a) = breakaway_agent("a", &stop, temp.path());
    let (b, mut drain_b) = breakaway_agent("b", &stop, temp.path());
    let (process_a, process_b) = (
        ProcessHandle::open(a.pid()).unwrap(),
        ProcessHandle::open(b.pid()).unwrap(),
    );

    assert!(
        a.job().contains(&process_a).unwrap(),
        "a: {}",
        drain_a.report()
    );
    assert!(
        b.job().contains(&process_b).unwrap(),
        "b: {}",
        drain_b.report()
    );
    assert!(
        !a.job().contains(&process_b).unwrap(),
        "a: {}",
        drain_a.report()
    );
    assert!(
        !b.job().contains(&process_a).unwrap(),
        "b: {}",
        drain_b.report()
    );

    stop.release();
    let (_a, code_a) = wait_bounded(a, &mut drain_a);
    assert_eq!(code_a, Some(0), "a: {}", drain_a.report());
    let (_b, code_b) = wait_bounded(b, &mut drain_b);
    assert_eq!(code_b, Some(0), "b: {}", drain_b.report());
}

/// Starts the helper that tries to break away from its job, named `name`, and waits until it is
/// ready: its report must say that the job refused.
#[cfg(windows)]
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a test folder's path is UTF-8 text"
)]
fn breakaway_agent(name: &str, stop: &Stop, folder: &Path) -> (PtyChild, Drain) {
    let report = folder.join(format!("{name}.txt"));
    let extra = [report.to_str().unwrap(), stop.arg()];
    let mut child = start("pty_child_breakaway_hold", &extra, folder);
    let mut drain = Drain::start(child.take_reader()).watching(&report);
    let child = expect_shows(child, &mut drain, READY);
    // A job that allows breakaway would let it start a process outside the job.
    let outcome = expect_ok(
        fs::read_to_string(&report),
        "reading the helper's report",
        &mut drain,
    );
    assert_eq!(outcome, "denied", "{name}: {}", drain.report());
    (child, drain)
}

#[cfg(windows)]
#[test]
fn pos_grandchild_started_after_100_ms_is_in_the_job() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let report = temp.path().join("grandchild.txt");
    let extra = [report.to_str().unwrap(), stop.arg()];
    let mut child = start("pty_child_grandchild", &extra, temp.path());
    let mut drain = Drain::start(child.take_reader()).watching(&report);
    let child = expect_shows(child, &mut drain, READY);
    let written = expect_ok(
        fs::read_to_string(&report),
        "reading the helper's report",
        &mut drain,
    );
    let pid: u32 = expect_ok(written.parse(), "reading the grandchild's id", &mut drain);
    let grandchild = ProcessHandle::open(pid).unwrap();

    assert!(
        child.job().contains(&grandchild).unwrap(),
        "{}",
        drain.report()
    );
    // The check tells jobs apart: a job nobody was put in does not hold it.
    assert!(
        !JobHandle::create().unwrap().contains(&grandchild).unwrap(),
        "{}",
        drain.report()
    );

    stop.release();
    let (_child, code) = wait_bounded(child, &mut drain);
    assert_eq!(code, Some(0), "{}", drain.report());
}

/// An agent's job ends what is in it when its last handle closes, which is when the host lets go of
/// the child. The process the child started has left the terminal, so only the job can end it.
#[cfg(windows)]
#[test]
fn pos_agent_job_kills_on_close() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let report = temp.path().join("detached.txt");
    let extra = [report.to_str().unwrap(), stop.arg()];
    let mut child = start("pty_child_detached_grandchild", &extra, temp.path());
    let mut drain = Drain::start(child.take_reader()).watching(&report);
    let child = expect_shows(child, &mut drain, READY);
    let written = expect_ok(
        fs::read_to_string(&report),
        "reading the helper's report",
        &mut drain,
    );
    let pid: u32 = expect_ok(written.parse(), "reading the grandchild's id", &mut drain);
    let began = expect_ok(
        start_time(pid),
        "reading the grandchild's start",
        &mut drain,
    );
    {
        // The job holds it, though it left the terminal.
        let grandchild = ProcessHandle::open(pid).unwrap();
        assert!(
            child.job().contains(&grandchild).unwrap(),
            "{}",
            drain.report()
        );
        // The handle is let go before the end is looked for: an ended process whose handle is
        // held can still be read.
    }

    // The test holds no other handle of the job: dropping the child closes the last one.
    drop(child);

    // The process may be reused under its id, so the start is compared too.
    let deadline = Instant::now() + WAIT;
    let mut gone = false;
    while !gone && Instant::now() < deadline {
        gone = start_time(pid) != Ok(began);
        if !gone {
            thread::sleep(Duration::from_millis(20));
        }
    }
    stop.release();

    assert!(
        gone,
        "the process in the agent's job outlived it: {}",
        drain.report()
    );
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
