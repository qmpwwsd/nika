//! The doubles of the read ports, for tests only.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{ImageRef, SessionId, SubagentId};
use nika_kernel::view::{GroupKey, HistoryPage, PageRequest};

use crate::features::index::{ReportFile, TranscriptRef};
use crate::features::read::domain::ledger::{Entry, Ledger, LedgerFiles, UsageKey};
use crate::features::read::domain::{
    Picture, PictureError, ReadError, ReportText, Scanned, Transcripts, UsageFile, UsageFiles,
};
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
    failing_saves: AtomicBool,
    failing_of: Mutex<BTreeSet<GroupKey>>,
    loads: AtomicUsize,
    saves: AtomicUsize,
}

impl FakeLedgers {
    /// Every load fails while `failing`, as a read that could not be made.
    pub(crate) fn fail_loads(&self, failing: bool) {
        self.failing.store(failing, Ordering::SeqCst);
    }

    /// Every load of `group` fails while `failing`.
    #[cfg(test)]
    pub(crate) fn fail_load_of(&self, group: &GroupKey, failing: bool) {
        let mut set = locked(&self.failing_of);
        if failing {
            set.insert(group.clone());
        } else {
            set.remove(group);
        }
    }

    /// Every save fails while `failing`, and keeps what was there.
    pub(crate) fn fail_saves(&self, failing: bool) {
        self.failing_saves.store(failing, Ordering::SeqCst);
    }

    /// The loads that were asked for.
    pub(crate) fn loads(&self) -> usize {
        self.loads.load(Ordering::SeqCst)
    }

    /// The saves that were asked for, the failed ones included.
    pub(crate) fn saves(&self) -> usize {
        self.saves.load(Ordering::SeqCst)
    }

    /// What is kept of `group`, `None` when nothing was saved.
    pub(crate) fn kept(&self, group: &GroupKey) -> Option<Ledger> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.get(group).cloned()
    }
}

impl LedgerFiles for FakeLedgers {
    fn load(&self, group: &GroupKey) -> Result<Ledger, ErrorBody> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        if self.failing.load(Ordering::SeqCst) || locked(&self.failing_of).contains(group) {
            return Err(refusal(ErrorCode::Internal));
        }
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(kept.get(group).cloned().unwrap_or_default())
    }

    fn save(&self, group: &GroupKey, ledger: &Ledger) -> Result<(), ErrorBody> {
        self.saves.fetch_add(1, Ordering::SeqCst);
        if self.failing_saves.load(Ordering::SeqCst) {
            return Err(refusal(ErrorCode::Internal));
        }
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.insert(group.clone(), ledger.clone());
        Ok(())
    }
}

/// A transcript of the fake: the length of each of its lines and the entry the line holds.
#[derive(Clone)]
struct FakeFile {
    size: u64,
    mtime_ms: u64,
    lines: Vec<(u64, Option<Entry>)>,
}

/// What a test runs inside a scan.
type ScanHook = Box<dyn Fn() + Send + Sync>;

/// Transcripts in memory, which are read line by line as the real ones are.
#[derive(Default)]
pub(crate) struct FakeUsage {
    files: Mutex<BTreeMap<UsageKey, FakeFile>>,
    /// The key, offset and budget of every scan.
    scans: Mutex<Vec<(UsageKey, u64, u64)>>,
    failing: Mutex<BTreeSet<UsageKey>>,
    stalled: Mutex<BTreeSet<UsageKey>>,
    on_scan: Mutex<Option<ScanHook>>,
    /// A transcript that a second session's listing names too, with this time.
    twins: Mutex<Vec<(UsageKey, SessionId, u64)>>,
}

impl FakeUsage {
    /// The transcript `key` is now `lines`, changed at `mtime_ms`.
    pub(crate) fn put(&self, key: UsageKey, mtime_ms: u64, lines: Vec<(u64, Option<Entry>)>) {
        let size = lines.iter().map(|(len, _)| len).sum();
        let file = FakeFile {
            size,
            mtime_ms,
            lines,
        };
        locked(&self.files).insert(key, file);
    }

