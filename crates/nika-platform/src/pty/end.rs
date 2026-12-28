//! Ending a program by force, and knowing when a signal could reach a stranger.
//!
//! On Unix the program leads a process group of its own (the terminal library calls `setsid`), so
//! the group's id is the program's id, and the OS gives that id to nobody else while the program
//! is not reaped. So the signal and the reaping share one lock: the program is marked reaped
//! before it is, and nothing is sent once it is marked. On Windows the program's job is ended,
//! which needs no id.
//!
//! What a program started and then moved out of its group (`setsid` or `setpgid`: a detached
//! tool, a shell's job control) is not reached on Unix and lives on. On Windows what a program
//! started before it was put in its job is not reached.

use std::io;
#[cfg(windows)]
use std::sync::Weak;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use portable_pty::{Child, ExitStatus};

#[cfg(windows)]
use crate::procinfo::JobHandle;

/// Ends a program started by [`spawn_pty`](super::spawn_pty), from any thread, also while another
/// waits for it. It holds no id but the one of the program it was made for.
#[derive(Debug, Clone)]
pub struct PtyEnder(Arc<Mutex<Program>>);

#[derive(Debug)]
struct Program {
    /// Set before the program is reaped: from then on its id may be another process's.
    reaped: bool,
    /// The program's process group, when it was seen to lead one that may be signalled.
    #[cfg(unix)]
    group: Option<libc::pid_t>,
    /// The program's job, which the child holds: ending it here does not keep it open.
    #[cfg(windows)]
    job: Weak<JobHandle>,
}

impl PtyEnder {
    /// The ender of the program `pid`, a child of this process that is not reaped.
    #[cfg(unix)]
    pub(super) fn of_child(pid: u32) -> Self {
        Self::of(Program {
            reaped: false,
            group: group_of_child(pid),
        })
    }

    /// The ender of the program in `job`.
    #[cfg(windows)]
    pub(super) fn of_job(job: &Arc<JobHandle>) -> Self {
        Self::of(Program {
            reaped: false,
            job: Arc::downgrade(job),
        })
    }

    fn of(program: Program) -> Self {
        Self(Arc::new(Mutex::new(program)))
    }

    fn program(&self) -> MutexGuard<'_, Program> {
        // Nothing under the lock can leave a half-made value.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the program and all it started: SIGKILL to its process group; the job on Windows. A
    /// program that has ended and is not reaped still has its group signalled, for what it
    /// started. A reaped program gets nothing, and that is `Ok`.
    ///
    /// # Errors
    ///
    /// The OS's error when the signal cannot be sent, or an error when the program was never seen
    /// to lead a group of its own (Unix).
    pub fn end(&self) -> io::Result<()> {
        let program = self.program();
        if program.reaped {
            return Ok(());
        }
        signal(&program)
    }

    /// Waits for the program and reaps it: no signal goes out from before the reaping on.
    pub(super) fn reap(&self, child: &mut (dyn Child + Send + Sync)) -> io::Result<ExitStatus> {
        #[cfg(unix)]
        {
            wait_unreaped(child);
            self.program().reaped = true;
            child.wait()
        }
        // The child's handle keeps what it names, and the job needs no id.
        #[cfg(windows)]
        {
            let status = child.wait();
            self.program().reaped = true;
            status
        }
    }

    /// The terminal library's kill, which may reap the program: no signal of this ender goes out
    /// meanwhile, and none after it has reaped. A reaped program is not killed again, and that is
    /// `Ok`: the library would signal its id, which may be another process's by now.
    pub(super) fn kill(&self, child: &mut (dyn Child + Send + Sync)) -> io::Result<()> {
        let mut program = self.program();
        if program.reaped {
            return Ok(());
        }
        let killed = child.kill();
        // A wait that fails cannot tell, so nothing is signalled from then on.
        if !matches!(child.try_wait(), Ok(None)) {
            program.reaped = true;
        }
        killed
    }
}

