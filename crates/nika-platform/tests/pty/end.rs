//! Ending a program by force (`PtyEnder`): what it takes with it, and what it never touches.
//!
//! Every process here is one a test started itself. A helper that stays also goes away when the
//! test's folder does.

// `allow-unwrap-in-tests` covers the tests, not the functions that set them up.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a setup that fails must fail its test"
)]

use nika_platform::procinfo::ProcError;
use nika_platform::pty::PtyEnder;

use super::*;

/// The longest wait of these tests.
const LIMIT: Duration = Duration::from_secs(5);

/// How long a process is watched that must stay.
const STAYS: Duration = Duration::from_millis(200);

/// The name of a helper of this file, as `--exact` takes it.
fn helper(name: &str) -> String {
    format!("end::{name}")
}

/// Waits for the file named by its third argument, which the test writes once the start has
/// returned (on Windows the program's job is assigned by then). Starts a process of its own that
/// ignores a hang-up (a program that leads a terminal and ends hangs up what it started), writes
/// its id to the file named by its first argument once that process is ready, says it is ready
/// and waits for the file named by its second argument; with a fourth argument it ends at once,
/// leaving what it started.
#[test]
#[ignore = "helper process of the pty tests, started by them"]
#[allow(
    clippy::zombie_processes,
    reason = "the grandchild must outlive this process: the test looks for it"
)]
fn pty_child_family() {
    let own = own_args();
    hold_until(Path::new(&own[2]));
    let ready = format!("{}.ready", own[0]);
    let grandchild = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            &helper("pty_child_deaf"),
            "--nocapture",
        ])
        .args([&ready, &own[1]])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let until = Instant::now() + LIMIT;
    while !Path::new(&ready).exists() && Instant::now() < until {
        thread::sleep(Duration::from_millis(5));
    }
    fs::write(&own[0], grandchild.id().to_string()).unwrap();
    say(READY);
    if own.len() < 4 {
        hold_until(Path::new(&own[1]));
    }
}

/// Ignores a hang-up, writes the file named by its first argument and waits for the second.
#[test]
#[ignore = "helper process of the pty tests, started by them"]
#[cfg_attr(unix, allow(unsafe_code, reason = "signal takes two plain values"))]
fn pty_child_deaf() {
    let own = own_args();
    #[cfg(unix)]
    // SAFETY: `SIG_IGN` is no handler that could run; only this helper's own action changes.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
    fs::write(&own[0], "").unwrap();
    hold_until(Path::new(&own[1]));
}

/// A program in a terminal and the process it started.
struct Family {
    child: Option<PtyChild>,
    grandchild: u32,
    drain: Drain,
    stop: PathBuf,
    _dir: TempDir,
}

impl Family {
    /// Starts one; with `leave` the program ends at once and what it started stays.
    fn start(leave: bool) -> Self {
        let dir = TempDir::new().unwrap();
        let pid_file = dir.path().join("pid");
        let stop = dir.path().join("stop");
        let go = dir.path().join("go");
        let mut extra = [&pid_file, &stop, &go]
            .map(|path| path.to_str().unwrap())
            .to_vec();
        if leave {
            extra.push("leave");
        }
        let mut child = start(&helper("pty_child_family"), &extra, dir.path());
        // Only now may it end: its group was read while it lived (a program that is over before
        // that has none on macOS).
        fs::write(&go, "").unwrap();
        let mut drain = Drain::start(child.take_reader());
        assert!(
            drain.shows_within(READY, LIMIT),
            "no family; {}",
            drain.report()
        );
        let grandchild = fs::read_to_string(&pid_file).unwrap().parse().unwrap();
        Self {
            child: Some(child),
            grandchild,
            drain,
            stop,
            _dir: dir,
        }
    }

    fn child(&self) -> &PtyChild {
        self.child.as_ref().unwrap()
    }

    fn ender(&self) -> PtyEnder {
        self.child().ender()
    }

