//! The resize of a terminal, and how its reader and a waiting write come to an end.
//!
//! Every wait here is at most [`LIMIT`]. Every helper that stays is let go by a [`Stop`] file, or
//! is ended by the pid the test holds, also when an assertion fails.

use nika_platform::pty::PtyResizer;

use super::*;

/// The longest wait of these tests.
const LIMIT: Duration = Duration::from_secs(5);
/// What the flooding helper says after its output.
const FLOODED: &str = "PTY-FLOODED-MARK";
/// What the helper that leaves a process behind says before it ends.
#[cfg(target_os = "linux")]
const LAST_WORDS: &str = "last words";

/// The name of a helper of this file, as `--exact` takes it.
fn helper(name: &str) -> String {
    format!("resize_and_end::{name}")
}

/// Fails the test unless `needle` shows within [`LIMIT`].
#[track_caller]
fn expect_within(drain: &mut Drain, needle: &str) {
    let shown = drain.shows_within(needle, LIMIT);
    assert!(
        shown,
        "{needle:?} did not show within {LIMIT:?}; {}",
        drain.report()
    );
}

/// The child back and how it ended, waiting for at most [`LIMIT`].
#[track_caller]
#[allow(
    clippy::panic,
    reason = "a test helper: a failing test is how it reports"
)]
fn ended_within(child: PtyChild, drain: &mut Drain) -> (PtyChild, Option<i32>) {
    let Some((child, code)) = wait_within(child, LIMIT) else {
        panic!("no end in {LIMIT:?}; {}", drain.report());
    };
    let code = expect_ok(code, "waiting for the child", drain);
    drain.ended = Ended::from(code);
    (child, code)
}

/// The size of the terminal of this process.
#[cfg(unix)]
#[allow(unsafe_code, reason = "ioctl fills a winsize this function owns")]
fn own_size() -> (u16, u16) {
    let mut size = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ writes one `winsize`, which is what the pointer points at.
    let result = unsafe { libc::ioctl(0, libc::TIOCGWINSZ, &raw mut size) };
    assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
    (size.ws_col, size.ws_row)
}

/// Prints the size of its terminal for each of two input lines.
#[cfg(unix)]
#[test]
#[ignore = "helper process of the pty tests, started by them"]
fn pty_child_size() {
    let own = own_args();
    for _ in 0..2 {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        let (cols, rows) = own_size();
        say(&format!("SIZE {cols} {rows};"));
    }
    hold_until(Path::new(&own[0]));
}

/// Puts its terminal in raw mode (Unix: a terminal that reads lines drops what does not fit, so a
/// write to it never waits), says it is ready and never reads.
#[test]
#[ignore = "helper process of the pty tests, started by them"]
fn pty_child_never_reads() {
    let own = own_args();
    #[cfg(unix)]
    raw_mode();
    say(READY);
    hold_until(Path::new(&own[0]));
}

/// Puts the terminal of this process in raw mode.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "the termios calls take a struct this function owns"
)]
fn raw_mode() {
    // SAFETY: a `termios` is plain numbers, for which all zeros is a value.
    let mut mode: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: `tcgetattr` writes one `termios` to the pointer.
    assert_eq!(unsafe { libc::tcgetattr(0, &raw mut mode) }, 0);
    // SAFETY: `cfmakeraw` changes the `termios` the pointer points at.
    unsafe { libc::cfmakeraw(&raw mut mode) };
    // SAFETY: `tcsetattr` reads one `termios` from the pointer.
    let set = unsafe { libc::tcsetattr(0, libc::TCSANOW, &raw const mode) };
    assert_eq!(set, 0);
}

/// Prints 64 KiB, then [`FLOODED`], and stays.
#[test]
#[ignore = "helper process of the pty tests, started by them"]
fn pty_child_floods() {
    let own = own_args();
    let line = format!("{}\n", "x".repeat(63));
    say(&line.repeat(1024));
    say(FLOODED);
    hold_until(Path::new(&own[0]));
}