/// Returns once the program has ended, without reaping it. A wait that cannot be made returns
/// too: the caller then marks the program reaped and waits for it the usual way.
#[cfg(unix)]
#[allow(unsafe_code, reason = "waitid fills a siginfo_t this function owns")]
fn wait_unreaped(child: &(dyn Child + Send + Sync)) {
    let Some(pid) = child.process_id() else {
        return;
    };
    loop {
        // SAFETY: an all-zero `siginfo_t` is a valid value; `waitid` overwrites it.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is a live out pointer, and `WNOWAIT` leaves the child unreaped.
        let seen = unsafe {
            libc::waitid(
                libc::P_PID,
                pid,
                &raw mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if seen == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return;
        }
    }
}

/// The group of the child `pid`, when the child leads it and it is not the host's.
///
/// macOS has no group for a child that has ended and is not reaped (`getpgid` says `ESRCH`): a
/// program that ended before this read has none, and [`PtyEnder::end`] answers an error for it
/// until it is reaped.
#[cfg(unix)]
#[allow(unsafe_code, reason = "getpgid and getpgrp take plain values")]
fn group_of_child(pid: u32) -> Option<libc::pid_t> {
    let child = libc::pid_t::try_from(pid).ok()?;
    // SAFETY: `getpgid` takes a process id and no pointer; -1 is its failure.
    let group = unsafe { libc::getpgid(child) };
    // SAFETY: `getpgrp` takes nothing and cannot fail.
    let host = unsafe { libc::getpgrp() };
    own_group(child, group, host)
}

/// `group` when it may be signalled as the child `child`'s: the child is above 1 (0 means the
/// caller's own group, and -1 every process), it leads the group, and the group is not the host's.
#[cfg(unix)]
fn own_group(child: libc::pid_t, group: libc::pid_t, host: libc::pid_t) -> Option<libc::pid_t> {
    (child > 1 && group == child && group != host).then_some(group)
}

/// SIGKILL to the group of `program`, which is not reaped.
#[cfg(unix)]
#[allow(unsafe_code, reason = "kill takes two plain values")]
fn signal(program: &Program) -> io::Result<()> {
    let Some(group) = program.group else {
        return Err(io::Error::other("the program leads no group of its own"));
    };
    // SAFETY: `kill` takes no pointer. `group` is above 1, so `-group` names that one group, and
    // the program that led it is not reaped (the caller holds the lock), so its id is not reused.
    if unsafe { libc::kill(-group, libc::SIGKILL) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ESRCH) => Ok(()),
        // macOS says this of a group that holds only what has ended.
        Some(libc::EPERM) if has_exited(group) => Ok(()),
        _ => Err(error),
    }
}

/// Whether the child `pid` has ended and is still to be reaped.
#[cfg(unix)]
#[allow(unsafe_code, reason = "waitid fills a siginfo_t this function owns")]
fn has_exited(pid: libc::pid_t) -> bool {
    let Ok(id) = libc::id_t::try_from(pid) else {
        return false;
    };
    // SAFETY: an all-zero `siginfo_t` is a valid value; `waitid` overwrites it, or leaves it.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let options = libc::WEXITED | libc::WNOWAIT | libc::WNOHANG;
    // SAFETY: `info` is a live out pointer, and `WNOWAIT` leaves the child unreaped.
    let seen = unsafe { libc::waitid(libc::P_PID, id, &raw mut info, options) };
    // SAFETY: the value is zeroed or filled by `waitid`, so the field may be read.
    seen == 0 && unsafe { info.si_pid() } != 0
}

