//! The index's ports with nothing behind them: nika's records of the General sessions it started
//! (spec 3.12), of which there are none until E6 keeps them, and Claude's files on a machine with
//! no Claude folder.

use std::collections::BTreeSet;

use nika_kernel::ids::SessionId;

use crate::features::index::domain::facts::Seen;
use crate::features::index::domain::sources::{
    GeneralRecords, SessionSource, Sources, TranscriptRef,
};

/// No Claude folder (there is no home to hold one): nothing is listed, and nothing was readable.
pub(crate) struct NoSource;

impl SessionSource for NoSource {
    fn read(&self, _now_ms: u64, _owned: &BTreeSet<SessionId>) -> Sources {
        Sources::default()
    }

    fn all(&self) -> Vec<(Seen, TranscriptRef)> {
        Vec::new()
    }

    fn one(&self, _file: &TranscriptRef) -> Option<Seen> {
        None
    }
}

/// No records: the composition root uses it until E6 replaces it.
pub(crate) struct NoGeneral;

impl GeneralRecords for NoGeneral {
    fn sessions(&self) -> Vec<SessionId> {
        Vec::new()
    }
}
