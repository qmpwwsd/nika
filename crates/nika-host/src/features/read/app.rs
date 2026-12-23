//! The read service: it finds what a request names in the index and reads it.

use std::sync::Arc;

use nika_kernel::ids::{SessionId, SubagentId};
use nika_kernel::text::clean_block;
use nika_kernel::view::{HistoryPage, PAGE_MAX, PageRequest};

use crate::features::index::Index;
use crate::features::read::domain::{ReadError, Transcripts};

/// The encoded bytes a report's text may take, its name and the keys left out of [`PAGE_MAX`].
const TEXT_ROOM: usize = PAGE_MAX - 1024;

/// A report as it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) name: String,
    pub(crate) text: String,
    pub(crate) truncated: bool,
}

/// Reads what the index listed. A removal from the list is a view filter, so it is not asked
/// about here.
pub(crate) struct ReadService {
    index: Arc<Index>,
    files: Arc<dyn Transcripts>,
}

impl ReadService {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 15 of E3.2 builds the host's read service")
    )]
    pub(crate) fn new(index: Arc<Index>, files: Arc<dyn Transcripts>) -> Self {
        Self { index, files }
    }

    /// A page of the history of `session`, or of its subagent `agent`. A session the index does
    /// not list reads as an unreadable one.
    pub(crate) fn page(
        &self,
        session: &SessionId,
        agent: Option<&SubagentId>,
        request: &PageRequest,
    ) -> Result<HistoryPage, ReadError> {
        let at = self.index.transcript(session);
        let at = at.ok_or(ReadError::Unreadable)?;
        self.files.page(&at, agent, request)
    }

    /// The report of `session`, cleaned and cut to what a frame holds.
    pub(crate) fn report(&self, session: &SessionId) -> Result<Report, ReadError> {
        let file = self.index.report(session);
        let file = file.ok_or(ReadError::Unreadable)?;
        let read = self.files.report(&file)?;
        let cleaned = clean_block(&read.text, usize::MAX).unwrap_or_default();
        let (text, cut) = fitted(cleaned);
        Ok(Report {
            name: file.name,
            text,
            truncated: read.truncated || cut,
        })
    }
}

/// `text` cut at a character until it encodes to at most [`TEXT_ROOM`] bytes, and whether it was.
fn fitted(mut text: String) -> (String, bool) {
    let mut cut = false;
    loop {
        let size = serde_json::to_string(&text).map_or(usize::MAX, |encoded| encoded.len());
        if size <= TEXT_ROOM {
            return (text, cut);
        }
        // Fewer bytes each time, as `size` is over the room.
        let share = text.len().saturating_mul(TEXT_ROOM) / size;
        text.truncate(text.floor_char_boundary(share));
        cut = true;
    }
}