/// Starts a process that holds this terminal and ignores the hang-up (it holds until the file of
/// its second argument exists, at most [`HOLD_CAP`]), writes its id to the file of the first,
/// says [`LAST_WORDS`] and ends.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "helper process of the pty tests, started by them"]
#[allow(unsafe_code, reason = "signal takes a plain number and SIG_IGN")]
#[allow(
    clippy::zombie_processes,
    reason = "the sleeper must outlive this process: the test ends it by its id"
)]
fn pty_child_leaves_sleeper() {
    let own = own_args();
    // SAFETY: ignoring a signal installs no handler; the sleeper started below inherits it.
    unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };
    let sleeper = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "pty_child_hold", "--nocapture"])
        .arg(&own[1])
        .spawn()
        .unwrap();
    fs::write(&own[0], sleeper.id().to_string()).unwrap();
    say(LAST_WORDS);
}

/// Ends the process of this id when dropped.
#[cfg(target_os = "linux")]
struct KillOnDrop(libc::pid_t);

#[cfg(target_os = "linux")]
impl Drop for KillOnDrop {
    #[allow(unsafe_code, reason = "kill takes two plain numbers")]
    fn drop(&mut self) {
        // SAFETY: no pointer; the id is that of a process this test's child started.
        unsafe { libc::kill(self.0, libc::SIGKILL) };
    }
}

#[test]
fn neg_a_helper_lets_go_when_the_folder_of_its_file_is_gone() {
    let temp = TempDir::new().unwrap();
    let stop = temp.path().join("gone").join("stop");
    let (tx, returned) = mpsc::channel();

    thread::spawn(move || {
        hold_until(&stop);
        let _ = tx.send(());
    });

    assert_eq!(returned.recv_timeout(LIMIT), Ok(()));
}

#[test]
fn pos_a_resize_reaches_the_program() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let size = PtySize {
        rows: 40,
        cols: 120,
    };
    let smaller = PtySize { rows: 24, cols: 80 };
    #[cfg(unix)]
    let program = helper("pty_child_size");
    #[cfg(windows)]
    let program = "pty_child_hold".to_owned();
    let cmd = command(&program, &[stop.arg()], &base_env(), temp.path());
    let mut child = spawn_pty(&cmd, size).unwrap();
    let mut drain = Drain::start(child.take_reader());
    let resizer: PtyResizer = child.resizer();

    // Windows: only that the call answers. That the program sees the size is E4.3 Task 1's test.
    #[cfg(windows)]
    {
        expect_within(&mut drain, READY);
        expect_ok(resizer.resize(smaller), "resize", &mut drain);
    }
    #[cfg(unix)]
    {
        let mut writer = child.take_writer();
        writer.write_all(b"\r").unwrap();
        expect_within(&mut drain, "SIZE 120 40;");
        expect_ok(resizer.clone().resize(smaller), "resize", &mut drain);
        writer.write_all(b"\r").unwrap();
        expect_within(&mut drain, "SIZE 80 24;");
    }
}

#[test]
fn neg_a_resize_after_the_child_is_dropped_fails() {
    let temp = TempDir::new().unwrap();
    let mut child = start("pty_child_exit3", &[], temp.path());
    let mut drain = Drain::start(child.take_reader());
    let resizer = child.resizer();
    let (child, _) = ended_within(child, &mut drain);
    drop(child);

    let refused = resizer.resize(PtySize::default());

    assert_eq!(refused.map_err(|e| e.kind()), Err(ErrorKind::NotFound));
}

