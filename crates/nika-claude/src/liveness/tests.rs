//! The S20 table over `judge`, and three real processes.
//!
//! A helper child is this test binary run again on [`helper_waits_for_stdin_to_close`], which says
//! it is ready and then blocks on its stdin.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nika_kernel::ids::SessionId;
use nika_platform::procinfo::{ProcError, start_time, unix_ms};

use super::Liveness::{Ended, Same, Unverified};
use super::OsStart::{Ticks, UnixMs};
use super::{judge, liveness};
use crate::dates::ctime_ms;
use crate::registry::RegistryEntry;
use crate::testing::S1;

/// `Mon Dec 15 12:00:00 2025` UTC.
const T: u64 = 1_765_800_000_000;
const HELPER_VAR: &str = "NIKA_LIVENESS_HELPER";
const READY: &str = "liveness-helper-ready";
const WAIT: Duration = Duration::from_secs(5);

/// An entry of pid 4242.
fn e(proc_start: Option<&str>, updated_at: Option<u64>) -> RegistryEntry {
    RegistryEntry {
        pid: 4242,
        session: SessionId::parse(S1).unwrap(),
        cwd: None,
        name: None,
        name_by_user: false,
        status: None,
        background: false,
        job: None,
        parked_job: None,
        version: None,
        started_at: None,
        updated_at,
        proc_start: proc_start.map(str::to_owned),
        bridge: None,
    }
}

#[test]
fn pos_s20_the_same_process_is_the_same_in_every_format() {
    assert_eq!(judge(&e(Some("77"), None), Ok(Ticks(77))), Same);
    for text in [
        "Mon Dec 15 12:00:00 2025",
        "Mon Dec 15 07:00:00 2025", // a clock 5 h behind
        "Mon Dec 15 17:45:00 2025", // 5 h 45 ahead
        "Mon Dec 15 22:00:00 2025", // 10 h ahead
        "Tue Dec 16 02:00:00 2025", // 14 h ahead, the most there is
        "2025-12-15T12:00:00Z",
        "2025-12-15T12:00:00.900Z",
    ] {
        assert_eq!(
            judge(&e(Some(text), Some(T)), Ok(UnixMs(T))),
            Same,
            "{text}"
        );
    }
}

#[test]
fn neg_s20_a_reused_pid_is_not_the_recorded_process() {
    assert_eq!(judge(&e(Some("77"), None), Ok(Ticks(78))), Ended);
    for digits in ["077", "99999999999999999999999"] {
        assert_eq!(judge(&e(Some(digits), None), Ok(Ticks(77))), Ended);
    }
    for text in [
        "Mon Dec 15 12:00:01 2025",
        "Mon Dec 15 07:00:01 2025",
        "Sun Dec 14 12:00:00 2025", // 24 h
        "Tue Dec 16 02:15:00 2025", // 14 h 15
        "2025-12-15T12:00:01Z",
        "2025-12-15T07:00:00Z", // a zone was given
    ] {
        assert_eq!(
            judge(&e(Some(text), Some(T)), Ok(UnixMs(T))),
            Ended,
            "{text}"
        );
    }
}

#[test]
fn neg_s20_a_process_younger_than_the_file_is_not_its_writer() {
    for text in [
        None,
        Some("77"),
        Some("whatever"),
        Some("Mon Dec 15 11:45:00 2025"),
    ] {
        let older = e(text, Some(T - 60_001));
        assert_eq!(judge(&older, Ok(UnixMs(T))), Ended, "{text:?}");
        let near = e(text, Some(T - 60_000));
        assert!(judge(&near, Ok(UnixMs(T))).is_live(), "{text:?}");
    }
}

#[test]
fn pos_s20_a_start_equal_to_the_second_wins_over_an_old_updated_at() {
    for text in ["Mon Dec 15 12:00:00 2025", "2025-12-15T12:00:00Z"] {
        let set_back = e(Some(text), Some(T - 60_001));
        assert_eq!(judge(&set_back, Ok(UnixMs(T + 999))), Same, "{text}");
    }
}

#[test]
fn neg_s20_a_start_that_only_nearly_matches_does_not_win_over_an_old_updated_at() {
    for text in ["Mon Dec 15 11:45:00 2025", "2025-12-15T12:00:01Z"] {
        let set_back = e(Some(text), Some(T - 60_001));
        assert_eq!(judge(&set_back, Ok(UnixMs(T))), Ended, "{text}");
    }
}

#[test]
fn pos_what_cannot_be_compared_stays_live() {
    let cases = [
        (None, Ok(UnixMs(T))),
        (Some("hello 1"), Ok(UnixMs(T))),
        (Some("2025"), Ok(UnixMs(T))),
        (Some("77"), Ok(UnixMs(T))),
        (None, Ok(Ticks(77))),
        (Some("Mon Dec 15 12:00:00 2025"), Ok(Ticks(77))),
        (Some("2025-12-15T12:00:00Z"), Ok(Ticks(77))),
        (Some("77"), Err(ProcError::Denied)),
        (Some("77"), Err(ProcError::Unreadable)),
    ];
    for (text, found) in cases {
        let answer = judge(&e(text, Some(T)), found);
        assert_eq!(answer, Unverified, "{text:?} {found:?}");
        assert!(answer.is_live());
    }
}

#[test]
fn neg_a_ctime_start_without_updated_at_proves_nothing() {
    for text in [
        "Mon Dec 15 12:00:00 2025",
        "Mon Dec 15 11:45:00 2025",
        "Mon Dec 15 12:00:01 2025",
    ] {
        assert_eq!(
            judge(&e(Some(text), None), Ok(UnixMs(T))),
            Unverified,
            "{text}"
        );
    }
    // A zone was given: there is no gap to close.
    let zoned = e(Some("2025-12-15T12:00:01Z"), None);
    assert_eq!(judge(&zoned, Ok(UnixMs(T))), Ended);
}

