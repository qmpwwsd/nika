//! The doubles of the index's ports, for tests only.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nika_kernel::ids::{ProjectKey, SessionId};
use nika_platform::paths::{project_key_for, project_key_of_text};

use crate::features::index::domain::facts::Seen;
use crate::features::index::domain::folders::{GitEntry, GitRead};
use crate::features::index::domain::rows::ACTIVE_WINDOW_MS;
use crate::features::index::domain::sources::{
    Gaps, GeneralRecords, SessionSource, Sources, TranscriptRef, Walk,
};
use crate::shared::clock::FakeClock;

/// Claude's files as a test says them: `sources` is what a read gives, and `transcripts` are read
/// by age as the real adapter does.
#[derive(Default)]
pub(crate) struct FakeSource {
    pub(crate) sources: Mutex<Sources>,
    pub(crate) transcripts: Mutex<Vec<Seen>>,
    pub(crate) reads: AtomicU32,
    /// How many transcripts the last read took.
    pub(crate) taken: AtomicU32,
    pub(crate) panics: AtomicBool,
    /// A read takes this long on this clock.
    pub(crate) slow: Mutex<Option<(Arc<FakeClock>, Duration)>>,
    /// The walks over every transcript.
    pub(crate) walks: AtomicU32,
    /// A walk gives at most this many, as one that is cut at its bound.
    pub(crate) walk_max: Mutex<Option<usize>>,
    /// The transcripts that are listed but cannot be read.
    pub(crate) unreadable: Mutex<BTreeSet<SessionId>>,
    /// Run once in the middle of the next read.
    pub(crate) during_read: Mutex<Option<Hook>>,
}

/// What a test runs inside a call.
pub(crate) type Hook = Box<dyn FnOnce() + Send>;

impl FakeSource {
    fn listed(&self) -> Vec<(Seen, TranscriptRef)> {
        let transcripts = self.transcripts.lock().unwrap().clone();
        transcripts
            .into_iter()
            .map(|seen| {
                let file = TranscriptRef {
                    session: seen.session.clone(),
                    path: PathBuf::from(format!("{}.jsonl", seen.session.as_str())),
                    mtime_ms: seen.mtime_ms,
                    size: 1,
                };
                (seen, file)
            })
            .collect()
    }

    fn readable(&self) -> Vec<(Seen, TranscriptRef)> {
        let unreadable = self.unreadable.lock().unwrap();
        let listed = self.listed().into_iter();
        listed
            .filter(|(seen, _)| !unreadable.contains(&seen.session))
            .collect()
    }
}

impl SessionSource for FakeSource {
    fn read(&self, now_ms: u64, owned: &BTreeSet<SessionId>) -> Sources {
        self.reads.fetch_add(1, Ordering::SeqCst);
        assert!(!self.panics.swap(false, Ordering::SeqCst), "asked to panic");
        if let Some((clock, took)) = self.slow.lock().unwrap().as_ref() {
            clock.advance(*took);
        }
        let hook = self.during_read.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        let mut sources = self.sources.lock().unwrap().clone();
        let cutoff = now_ms.saturating_sub(ACTIVE_WINDOW_MS);
        let mut kept: BTreeSet<SessionId> = sources
            .live
            .iter()
            .map(|live| live.session.clone())
            .collect();
        kept.extend(owned.iter().cloned());
        let unreadable = self.unreadable.lock().unwrap().clone();
        for (seen, file) in self.listed() {
            sources.files.insert(seen.session.clone(), file);
            if unreadable.contains(&seen.session) {
                continue;
            }
            if seen.mtime_ms >= cutoff || kept.contains(&seen.session) {
                sources.seen.push(seen);
            }
        }
        let taken = u32::try_from(sources.seen.len()).unwrap();
        self.taken.store(taken, Ordering::SeqCst);
        kept.extend(sources.seen.iter().map(|seen| seen.session.clone()));
        sources.subs.retain(|session, _| kept.contains(session));
        sources.reports.retain(|session, _| kept.contains(session));
        sources
    }

    fn all(&self) -> Walk {
        self.walks.fetch_add(1, Ordering::SeqCst);
        let mut found = self.readable();
        if let Some(max) = *self.walk_max.lock().unwrap() {
            found.truncate(max);
        }
        let unreadable = self.unreadable.lock().unwrap();
        let refused = self.listed().into_iter();
        let refused = refused.filter(|(seen, _)| unreadable.contains(&seen.session));
        let gaps = Gaps {
            unlisted: false,
            refused: refused.map(|(seen, _)| seen.mtime_ms).max(),
        };
        Walk { found, gaps }
    }

    fn one(&self, file: &TranscriptRef) -> Option<Seen> {
        self.readable()
            .into_iter()
            .find(|(seen, _)| seen.session == file.session)
            .map(|(seen, _)| seen)
    }
}

/// The General sessions a test names.
pub(crate) struct FakeGeneral(pub(crate) Vec<SessionId>);

impl GeneralRecords for FakeGeneral {
    fn sessions(&self) -> Vec<SessionId> {
        self.0.clone()
    }
}

/// A disk where every folder is there unless it is `gone`, and only `entries` have a `.git`.
#[derive(Default)]
pub(crate) struct FakeGit {
    pub(crate) entries: BTreeMap<PathBuf, GitEntry>,
    pub(crate) gone: BTreeSet<PathBuf>,
    /// The `.git` lookups asked for.
    pub(crate) asked: AtomicU32,
    /// The longest path, in bytes, that was asked whether it is there.
    pub(crate) longest_stat: AtomicUsize,
}

impl GitRead for FakeGit {
    fn exists(&self, dir: &Path) -> bool {
        self.longest_stat
            .fetch_max(dir.as_os_str().len(), Ordering::SeqCst);
        !self.gone.contains(dir)
    }

    fn git(&self, dir: &Path) -> GitEntry {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.entries.get(dir).cloned().unwrap_or(GitEntry::None)
    }

    fn key(&self, root: Option<&Path>) -> ProjectKey {
        match root {
            Some(root) => project_key_for(root)
                .unwrap_or_else(|_| project_key_of_text(&root.to_string_lossy())),
            None => project_key_of_text(""),
        }
    }
}