    /// Adds `tail` bytes with no newline to the transcript `key`.
    pub(crate) fn tail(&self, key: &UsageKey, tail: u64) {
        if let Some(file) = locked(&self.files).get_mut(key) {
            file.size += tail;
        }
    }

    /// Every scan of `key` fails while `failing`.
    pub(crate) fn fail(&self, key: &UsageKey, failing: bool) {
        let mut set = locked(&self.failing);
        if failing {
            set.insert(key.clone());
        } else {
            set.remove(key);
        }
    }

    /// Every scan of `key` reads nothing and is not done while `stalled`.
    #[cfg(test)]
    pub(crate) fn stall(&self, key: &UsageKey, stalled: bool) {
        let mut set = locked(&self.stalled);
        if stalled {
            set.insert(key.clone());
        } else {
            set.remove(key);
        }
    }

    /// A listing of the session `with` names `key` too, changed at `mtime_ms`.
    #[cfg(test)]
    pub(crate) fn twin(&self, key: UsageKey, with: SessionId, mtime_ms: u64) {
        locked(&self.twins).push((key, with, mtime_ms));
    }

    /// Runs `hook` inside every scan.
    pub(crate) fn on_scan(&self, hook: ScanHook) {
        *locked(&self.on_scan) = Some(hook);
    }

    /// The scans since the last call: key, offset and budget.
    pub(crate) fn scans(&self) -> Vec<(UsageKey, u64, u64)> {
        std::mem::take(&mut *locked(&self.scans))
    }
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl UsageFiles for FakeUsage {
    fn list(&self, of: &[TranscriptRef]) -> (Vec<UsageFile>, bool) {
        let files = locked(&self.files);
        let listed = |session: &SessionId| of.iter().any(|at| at.session == *session);
        let one = |key: &UsageKey, size, mtime_ms| UsageFile {
            key: key.clone(),
            path: PathBuf::from(key.to_string()),
            size,
            mtime_ms,
        };
        let own = files.iter().filter(|(key, _)| listed(&key.session));
        let mut found: Vec<_> = own.map(|(k, f)| one(k, f.size, f.mtime_ms)).collect();
        for (key, with, mtime_ms) in locked(&self.twins).iter() {
            if let Some(file) = files.get(key).filter(|_| listed(with)) {
                found.push(one(key, file.size, *mtime_ms));
            }
        }
        (found, true)
    }

    fn scan(
        &self,
        file: &UsageFile,
        offset: u64,
        last: Option<&Entry>,
        budget: u64,
    ) -> Result<Scanned, ReadError> {
        locked(&self.scans).push((file.key.clone(), offset, budget));
        if let Some(hook) = locked(&self.on_scan).as_ref() {
            hook();
        }
        if locked(&self.failing).contains(&file.key) {
            return Err(ReadError::Unreadable);
        }
        let held = locked(&self.files).get(&file.key).cloned();
        let held = held.ok_or(ReadError::Unreadable)?;
        let mut scanned = Scanned {
            entries: Vec::new(),
            offset,
            last: last.cloned(),
            read: 0,
            from_disk: 0,
            done: true,
        };
        if locked(&self.stalled).contains(&file.key) {
            scanned.done = false;
            return Ok(scanned);
        }
        let mut at = 0;
        for (len, entry) in held.lines {
            let start = at;
            at += len;
            if start < offset {
                continue;
            }
            if scanned.read > 0 && scanned.read + len > budget {
                scanned.done = false;
                break;
            }
            scanned.read += len;
            scanned.offset += len;
            if let Some(entry) = entry {
                scanned.last = Some(entry.clone());
                scanned.entries.push(entry);
            }
        }
        // A walk that ends has read the tail from the disk too.
        let end = if scanned.done {
            held.size
        } else {
            scanned.offset
        };
        scanned.from_disk = end.saturating_sub(offset);
        Ok(scanned)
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
