//! The doubles of the read ports, for tests only.

use std::sync::atomic::{AtomicUsize, Ordering};

use nika_kernel::ids::SubagentId;
use nika_kernel::view::{HistoryPage, PageRequest};

use crate::features::index::{ReportFile, TranscriptRef};
use crate::features::read::domain::{ReadError, ReportText, Transcripts};

/// Answers what a test says, and counts the calls.
#[derive(Default)]
pub(crate) struct FakeTranscripts {
    refusal: Option<ReadError>,
    report: Option<ReportText>,
    calls: AtomicUsize,
}

impl FakeTranscripts {
    /// Every read is refused with `error`.
    pub(crate) fn refusing(error: ReadError) -> Self {
        Self {
            refusal: Some(error),
            ..Self::default()
        }
    }

    /// Every report reads as `report`.
    pub(crate) fn reporting(report: ReportText) -> Self {
        Self {
            report: Some(report),
            ..Self::default()
        }
    }

    pub(crate) fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn call(&self) -> Result<(), ReadError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.refusal.map_or(Ok(()), Err)
    }
}

impl Transcripts for FakeTranscripts {
    fn page(
        &self,
        _at: &TranscriptRef,
        _agent: Option<&SubagentId>,
        _request: &PageRequest,
    ) -> Result<HistoryPage, ReadError> {
        self.call()?;
        Ok(HistoryPage {
            entries: Vec::new(),
            next_before: None,
            cut: false,
        })
    }

    fn report(&self, _file: &ReportFile) -> Result<ReportText, ReadError> {
        self.call()?;
        self.report.clone().ok_or(ReadError::Unreadable)
    }
}

/// The real listing of the metas, counted in `count`.
#[cfg(feature = "test-fakes")]
pub(crate) fn counted_metas(
    count: &std::sync::Arc<AtomicUsize>,
) -> crate::features::read::infra::claude::Metas {
    let count = std::sync::Arc::clone(count);
    Box::new(move |file, owner| {
        count.fetch_add(1, Ordering::SeqCst);
        nika_claude::subagents::read_subagents(file, owner)
    })
}
