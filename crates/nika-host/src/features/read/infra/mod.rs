//! The port over Claude's own files, and its doubles for tests.

pub(crate) mod claude;
#[cfg(test)]
pub(crate) mod fake;
pub(crate) mod ledger;
pub(crate) mod usage;

use crate::features::read::domain::UsageRecords;
use crate::features::read::domain::summary::AgentUse;

/// The records of a host that keeps none yet: no agent hours and no kinds. E6 puts nika's own
/// records in its place.
pub(crate) struct NoRecords;

impl UsageRecords for NoRecords {
    fn agents(&self) -> Vec<AgentUse> {
        Vec::new()
    }
}
