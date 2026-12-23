//! Tests of the process facts. They run on the OS they are built for: macOS locally, Linux and
//! Windows in CI. The Linux stat parser has its own tests (in `linux.rs`) that run everywhere.
//!
//! A helper child is this test binary run again on [`helper_blocks_until_stdin_closes`], which
//! says it is ready and then blocks reading stdin until the parent closes the pipe. No test
//! sleeps: the parent waits for the ready line, and ends the child by closing the pipe.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

use super::{
    ProcError, ProcStart, clock_now, executable, filetime_since_1601, own_exe_realpath, start_time,
    unix_ms,
};

#[test]
fn pos_unix_ms_of_a_start() {
    #[cfg(target_os = "macos")]
    assert_eq!(
        unix_ms(ProcStart(1_765_800_000_123_999)),
        Some(1_765_800_000_123)
    );
    #[cfg(windows)]
    {
        assert_eq!(
            unix_ms(ProcStart(134_102_736_000_000_000)),
            Some(1_765_800_000_000)
        );
        assert_eq!(unix_ms(ProcStart(1)), None);
    }
    #[cfg(target_os = "linux")]
    assert_eq!(unix_ms(ProcStart(77)), None);
}

/// Set only by the tests that start a helper, so a plain `--ignored` run does nothing.
const HELPER_VAR: &str = "NIKA_PROCINFO_HELPER";
/// The line the helper prints once it is about to block.
const READY: &str = "procinfo-helper-ready";

/// How far a start may read before a clock read made earlier: Windows stamps a process with the
/// coarse system time (a tick, at most 15.6 ms behind), while `clock_now` reads the precise one.
#[cfg(windows)]
const COARSE: u64 = 200_000; // 20 ms in 100 ns units
#[cfg(not(windows))]
const COARSE: u64 = 0;

/// The helper child's entry point. Started by [`Helper::start`] only.
#[test]
#[ignore = "helper process of the procinfo tests, started by them with NIKA_PROCINFO_HELPER set"]
fn helper_blocks_until_stdin_closes() {
    if std::env::var_os(HELPER_VAR).is_none() {
        return;
    }
    // The ready line is how the parent knows this helper is blocking.
    writeln!(std::io::stdout(), "{READY}").unwrap();
    // Blocks until the parent closes its end of the pipe.
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
}

/// A helper child that blocks until its stdin pipe is closed. Dropping it closes the pipe and
/// waits for the child, so no failure leaves one behind.
struct Helper {
    child: Child,
    stdin: Option<ChildStdin>,
    /// Kept open so the child never writes into a closed pipe.
    _stdout: BufReader<ChildStdout>,
}