#[cfg(target_os = "linux")]
#[test]
fn neg_a_grandchild_that_holds_the_terminal_does_not_keep_the_reader() {
    let temp = TempDir::new().unwrap();
    let pid_file = temp.path().join("sleeper.pid");
    let stop = Stop::in_folder(temp.path());
    let mut child = start(
        &helper("pty_child_leaves_sleeper"),
        &[pid_file.to_str().unwrap(), stop.arg()],
        temp.path(),
    );
    let mut drain = Drain::start(child.take_reader()).watching(&pid_file);
    let (child, code) = ended_within(child, &mut drain);
    // Declared after `stop`, so dropped before it: the sleeper is still there to be ended.
    let sleeper = KillOnDrop(fs::read_to_string(&pid_file).unwrap().parse().unwrap());
    assert_eq!(code, Some(0), "{}", drain.report());
    // The sleeper is up: it prints nothing after this, so the closed terminal cannot fail it.
    expect_within(&mut drain, READY);

    drop(child);
    drain.collect_for(LIMIT);

    let closed = drain.closed.clone();
    assert_eq!(
        closed.as_deref(),
        Some("the terminal ended"),
        "{}",
        drain.report()
    );
    expect_within(&mut drain, LAST_WORDS);
    // The sleeper still runs, so it was not its end that ended the reader.
    assert!(start_time(u32::try_from(sleeper.0).unwrap()).is_ok());
}

/// Says [`LAST_WORDS`] and ends.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "helper process of the pty tests, started by them"]
fn pty_child_says_last_words() {
    say(LAST_WORDS);
}

#[cfg(target_os = "linux")]
#[test]
fn pos_output_unread_when_the_child_is_dropped_still_arrives() {
    let temp = TempDir::new().unwrap();
    let mut child = start(&helper("pty_child_says_last_words"), &[], temp.path());
    let mut drain = Drain::start_held(child.take_reader());
    let (child, code) = ended_within(child, &mut drain);
    assert_eq!(code, Some(0), "{}", drain.report());

    drop(child);
    drain.release();
    drain.collect_for(LIMIT);

    let closed = drain.closed.clone();
    assert_eq!(
        closed.as_deref(),
        Some("the terminal ended"),
        "{}",
        drain.report()
    );
    expect_within(&mut drain, LAST_WORDS);
}

#[test]
fn neg_a_blocked_write_ends_with_the_program() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let mut child = start(&helper("pty_child_never_reads"), &[stop.arg()], temp.path());
    let mut drain = Drain::start(child.take_reader());
    expect_within(&mut drain, READY);
    let mut writer = child.take_writer();
    let (tx, written) = mpsc::channel();
    thread::spawn(move || {
        let outcome = writer.write_all(&vec![b'a'; 4 << 20]);
        drop(writer);
        let _ = tx.send(outcome.map_err(|e| e.kind()));
    });
    // Unix: the write waits for a program that never reads. `ConPTY` may take it all.
    #[cfg(unix)]
    assert!(written.recv_timeout(Duration::from_millis(500)).is_err());

    child.kill().unwrap();
    let (child, _) = ended_within(child, &mut drain);
    drop(child);
    let outcome = written.recv_timeout(LIMIT);

    assert!(outcome.is_ok(), "the write did not end; {}", drain.report());
    #[cfg(unix)]
    assert!(outcome.unwrap().is_err(), "all of it was taken");
}

#[test]
fn pos_a_killed_child_is_gone_after_the_wait_while_a_reader_runs() {
    let temp = TempDir::new().unwrap();
    let stop = Stop::in_folder(temp.path());
    let mut child = start(&helper("pty_child_floods"), &[stop.arg()], temp.path());
    let mut drain = Drain::start(child.take_reader());
    expect_within(&mut drain, FLOODED);
    #[cfg(unix)]
    let (pid, started) = (child.pid(), child.start().unwrap());

    child.kill().unwrap();
    let (_child, code) = ended_within(child, &mut drain);

    // The program was held by the stop file, which does not exist: the kill ended it.
    assert!(!stop.0.exists());
    #[cfg(unix)]
    {
        assert_eq!(code, None);
        assert_ne!(start_time(pid), Ok(started));
    }
    #[cfg(windows)]
    assert_ne!(code, Some(0));
}
