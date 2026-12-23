//! The doubles of the read ports, for tests only.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{ImageRef, SubagentId};
use nika_kernel::view::{GroupKey, HistoryPage, PageRequest};

use crate::features::index::{ReportFile, TranscriptRef};
use crate::features::read::domain::ledger::{Ledger, LedgerFiles};
use crate::features::read::domain::{Picture, PictureError, ReadError, ReportText, Transcripts};
use crate::shared::pipeline::refusal;

/// Answers what a test says, and counts the calls.
#[derive(Default)]
pub(crate) struct FakeTranscripts {
    refusal: Option<ReadError>,
    report: Option<ReportText>,
    picture: Option<Result<Picture, PictureError>>,
    on_picture: Option<Box<dyn Fn() + Send + Sync>>,
    no_picture_at: Option<ImageRef>,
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

    /// Every picture reads as `picture`.
    pub(crate) fn picturing(picture: Picture) -> Self {
        Self {
            picture: Some(Ok(picture)),
            ..Self::default()
        }
    }

    /// Every picture is refused with `error`.
    pub(crate) fn refusing_pictures(error: PictureError) -> Self {
        Self {
            picture: Some(Err(error)),
            ..Self::default()
        }
    }

    /// Runs `hook` while a picture is read.
    pub(crate) fn on_picture(mut self, hook: Box<dyn Fn() + Send + Sync>) -> Self {
        self.on_picture = Some(hook);
        self
    }

    /// There is no picture at `image`, whatever the others read as.
    pub(crate) fn without_picture_at(mut self, image: ImageRef) -> Self {
        self.no_picture_at = Some(image);
        self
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

    fn picture(
        &self,
        _at: &TranscriptRef,
        _agent: Option<&SubagentId>,
        image: &ImageRef,
    ) -> Result<Picture, PictureError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(hook) = &self.on_picture {
            hook();
        }
        if self.no_picture_at.as_ref() == Some(image) {
            return Err(PictureError::NotThere);
        }
        self.picture.clone().unwrap_or(Err(PictureError::NotThere))
    }

    fn report(&self, _file: &ReportFile) -> Result<ReportText, ReadError> {
        self.call()?;
        self.report.clone().ok_or(ReadError::Unreadable)
    }
}

/// Keeps the ledgers in memory.
#[derive(Default)]
pub(crate) struct FakeLedgers {
    kept: Mutex<BTreeMap<GroupKey, Ledger>>,
    failing: AtomicBool,
}

impl FakeLedgers {
    /// Every load fails while `failing`, as a read that could not be made.
    pub(crate) fn fail_loads(&self, failing: bool) {
        self.failing.store(failing, Ordering::SeqCst);
    }
}

impl LedgerFiles for FakeLedgers {
    fn load(&self, group: &GroupKey) -> Result<Ledger, ErrorBody> {
        if self.failing.load(Ordering::SeqCst) {
            return Err(refusal(ErrorCode::Internal));
        }
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(kept.get(group).cloned().unwrap_or_default())
    }

    fn save(&self, group: &GroupKey, ledger: &Ledger) -> Result<(), ErrorBody> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.insert(group.clone(), ledger.clone());
        Ok(())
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