/// Ends the job of `program`. A job that is gone had nothing left to end.
#[cfg(windows)]
fn signal(program: &Program) -> io::Result<()> {
    program.job.upgrade().map_or(Ok(()), |job| job.terminate())
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use portable_pty::ChildKiller;

    use super::*;

    /// What the fake child's `try_wait` says.
    #[derive(Debug, Clone, Copy)]
    enum Poll {
        Lives,
        Ended,
        Fails,
    }

    /// A child that is no process: it counts its kills, and its wait looks whether the ender is
    /// marked at that moment.
    #[derive(Debug, Clone)]
    struct FakeChild {
        ender: PtyEnder,
        poll: Poll,
        kills: Arc<AtomicUsize>,
        marked_at_wait: Option<bool>,
    }

    impl FakeChild {
        fn new(poll: Poll) -> Self {
            // No group: `end` is `Ok` only once the program is marked, and signals nothing.
            let ender = PtyEnder::of(Program {
                reaped: false,
                group: None,
            });
            Self {
                ender,
                poll,
                kills: Arc::default(),
                marked_at_wait: None,
            }
        }

        fn kills(&self) -> usize {
            self.kills.load(Ordering::SeqCst)
        }
    }

    impl ChildKiller for FakeChild {
        fn kill(&mut self) -> io::Result<()> {
            self.kills.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
            Box::new(self.clone())
        }
    }

    impl Child for FakeChild {
        fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            match self.poll {
                Poll::Lives => Ok(None),
                Poll::Ended => Ok(Some(ExitStatus::with_exit_code(0))),
                Poll::Fails => Err(io::Error::from_raw_os_error(libc::ECHILD)),
            }
        }

        fn wait(&mut self) -> io::Result<ExitStatus> {
            self.marked_at_wait = Some(self.ender.program().reaped);
            Ok(ExitStatus::with_exit_code(0))
        }

        fn process_id(&self) -> Option<u32> {
            None
        }
    }

    #[test]
    fn pos_the_ender_is_marked_before_the_child_is_reaped() {
        let mut child = FakeChild::new(Poll::Ended);
        let ender = child.ender.clone();

        ender.reap(&mut child).expect("reap");

        assert_eq!(child.marked_at_wait, Some(true));
    }

    #[test]
    fn neg_a_kill_after_the_reaping_calls_nothing() {
        let mut child = FakeChild::new(Poll::Ended);
        let ender = child.ender.clone();
        ender.reap(&mut child).expect("reap");

        ender.kill(&mut child).expect("it had ended");

        assert_eq!(child.kills(), 0);
    }

    #[test]
    fn neg_nothing_is_signalled_once_a_kill_reaped_the_program_or_cannot_tell() {
        for poll in [Poll::Ended, Poll::Fails] {
            let mut child = FakeChild::new(poll);
            let ender = child.ender.clone();

            ender.kill(&mut child).expect("kill");

            assert_eq!(child.kills(), 1, "{poll:?}");
            assert!(ender.end().is_ok(), "{poll:?}");
        }
    }

    #[test]
    fn pos_a_program_that_outlives_a_kill_can_still_be_ended() {
        let mut child = FakeChild::new(Poll::Lives);
        let ender = child.ender.clone();

        ender.kill(&mut child).expect("kill");

        // It goes on to the signal, which this fake's missing group refuses.
        assert!(ender.end().is_err());
    }

    #[test]
    fn pos_a_child_that_leads_its_group_has_it() {
        assert_eq!(own_group(600, 600, 500), Some(600));
    }

    #[test]
    fn neg_no_group_is_taken_for_0_or_1() {
        for child in [0, 1] {
            assert_eq!(own_group(child, child, 500), None, "{child}");
        }
    }

    #[test]
    fn neg_no_group_is_taken_that_the_child_does_not_lead() {
        for group in [-1, 0, 700] {
            assert_eq!(own_group(600, group, 500), None, "{group}");
        }
    }

    #[test]
    fn neg_the_hosts_group_is_never_taken() {
        assert_eq!(own_group(500, 500, 500), None);
    }

    #[test]
    fn neg_an_id_that_is_no_process_id_has_no_group() {
        assert_eq!(group_of_child(u32::MAX), None);
    }

    #[test]
    fn neg_an_ender_with_no_group_signals_nothing_and_says_so() {
        let ender = PtyEnder::of(Program {
            reaped: false,
            group: None,
        });

        assert!(ender.end().is_err());
    }
}