impl Helper {
    /// Starts the helper and returns once it has printed its ready line.
    fn start() -> Self {
        let exe = std::env::current_exe().unwrap();
        // `nika_platform::procinfo::tests` becomes `procinfo::tests`, the name libtest knows.
        let (_, module) = module_path!().split_once("::").unwrap();
        let name = format!("{module}::helper_blocks_until_stdin_closes");
        let mut command = Command::new(exe);
        command
            .args(["--ignored", "--exact", &name, "--nocapture"])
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
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        // libtest prints its own lines first; the ready line comes from the test body.
        let mut seen = String::new();
        loop {
            let mut line = String::new();
            let read = stdout.read_line(&mut line).unwrap();
            assert!(
                read > 0,
                "the helper ended before it was ready; its output: {seen:?}"
            );
            if line.trim_end() == READY {
                break;
            }
            seen.push_str(&line);
        }
        Self {
            child,
            stdin,
            _stdout: stdout,
        }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Lets the child end, without waiting for it.
    fn close_stdin(&mut self) {
        self.stdin = None;
    }

    /// Ends the child and waits for it. The `Child` stays here, so on Windows its handle stays
    /// open, as a program holding one would keep it.
    fn finish(&mut self) {
        self.close_stdin();
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.close_stdin();
        let _ = self.child.wait();
    }
}

#[test]
fn pos_own_start_time_is_stable() {
    let me = std::process::id();
    let first = start_time(me);
    assert!(first.is_ok(), "{first:?}");
    assert_eq!(first, start_time(me));
}

#[test]
fn pos_child_started_after_me() {
    let helper = Helper::start();
    let mine = start_time(std::process::id()).unwrap();
    let child = start_time(helper.pid()).unwrap();
    assert!(child >= mine, "child {child:?}, me {mine:?}");
}

#[test]
fn pos_a_childs_start_lies_between_two_clock_reads() {
    // `clock_now` must read the clock `start_time` reports, in its unit: no other unit or
    // clock puts a child's start between two reads made around its start.
    let before = clock_now();
    let helper = Helper::start();
    let child = start_time(helper.pid()).unwrap();
    let after = clock_now();
    assert!(
        before.0 - COARSE <= child.0,
        "before {before:?}, child {child:?}"
    );
    assert!(child <= after, "child {child:?}, after {after:?}");
}

#[test]
fn pos_executable_of_a_child_is_its_binary() {
    let helper = Helper::start();
    let binary = fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    assert_eq!(executable(helper.pid()), Ok(binary));
}

#[test]
fn pos_own_executable_is_own_exe_realpath() {
    let own = own_exe_realpath().unwrap();
    assert_eq!(executable(std::process::id()), Ok(own));
}

#[test]
fn pos_own_exe_realpath_is_an_absolute_file_that_is_already_canonical() {
    let own = own_exe_realpath().unwrap();
    assert!(own.is_absolute());
    assert!(own.is_file());
    assert_eq!(fs::canonicalize(&own).unwrap(), own);
}

#[test]
fn neg_dead_pid_is_gone() {
    let mut helper = Helper::start();
    let pid = helper.pid();
    assert!(start_time(pid).is_ok());
    helper.finish();
    // The `Child` is still alive here: on Windows its handle keeps the process object, and
    // still the process is gone.
    assert_eq!(start_time(pid), Err(ProcError::Gone));
    assert_eq!(executable(pid), Err(ProcError::Gone));
}

#[test]
fn neg_pid_zero_is_gone() {
    assert_eq!(start_time(0), Err(ProcError::Gone));
    assert_eq!(executable(0), Err(ProcError::Gone));
}

#[test]
fn neg_pid_out_of_range_is_gone() {
    assert_eq!(start_time(u32::MAX), Err(ProcError::Gone));
    assert_eq!(executable(u32::MAX), Err(ProcError::Gone));
}

#[test]
fn pos_a_filetime_counts_100_ns_steps_since_1601() {
    let unix_epoch = 116_444_736_000_000_000;
    assert_eq!(filetime_since_1601(Duration::ZERO), Some(unix_epoch));
    assert_eq!(
        filetime_since_1601(Duration::new(1, 250)),
        Some(unix_epoch + 10_000_002)
    );
}

#[test]
fn neg_a_filetime_beyond_u64_is_none() {
    assert_eq!(filetime_since_1601(Duration::MAX), None);
}

#[test]
fn neg_error_words_differ() {
    let words = [ProcError::Gone, ProcError::Denied, ProcError::Unreadable].map(|e| e.to_string());
    assert!(words.iter().all(|w| !w.is_empty()));
    assert_ne!(words[0], words[1]);
    assert_ne!(words[1], words[2]);
    assert_ne!(words[0], words[2]);
}

#[cfg(windows)]
mod windows_jobs {
    //! The job objects agents run in. Built and run on Windows only (CI).

    use std::os::windows::io::AsHandle;

    use ::windows::Win32::System::JobObjects::{
        JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
    };

    use super::Helper;
    use crate::procinfo::{JobHandle, ProcessHandle};

    #[test]
    fn neg_job_does_not_allow_breakaway() {
        // A process that could leave its agent's job would read as the user.
        let job = JobHandle::create().unwrap();
        let flags = job.limit_flags().unwrap();
        let breakaway = JOB_OBJECT_LIMIT_BREAKAWAY_OK.0 | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK.0;
        assert_eq!(flags & breakaway, 0, "limit flags {flags:#x}");
    }

    #[test]
    fn pos_a_job_contains_only_the_process_assigned_to_it() {
        let job = JobHandle::create().unwrap();
        let inside = Helper::start();
        let outside = Helper::start();
        let assigned = ProcessHandle::duplicate(inside.child.as_handle()).unwrap();
        job.assign(&assigned).unwrap();
        for (pid, contained) in [(inside.pid(), true), (outside.pid(), false)] {
            let process = ProcessHandle::open(pid).unwrap();
            assert_eq!(job.contains(&process).unwrap(), contained, "{pid}");
        }
    }

    #[test]
    fn neg_a_gone_process_cannot_be_opened() {
        assert!(ProcessHandle::open(0).is_err());
        assert!(ProcessHandle::open(u32::MAX).is_err());
    }
}

#[cfg(unix)]
mod unix {
    //! Tests that need Unix: error numbers, and a child that has exited but is not reaped.

    use std::io;
    use std::os::unix::process::parent_id;

