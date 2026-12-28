//! Ending every process of a job at once.

use std::io;

use ::windows::Win32::System::JobObjects::TerminateJobObject;

use super::JobHandle;

/// The exit code of a process the host ended with its job.
const ENDED_BY_HOST: u32 = 1;

impl JobHandle {
    /// Ends every process in the job now. A job with nothing in it is not an error. The job stays
    /// usable.
    ///
    /// # Errors
    ///
    /// The error of the OS when it cannot end them.
    #[allow(
        unsafe_code,
        reason = "TerminateJobObject takes a handle and a plain value"
    )]
    pub fn terminate(&self) -> io::Result<()> {
        // SAFETY: the handle is owned by this value and open for the call.
        unsafe { TerminateJobObject(self.raw(), ENDED_BY_HOST) }?;
        Ok(())
    }
}