#[test]
fn neg_a_pid_that_is_gone_is_ended_whatever_the_file_says() {
    for text in [
        None,
        Some("77"),
        Some("Mon Dec 15 12:00:00 2025"),
        Some("2025-12-15T12:00:00Z"),
        Some("whatever"),
    ] {
        let answer = judge(&e(text, Some(T)), Err(ProcError::Gone));
        assert_eq!(answer, Ended, "{text:?}");
        assert!(!answer.is_live());
    }
}

/// The helper child's entry point. Started by [`Helper::start`] only.
#[test]
#[ignore = "helper process of the liveness tests, started by them with NIKA_LIVENESS_HELPER set"]
fn helper_waits_for_stdin_to_close() {
    if std::env::var_os(HELPER_VAR).is_none() {
        return;
    }
    writeln!(std::io::stdout(), "{READY}").unwrap();
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
}

/// A helper child, killed when it is dropped.
struct Helper {
    child: Child,
    /// Held open so that the child keeps waiting.
    _stdin: Option<ChildStdin>,
}

impl Helper {
    /// Starts the helper and returns once it has printed its ready line.
    fn start() -> Self {
        let (_, module) = module_path!().split_once("::").unwrap();
        let name = format!("{module}::helper_waits_for_stdin_to_close");
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            // One test thread, as on a one-CPU machine: libtest then prints the test's name in
            // front of the ready line.
            .args([
                "--ignored",
                "--exact",
                &name,
                "--nocapture",
                "--test-threads=1",
            ])
            .env_clear()
            .env(HELPER_VAR, "1");
        // A Windows process started with no environment at all may fail to load its libraries.
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let helper = Self {
            child,
            _stdin: stdin,
        };
        let (ready, seen) = mpsc::channel();
        // The thread reads to the end, so the child never writes into a closed pipe.
        thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if line.ends_with(READY) {
                    let _ = ready.send(());
                }
            }
        });
        seen.recv_timeout(WAIT).expect("the helper did not start");
        helper
    }

    /// Kills the child and waits for its end; false when it did not end in time.
    fn kill_and_wait(&mut self) -> bool {
        let _ = self.child.kill();
        let deadline = Instant::now() + WAIT;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                _ => return false,
            }
        }
    }

    /// Ends the child, and fails the test when it does not end.
    fn end(&mut self) {
        assert!(self.kill_and_wait(), "the helper did not end");
    }

    /// The entry Claude would have written for this child now, and its start in Unix
    /// milliseconds (`None` on Linux).
    fn entry(&self) -> (RegistryEntry, Option<u64>) {
        let start = start_time(self.child.id()).unwrap();
        let ms = unix_ms(start);
        let text = ms.map_or_else(|| start.0.to_string(), ctime);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let mut entry = e(Some(&text), Some(u64::try_from(now.as_millis()).unwrap()));
        entry.pid = self.child.id();
        (entry, ms)
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // No panic here: a second one while a test unwinds would abort the whole test binary.
        let _ = self.kill_and_wait();
    }
}

/// `ms` in the `ctime` form, as UTC.
fn ctime(ms: u64) -> String {
    let leap = |year: u64| {
        (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
    };
    let seconds = ms / 1000;
    let mut days = seconds / 86_400;
    let weekday =
        ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][usize::try_from(days % 7).unwrap()];
    let mut year = 1970;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let february = 28 + u64::from(leap(year));
    let lengths = [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let names = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut month = 0;
    while days >= lengths[month] {
        days -= lengths[month];
        month += 1;
    }
    format!(
        "{weekday} {} {:2} {:02}:{:02}:{:02} {year}",
        names[month],
        days + 1,
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

#[test]
fn pos_the_test_formatter_writes_what_ctime_ms_reads() {
    assert_eq!(ctime(T), "Mon Dec 15 12:00:00 2025");
    for ms in [0, 951_782_400_000, 1_709_251_199_000, T + 59_000] {
        assert_eq!(ctime_ms(&ctime(ms)), Some(ms), "{ms}");
    }
}

#[test]
fn pos_s20_a_real_child_is_live() {
    let helper = Helper::start();
    let (entry, _) = helper.entry();
    assert_eq!(liveness(&entry), Same, "{:?}", entry.proc_start);
}

#[test]
fn neg_s20_a_real_child_with_another_start_reads_as_ended() {
    let helper = Helper::start();
    let (entry, ms) = helper.entry();
    let mut other = entry.clone();
    // A second earlier as text, or on Linux one tick later.
    let next_tick = || {
        let ticks: u64 = entry.proc_start.as_deref().unwrap().parse().unwrap();
        (ticks + 1).to_string()
    };
    other.proc_start = Some(ms.map_or_else(next_tick, |ms| ctime(ms - 1000)));
    assert_eq!(liveness(&other), Ended, "{:?}", other.proc_start);

    // No start text: only the file's time can tell, and Linux has no clock start to hold it to.
    let mut older = entry.clone();
    older.proc_start = None;
    older.updated_at = Some(ms.or(entry.updated_at).unwrap() - 120_000);
    let expected = if ms.is_some() { Ended } else { Unverified };
    assert_eq!(liveness(&older), expected);
}

#[test]
fn neg_s20_a_child_that_ended_reads_as_ended() {
    let mut helper = Helper::start();
    let (entry, _) = helper.entry();
    helper.end();
    assert_eq!(liveness(&entry), Ended);
}
