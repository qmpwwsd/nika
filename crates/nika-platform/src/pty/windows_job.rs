//! Windows: a job object for each agent, and one for the host.
//!
//! An agent's job allows no breakaway, so no process in it can start one outside it: a client of
//! the host is traced to its agent by the job that holds it. Every job here ends what is in it
//! when its last handle closes: the agent's, when the host lets go of it after the agent has
//! ended, so a process the agent left behind does not outlive it, and the host's, when the host
//! ends.

use std::io;
use std::os::windows::io::BorrowedHandle;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use ::windows::Win32::System::Threading::GetCurrentProcess;
use portable_pty::{Child, ExitStatus};

use crate::procinfo::{JobHandle, ProcessHandle};

/// The host's job, kept for the life of the process: closing its handle ends every process in it,
/// the host itself too.
static HOST_JOB: OnceLock<Arc<JobHandle>> = OnceLock::new();

/// Held while the host's job is made, so that two callers never make two: the job that lost would
/// be closed, which ends the process.
static MAKING: Mutex<()> = Mutex::new(());

/// Makes a job of its own for `child`, puts the child in it and gives the job back. The job ends
/// everything in it when its last handle closes (T6-B, item 4): the host holds the job until the
/// agent has ended, and the agent's own end does not leave what it started running. The child is
/// already running, so a process it started in that moment is in the host's job and in no agent's.
///
/// A child that ended before it could be put in the job (a program that fails at once) is not an
/// error: it has nothing to trace and nothing to end, and its exit code is still there for
/// [`PtyChild::wait`](super::PtyChild::wait). The job is then empty.
///
/// # Errors
///
/// The error of the OS when the child's handle cannot be duplicated, the job made or the child put
/// in it (and it had not ended).
#[allow(
    unsafe_code,
    reason = "the handle portable-pty keeps for the child is borrowed to duplicate it"
)]
pub(super) fn agent_job(child: &mut (dyn Child + Send + Sync)) -> io::Result<Arc<JobHandle>> {
    let raw = child
        .as_raw_handle()
        .ok_or_else(|| io::Error::other("the program has no process handle"))?;
    // SAFETY: `child` owns this handle and keeps it open while it lives, which is longer than
    // this borrow: it ends with the duplication below.
    let borrowed = unsafe { BorrowedHandle::borrow_raw(raw) };
    // A duplicate keeps the rights of the original, which has all of them: assigning a process to
    // a job needs the rights to set its quota and to end it.
    let process = ProcessHandle::duplicate(borrowed)?;
    let job = JobHandle::create()?;
    // The limit is set before the child is put in, so there is no moment it is in a job that
    // would not end it.
    job.set_kill_on_close()?;
    if let Err(error) = job.assign(&process) {
        if ended_before_job(&child.try_wait()) {
            return Ok(Arc::new(job));
        }
        return Err(error);
    }
    Ok(Arc::new(job))
}

/// Whether a child that could not be put in its job had ended already (`ended` is what a poll of
/// it gave): then the failure is the end of the child, not of the job.
fn ended_before_job(ended: &io::Result<Option<ExitStatus>>) -> bool {
    matches!(ended, Ok(Some(_)))
}

/// Puts this process in a job of its own that ends every process in it when the job closes, and
/// keeps the job for the life of the process. A process the host starts is then ended when the
/// host is, however it ends. Calling it again changes nothing.
///
/// # Errors
///
/// The error of the OS when the job cannot be made or the process put in it. The process is then
/// in no new job.
pub fn host_job_kill_on_close() -> io::Result<()> {
    let _making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
    if HOST_JOB.get().is_some() {
        return Ok(());
    }
    let job = JobHandle::create()?;
    job.set_kill_on_close()?;
    job.assign(&current_process()?)?;
    // Nothing else sets it while `MAKING` is held, so this keeps the job. If it is set after all,
    // the job in hand holds this process and ends it when it closes: it is left open, not
    // dropped, and the failure is said.
    if let Err(unkept) = HOST_JOB.set(Arc::new(job)) {
        std::mem::forget(unkept);
        return Err(io::Error::other("the host's job was made twice"));
    }
    Ok(())
}

/// The host's job, once [`host_job_kill_on_close`] has made it.
#[must_use]
pub fn host_job() -> Option<Arc<JobHandle>> {
    HOST_JOB.get().cloned()
}

/// A handle to this process that can be assigned to a job.
#[allow(
    unsafe_code,
    reason = "GetCurrentProcess gives a pseudo-handle, which is borrowed to duplicate it"
)]
fn current_process() -> io::Result<ProcessHandle> {
    // SAFETY: `GetCurrentProcess` takes no argument and cannot fail.
    let pseudo = unsafe { GetCurrentProcess() };
    // SAFETY: the pseudo-handle of this process is valid in this process for as long as it runs,
    // and it is never closed. Duplicating it gives a real handle with all rights.
    let borrowed = unsafe { BorrowedHandle::borrow_raw(pseudo.0) };
    ProcessHandle::duplicate(borrowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_a_child_that_ended_before_its_job_is_not_a_failure_of_the_job() {
        assert!(ended_before_job(&Ok(Some(ExitStatus::with_exit_code(7)))));
        assert!(ended_before_job(&Ok(Some(ExitStatus::with_exit_code(0)))));
    }

    #[test]
    fn neg_a_child_that_still_runs_or_cannot_be_polled_keeps_the_failure_of_its_job() {
        assert!(!ended_before_job(&Ok(None)));
        assert!(!ended_before_job(&Err(io::Error::other("cannot poll"))));
    }
}