    /// Waits for the program to have ended and reaps it, for at most [`LIMIT`].
    fn reap(&mut self) -> Option<i32> {
        let child = self.child.take().unwrap();
        let (child, code) = wait_within(child, LIMIT).expect("the program did not end");
        self.child = Some(child);
        code.unwrap()
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        let _ = fs::write(&self.stop, "");
    }
}

/// Whether the process `pid` is gone within `limit`.
fn gone_within(pid: u32, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    loop {
        if matches!(start_time(pid), Err(ProcError::Gone)) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Returns once the program `pid` has ended, leaving it to be reaped.
#[cfg(unix)]
#[allow(unsafe_code, reason = "waitid fills a siginfo_t this function owns")]
fn wait_unreaped(pid: u32) {
    let until = Instant::now() + LIMIT;
    loop {
        // SAFETY: an all-zero `siginfo_t` is a valid value.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is owned here and writable; `WNOWAIT` leaves the child to be reaped by
        // its owner.
        let seen = unsafe {
            libc::waitid(
                libc::P_PID,
                pid,
                &raw mut info,
                libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
            )
        };
        assert_eq!(seen, 0, "{}", std::io::Error::last_os_error());
        // SAFETY: `waitid` filled the value, or left it zeroed when the child still runs.
        if unsafe { info.si_pid() } != 0 {
            return;
        }
        assert!(Instant::now() < until, "the program did not end");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn pos_ending_a_program_ends_what_it_started() {
    let mut family = Family::start(false);

    family.ender().end().expect("end");

    assert_eq!(family.reap().filter(|_| cfg!(unix)), None, "by a signal");
    assert!(
        gone_within(family.grandchild, LIMIT),
        "{}",
        family.drain.report()
    );
}

/// The program is over and nobody has reaped it: what it started is still in its group.
#[cfg(unix)]
#[test]
fn pos_ending_a_program_that_ended_unreaped_ends_what_it_left() {
    let family = Family::start(true);
    wait_unreaped(family.child().pid());

    family.ender().end().expect("end");

    assert!(gone_within(family.grandchild, LIMIT));
}

#[cfg(unix)]
#[test]
fn pos_ending_a_program_that_ended_and_left_nothing_is_no_error() {
    let dir = TempDir::new().unwrap();
    let (ready, go) = (dir.path().join("ready"), dir.path().join("go"));
    let extra = [ready.to_str().unwrap(), go.to_str().unwrap()];
    let mut child = start(&helper("pty_child_deaf"), &extra, dir.path());
    let ender = child.ender();
    let _drain = Drain::start(child.take_reader());
    fs::write(&go, "").unwrap();
    wait_unreaped(child.pid());

    assert!(ender.end().is_ok());
}

/// The host always has a thread in the wait: it must not count as a reaping.
#[test]
fn pos_a_program_that_is_being_waited_for_can_be_ended() {
    let mut family = Family::start(false);
    let ender = family.ender();
    let child = family.child.take().unwrap();
    let (done, waited) = mpsc::channel();
    thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
        let _ = done.send(child);
    });
    // Time for the thread to be in its wait; a test that reaches it too early passes anyway.
    thread::sleep(STAYS);

    ender.end().expect("end");

    let child = waited.recv_timeout(LIMIT).expect("the program did not end");
    assert!(gone_within(family.grandchild, LIMIT));
    family.child = Some(child);
}

#[test]
fn neg_ending_a_program_that_was_waited_for_signals_nothing() {
    let mut family = Family::start(true);
    let ender = family.ender();
    family.reap();

    ender.end().expect("it had ended");

    assert!(!gone_within(family.grandchild, STAYS), "it was signalled");
}

#[test]
fn neg_ending_one_program_leaves_another_alone() {
    let ended = Family::start(false);
    let other = Family::start(false);

    ended.ender().end().expect("end");

    assert!(gone_within(ended.grandchild, LIMIT));
    assert!(!gone_within(other.grandchild, STAYS));
    assert!(start_time(other.child().pid()).is_ok());
}
