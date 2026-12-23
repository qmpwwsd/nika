//! What the read ops take from Claude's files: the port to them and its refusals.

use nika_kernel::ids::SubagentId;
use nika_kernel::view::{HistoryPage, PageRequest};

use crate::features::index::{ReportFile, TranscriptRef};

/// The most bytes read of a report (0.x).
pub(crate) const REPORT_MAX: usize = 262_144;

/// The text of a report, as it is in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReportText {
    pub(crate) text: String,
    /// The file holds more than this.
    pub(crate) truncated: bool,
}

/// Why nothing was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadError {
    /// The session's listing holds no such subagent.
    NoSubagent,
    /// `before` is past the end of the transcript.
    BeforePastEnd,
    /// The file is no plain file of the user, or it changed while it was read.
    Unreadable,
}

/// Reads Claude's files at the places the index listed.
pub(crate) trait Transcripts: Send + Sync {
    /// The page `request` asks for of the transcript `at`, or of its subagent `agent`.
    fn page(
        &self,
        at: &TranscriptRef,
        agent: Option<&SubagentId>,
        request: &PageRequest,
    ) -> Result<HistoryPage, ReadError>;

    /// At most [`REPORT_MAX`] bytes of the report `file`.
    fn report(&self, file: &ReportFile) -> Result<ReportText, ReadError>;
}
