//! nika's records of the General sessions it started (spec 3.12). There are none until E6 keeps
//! them.

use nika_kernel::ids::SessionId;

use crate::features::index::domain::sources::GeneralRecords;

/// No records: the composition root uses it until E6 replaces it.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 10 of E3.1 builds the index with it")
)]
pub(crate) struct NoGeneral;

impl GeneralRecords for NoGeneral {
    fn sessions(&self) -> Vec<SessionId> {
        Vec::new()
    }
}