    use super::{Helper, ProcError, clock_now, executable, start_time};
    use crate::procinfo::{ProcStart, error_of_io, parent, parent_and_start};

    #[test]
    fn pos_parent_and_clock_now_share_the_start_clock() {
        let me = std::process::id();
        let mine = start_time(me).unwrap();
        assert!(clock_now() >= mine);
        let (parent_pid, parent_start) = parent(me).unwrap();
        assert_eq!(parent_pid, parent_id());
        assert!(parent_start <= mine, "{parent_start:?} after {mine:?}");
    }

    #[test]
    fn pos_a_childs_parent_is_this_process() {
        let helper = Helper::start();
        let me = std::process::id();
        let start = start_time(helper.pid()).unwrap();
        assert_eq!(parent_and_start(helper.pid()), Ok((me, start)));
        assert_eq!(parent(helper.pid()), Ok((me, start_time(me).unwrap())));
    }

    #[test]
    fn neg_the_parent_of_a_gone_process_is_gone() {
        let mut helper = Helper::start();
        let pid = helper.pid();
        helper.finish();
        for pid in [pid, 0, u32::MAX] {
            assert_eq!(parent_and_start(pid), Err(ProcError::Gone), "{pid}");
            assert_eq!(parent(pid), Err(ProcError::Gone), "{pid}");
        }
    }

    #[test]
    fn pos_no_such_process_is_gone() {
        for errno in [libc::ESRCH, libc::ENOENT] {
            let e = io::Error::from_raw_os_error(errno);
            assert_eq!(error_of_io(&e), ProcError::Gone, "errno {errno}");
        }
    }

    #[test]
    fn pos_a_permission_refusal_is_denied() {
        for errno in [libc::EPERM, libc::EACCES] {
            let e = io::Error::from_raw_os_error(errno);
            assert_eq!(error_of_io(&e), ProcError::Denied, "errno {errno}");
        }
    }

    #[test]
    fn neg_any_other_error_is_unreadable() {
        for errno in [libc::EIO, libc::EINVAL, libc::ENOMEM, libc::ENAMETOOLONG] {
            let e = io::Error::from_raw_os_error(errno);
            assert_eq!(error_of_io(&e), ProcError::Unreadable, "errno {errno}");
        }
        // An error with no OS number is not a missing process either.
        assert_eq!(
            error_of_io(&io::Error::other("no number")),
            ProcError::Unreadable
        );
    }

    /// Returns once the child `pid` has exited, and leaves it unreaped (a zombie).
    #[allow(
        unsafe_code,
        reason = "waitid with WNOWAIT is the one call that waits for an exit without reaping it"
    )]
    fn wait_until_exited_without_reaping(pid: u32) {
        // SAFETY: an all-zero `siginfo_t` is a valid value; `waitid` overwrites it.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let id = libc::id_t::from(pid);
        loop {
            // SAFETY: `info` is a live out pointer for the length of the call; `pid` is a child
            // of this process; WNOWAIT leaves the child for `Child::wait`.
            let rc = unsafe {
                libc::waitid(
                    libc::P_PID,
                    id,
                    &raw mut info,
                    libc::WEXITED | libc::WNOWAIT,
                )
            };
            if rc == 0 {
                return;
            }
            let e = io::Error::last_os_error();
            assert_eq!(e.kind(), io::ErrorKind::Interrupted, "waitid: {e}");
        }
    }

    #[test]
    fn pos_start_time_and_parent_of_pid_1_are_readable() {
        // pid 1 is root's, as `login` and `sshd` above a shell are. A walk up a shell's tree
        // reads them, so a reader that refuses another user's process would lock the user out.
        let first = start_time(1);
        assert!(first.is_ok(), "{first:?}");
        assert_eq!(parent_and_start(1), Ok((0, first.unwrap())));
        // pid 1 has no parent: (0, 0) is the top of the tree.
        assert_eq!(parent(1), Ok((0, ProcStart(0))));
    }

    #[test]
    fn neg_exited_but_not_reaped_is_gone() {
        let mut helper = Helper::start();
        let pid = helper.pid();
        assert!(start_time(pid).is_ok());
        assert!(executable(pid).is_ok());
        helper.close_stdin();
        wait_until_exited_without_reaping(pid);
        // The process is a zombie now: its id is still taken, and it has exited.
        assert_eq!(start_time(pid), Err(ProcError::Gone));
        assert_eq!(executable(pid), Err(ProcError::Gone));
        assert_eq!(parent_and_start(pid), Err(ProcError::Gone));
        helper.finish();
    }
}
