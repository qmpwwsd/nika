//! What the read ops take from Claude's files: the port to them and its refusals.

pub(crate) mod ledger;
pub(crate) mod prices;
pub(crate) mod summary;

use std::fmt;
use std::path::PathBuf;

use nika_kernel::ids::{ImageRef, SubagentId};
use nika_kernel::view::{HistoryPage, ImageType, PageRequest};

use crate::features::index::{ReportFile, TranscriptRef};
use crate::features::read::domain::ledger::{Entry, UsageKey};
use crate::features::read::domain::summary::AgentUse;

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

/// A picture out of a transcript.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Picture {
    pub(crate) kind: ImageType,
    pub(crate) bytes: Vec<u8>,
}

// By hand, so that the picture reaches no log.
impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Picture")
            .field("kind", &self.kind)
            .field("size", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

/// Why there is no picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PictureError {
    /// Nothing that is listed and readable holds a picture at that place.
    NotThere,
    /// What is there is not one of the four types, or not what it declares.
    NotImage,
    /// It, or its line, is over the size limit.
    TooLarge,
}

/// A transcript whose usage can be summed, as it was listed.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct UsageFile {
    pub(crate) key: UsageKey,
    pub(crate) path: PathBuf,
    pub(crate) size: u64,
    pub(crate) mtime_ms: u64,
}

/// What one scan of a transcript gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scanned {
    /// The totals of what was read, one entry for each hour and model.
    pub(crate) entries: Vec<Entry>,
    /// Where the next scan starts.
    pub(crate) offset: u64,
    /// The last assistant entry before `offset`.
    pub(crate) last: Option<Entry>,
    /// The bytes passed.
    pub(crate) read: u64,
    /// The bytes read from the disk, which the budget of a refresh counts.
    pub(crate) from_disk: u64,
    /// Nothing is left but a line that may still grow.
    pub(crate) done: bool,
}

/// What nika's own records say of the agents it started.
pub(crate) trait UsageRecords: Send + Sync {
    /// Each of them. [`AgentUse::model`] is a full model id as a ledger has it, or `None`; an
    /// alias is resolved by whoever keeps the records.
    fn agents(&self) -> Vec<AgentUse>;
}

/// Reads the usage numbers of transcripts.
pub(crate) trait UsageFiles: Send + Sync {
    /// Each transcript of `of`, and those of its subagents; `false` when the subagents of a
    /// session could not all be listed.
    fn list(&self, of: &[TranscriptRef]) -> (Vec<UsageFile>, bool);

    /// Reads `file` from `offset` on, up to about `budget` bytes; `last` is the last assistant
    /// entry before `offset`.
    fn scan(
        &self,
        file: &UsageFile,
        offset: u64,
        last: Option<&Entry>,
        budget: u64,
    ) -> Result<Scanned, ReadError>;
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

    /// The picture that `image` names in the transcript `at`, or in that of its subagent
    /// `agent`.
    fn picture(
        &self,
        at: &TranscriptRef,
        agent: Option<&SubagentId>,
        image: &ImageRef,
    ) -> Result<Picture, PictureError>;

    /// At most [`REPORT_MAX`] bytes of the report `file`.
    fn report(&self, file: &ReportFile) -> Result<ReportText, ReadError>;
}
