//! The read service: it finds what a request names in the index and reads it.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use nika_kernel::ids::{ImageRef, SessionId, SubagentId};
use nika_kernel::limiter::TaskLimiter;
use nika_kernel::text::clean_block;
use nika_kernel::view::{HistoryPage, PAGE_MAX, PageRequest};

use crate::features::index::Index;
use crate::features::read::domain::{Picture, PictureError, ReadError, Transcripts};
use crate::shared::clock::Clock;

/// How long the last picture is kept, so that its pieces read the file once.
const KEEP: Duration = Duration::from_secs(10);

/// The encoded bytes a report's text may take, its name and the keys left out of [`PAGE_MAX`].
const TEXT_ROOM: usize = PAGE_MAX - 1024;

/// A report as it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) name: String,
    pub(crate) text: String,
    pub(crate) truncated: bool,
}

/// What a request named a picture by.
#[derive(PartialEq, Eq)]
struct PictureKey {
    session: SessionId,
    agent: Option<SubagentId>,
    image: ImageRef,
}

/// The last picture read.
struct Kept {
    key: PictureKey,
    /// When it was read.
    at: Instant,
    picture: Arc<Picture>,
}

/// Reads what the index listed. A removal from the list is a view filter, so it is not asked
/// about here.
pub(crate) struct ReadService {
    index: Arc<Index>,
    files: Arc<dyn Transcripts>,
    clock: Arc<dyn Clock>,
    /// Held only to look at it or to replace it, never while a file is read.
    kept: Mutex<Option<Kept>>,
    /// One picture is read at a time, so that two requests for one read its file once.
    reading: TaskLimiter,
}

impl ReadService {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 15 of E3.2 builds the host's read service")
    )]
    pub(crate) fn new(
        index: Arc<Index>,
        files: Arc<dyn Transcripts>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            index,
            files,
            clock,
            kept: Mutex::new(None),
            reading: TaskLimiter::new(NonZeroUsize::MIN),
        }
    }

    /// The picture `image` names in `session`, or in its subagent `agent`. It is kept for
    /// [`KEEP`], and one is kept at a time.
    pub(crate) fn picture(
        &self,
        session: &SessionId,
        agent: Option<&SubagentId>,
        image: &ImageRef,
    ) -> Result<Arc<Picture>, PictureError> {
        self.forget_expired();
        let at = self.index.transcript(session);
        let at = at.ok_or(PictureError::NotThere)?;
        let key = PictureKey {
            session: session.clone(),
            agent: agent.cloned(),
            image: image.clone(),
        };
        if let Some(picture) = self.kept_of(&key) {
            return Ok(picture);
        }
        self.reading.run(|| {
            // Another request may have read it while this one waited, and it may have aged.
            self.forget_expired();
            if let Some(picture) = self.kept_of(&key) {
                return Ok(picture);
            }
            let picture = Arc::new(self.files.picture(&at, agent, image)?);
            *self.kept() = Some(Kept {
                key,
                at: self.clock.now(),
                picture: Arc::clone(&picture),
            });
            Ok(picture)
        })
    }

    fn kept(&self) -> MutexGuard<'_, Option<Kept>> {
        // It is put or cleared whole, so a poisoned one is as good as any other.
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn kept_of(&self, key: &PictureKey) -> Option<Arc<Picture>> {
        let kept = self.kept();
        let kept = kept.as_ref().filter(|kept| kept.key == *key)?;
        Some(Arc::clone(&kept.picture))
    }

    /// Drops the kept picture once it is [`KEEP`] old. Every request does this first.
    fn forget_expired(&self) {
        let now = self.clock.now();
        let mut kept = self.kept();
        if kept
            .as_ref()
            .is_some_and(|kept| now.duration_since(kept.at) >= KEEP)
        {
            *kept = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn keeps_a_picture(&self) -> bool {
        self.kept().is_some()
    }

    /// How many requests wait for a picture being read.
    #[cfg(test)]
    pub(crate) fn pictures_waiting(&self) -> usize {
        self.reading.waiting()
    }

    /// A page of the history of `session`, or of its subagent `agent`. A session the index does
    /// not list reads as an unreadable one.
    pub(crate) fn page(
        &self,
        session: &SessionId,
        agent: Option<&SubagentId>,
        request: &PageRequest,
    ) -> Result<HistoryPage, ReadError> {
        self.forget_expired();
        let at = self.index.transcript(session);
        let at = at.ok_or(ReadError::Unreadable)?;
        self.files.page(&at, agent, request)
    }

    /// The report of `session`, cleaned and cut to what a frame holds.
    pub(crate) fn report(&self, session: &SessionId) -> Result<Report, ReadError> {
        self.forget_expired();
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
