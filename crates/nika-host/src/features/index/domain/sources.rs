//! What the index asks of Claude's files and of nika's own records.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;

use nika_kernel::ids::SessionId;

use crate::features::index::domain::ReportFile;
use crate::features::index::domain::facts::{Live, Reported, Seen, Sub};

/// Where a transcript is, as the index listed it: a path never comes from a request (rule 5).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct TranscriptRef {
    pub(crate) session: SessionId,
    pub(crate) path: PathBuf,
    pub(crate) mtime_ms: u64,
    pub(crate) size: u64,
}

// By hand, so that the path reaches no log.
impl fmt::Debug for TranscriptRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranscriptRef")
            .field("session", &self.session)
            .field("mtime_ms", &self.mtime_ms)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// What Claude's files say at one moment.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sources {
    /// The registry entries whose process lives.
    pub(crate) live: Vec<Live>,
    /// The transcripts that were read: see [`SessionSource::read`].
    pub(crate) seen: Vec<Seen>,
    pub(crate) subs: BTreeMap<SessionId, Vec<Sub>>,
    pub(crate) reports: BTreeMap<SessionId, Reported>,
    /// The report file of each of `reports` that has one.
    pub(crate) report_files: BTreeMap<SessionId, ReportFile>,
    /// Every listed transcript, whatever its age.
    pub(crate) files: BTreeMap<SessionId, TranscriptRef>,
    /// The registry files that gave no session.
    pub(crate) skipped: u32,
    /// The transcripts to be read that the cap left out.
    pub(crate) more: u32,
    pub(crate) sessions_readable: bool,
    pub(crate) transcripts_readable: bool,
}

/// What a walk over every transcript did not give. The bound of the walk is not one of these.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Gaps {
    /// The transcripts could not all be listed.
    pub(crate) unlisted: bool,
    /// The newest time of a listed transcript that could not be opened; `u64::MAX` when one of
    /// them has no time.
    pub(crate) refused: Option<u64>,
}

/// The facts of every transcript.
#[derive(Debug, Clone, Default)]
pub(crate) struct Walk {
    pub(crate) found: Vec<(Seen, TranscriptRef)>,
    pub(crate) gaps: Gaps,
}

/// Reads Claude's files.
pub(crate) trait SessionSource: Send + Sync {
    /// Everything about the sessions that can be listed at `now_ms`. A transcript is read when it
    /// was written inside the active window, when its session is in the live registry entries or
    /// when it is in `owned`; the others are only named in `files`.
    fn read(&self, now_ms: u64, owned: &BTreeSet<SessionId>) -> Sources;

    /// The facts of every transcript, whatever its age.
    fn all(&self) -> Walk;

    /// The facts of the one listed transcript `file`, whatever its age.
    fn one(&self, file: &TranscriptRef) -> Option<Seen>;
}

/// The sessions nika started as General, from its own records (spec 3.12).
pub(crate) trait GeneralRecords: Send + Sync {
    fn sessions(&self) -> Vec<SessionId>;
}
