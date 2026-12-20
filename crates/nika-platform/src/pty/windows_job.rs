//! Windows: a job object for each agent, and one for the host.
//!
//! An agent's job has no limits, so no process in it can start one outside it: a client of the
//! host is traced to its agent by the job that holds it. The host's job ends everything in it when
//! its last handle closes, which is when the host ends.

use std::io;
use std::os::windows::io::BorrowedHandle;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use ::windows::Win32::System::Threading::GetCurrentProcess;
use portable_pty::Child;

use crate::procinfo::{JobHandle, ProcessHandle};

/// The host's job, kept for the life of the process: closing its handle ends every process in it,
/// the host itself too.
static HOST_JOB: OnceLock<Arc<JobHandle>> = OnceLock::new();

/// Held while the host's job is made, so that two callers never make two: the job that lost would
/// be closed, which ends the process.
static MAKING: Mutex<()> = Mutex::new(());

/// Makes a job of its own for `child`, puts the child in it and gives the job back. The child is
/// already running, so a process it started in that moment is in the host's job and in no agent's.
///
/// # Errors
///
/// The error of the OS when the child's handle cannot be duplicated, the job made or the child put
/// in it.
#[allow(
    unsafe_code,
    reason = "the handle portable-pty keeps for the child is borrowed to duplicate it"
)]
pub(super) fn agent_job(child: &(dyn Child + Send + Sync)) -> io::Result<Arc<JobHandle>> {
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
    job.assign(&process)?;
    Ok(Arc::new(job))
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
    // Nothing else sets it while `MAKING` is held, so this keeps the job: it must not be dropped.
    HOST_JOB.get_or_init(|| Arc::new(job));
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
