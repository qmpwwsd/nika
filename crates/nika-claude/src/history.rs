//! The history of a transcript, as the app pages through it.
//!
//! A transcript is read in windows from its end, never whole, and a page stops where its answer
//! still fits one frame. A line longer than a window is read on its own, one at a time, and its
//! page is kept. Of a line only the keys an entry shows are read (rule 4). Every text comes from
//! a file an agent can write, so it is cleaned before it leaves here.

use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use nika_kernel::ids::ImageRef;
use nika_kernel::limiter::TaskLimiter;
use nika_kernel::lru::Lru;
use nika_kernel::view::{LIMIT_MAX, PageRequest};
use nika_platform::safe_read::{SafeFile, open_regular};
use nika_platform::user::Owner;

use crate::picture::in_line;
pub use crate::picture::{Picture, PictureError};

mod entries;
mod long;
mod pages;
#[cfg(test)]
mod probe;

#[cfg(test)]
mod tests;

pub use entries::RawEntry;

/// The bytes of one window.
const WINDOW: usize = 1_048_576;
/// The files read at once.
const READS: NonZeroUsize = NonZeroUsize::MIN.saturating_add(3);
/// The long pages kept.
const CACHED_PAGES: NonZeroUsize = NonZeroUsize::MIN.saturating_add(15);

/// One page of a transcript, oldest entry first.
#[derive(Debug, Clone)]
pub struct RawPage {
    /// Its entries.
    pub entries: Vec<RawEntry>,
    /// What to ask for the page before this one; `None` at the start of the transcript.
    pub next_before: Option<u64>,
    /// Entries of the page were left out.
    pub cut: bool,
}

/// Why there is no page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryError {
    /// `before` is past the end of the transcript.
    BeforePastEnd,
    /// The file is no plain file of the user, or it changed while it was read.
    Unreadable,
}

/// What a kept long page was read from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    path: PathBuf,
    end: u64,
    modified: SystemTime,
}

/// Reads pages of transcripts. One holds the limits and the kept long pages of the whole host.
///
/// The slots are always taken in the order `pictures`, `reads`, `long`, so no two reads can wait
/// for each other. No lock is held while a file is read.
pub struct HistoryReader {
    /// One picture at a time.
    pictures: TaskLimiter,
    /// The files open at once.
    reads: TaskLimiter,
    /// One long line at a time.
    long: TaskLimiter,
    /// The pages of long lines. Held only to get or put one.
    cache: Mutex<Lru<Key, RawPage>>,
    #[cfg(test)]
    probe: std::sync::Arc<probe::Probe>,
}

impl HistoryReader {
    /// A reader with nothing kept.
    #[must_use]
    pub fn new() -> Self {
        Self {
            pictures: TaskLimiter::new(NonZeroUsize::MIN),
            reads: TaskLimiter::new(READS),
            long: TaskLimiter::new(NonZeroUsize::MIN),
            cache: Mutex::new(Lru::new(CACHED_PAGES)),
            #[cfg(test)]
            probe: std::sync::Arc::default(),
        }
    }

    /// The page of the transcript at `path` that `request` asks for. A limit out of 1 to
    /// [`LIMIT_MAX`] is held in it.
    ///
    /// # Errors
    ///
    /// [`HistoryError::BeforePastEnd`], or [`HistoryError::Unreadable`] for a file that is no
    /// plain file of `owner` or that got shorter while it was read.
    pub fn page(
        &self,
        path: &Path,
        owner: &Owner,
        request: &PageRequest,
    ) -> Result<RawPage, HistoryError> {
        self.reads.run(|| self.read_page(path, owner, request))
    }

    /// The picture that `at` names in the transcript at `path`. Its line is opened only at a
    /// line start and read under the bounds of a page.
    ///
    /// # Errors
    ///
    /// [`PictureError::NotThere`] for a reference that names no picture and for a file that
    /// cannot be read as [`HistoryReader::page`] reads it, [`PictureError::NotImage`] and
    /// [`PictureError::TooLarge`] for what it holds.
    pub fn picture(
        &self,
        path: &Path,
        owner: &Owner,
        at: &ImageRef,
    ) -> Result<Picture, PictureError> {
        self.pictures.run(|| {
            self.reads
                .run(|| self.long.run(|| self.read_picture(path, owner, at)))
        })
    }

    fn read_picture(
        &self,
        path: &Path,
        owner: &Owner,
        at: &ImageRef,
    ) -> Result<Picture, PictureError> {
        let (offset, block, part) = at.parts();
        let mut source = self.open(path, owner).map_err(|_| PictureError::NotThere)?;
        let read = |source: &mut Source| in_line(&line_at(source, offset)?, block, part);
        #[cfg(test)]
        let picture = {
            let probe = std::sync::Arc::clone(&source.probe);
            probe.reading_long(|| read(&mut source))
        };
        #[cfg(not(test))]
        let picture = read(&mut source);
        picture
    }

    fn read_page(
        &self,
        path: &Path,
        owner: &Owner,
        request: &PageRequest,
    ) -> Result<RawPage, HistoryError> {
        // Before the open, so that a file replaced in between is kept under the old time.
        let modified = modified(path);
        let mut source = self.open(path, owner)?;
        let len = source.len();
        let end = request.before.unwrap_or(len);
        if end > len {
            return Err(HistoryError::BeforePastEnd);
        }
        let start = end.saturating_sub(WINDOW as u64);
        let window = source.exact(start, usize::try_from(end - start).unwrap_or(WINDOW))?;
        let limit = usize::from(request.limit.clamp(1, LIMIT_MAX));
        if let Some(page) = pages::window_page(&window, start, end == len, limit) {
            return Ok(page);
        }
        let terminated = window.last() == Some(&b'\n');
        drop(window);
        let line = long::LongLine {
            path,
            end,
            modified,
            terminated,
        };
        self.long.run(|| self.long_page(&mut source, &line))
    }

    #[cfg_attr(
        not(test),
        expect(clippy::unused_self, reason = "a test counts the files a reader opens")
    )]
    fn open(&self, path: &Path, owner: &Owner) -> Result<Source, HistoryError> {
        let file = open_regular(path, owner).map_err(|_| HistoryError::Unreadable)?;
        Ok(Source {
            file,
            #[cfg(test)]
            probe: self.probe.opened(),
        })
    }

    fn cache(&self) -> MutexGuard<'_, Lru<Key, RawPage>> {
        // A page is put or got whole, so a poisoned cache is as good as any other.
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for HistoryReader {
    fn default() -> Self {
        Self::new()
    }
}

/// When the file at `path` was written.
fn modified(path: &Path) -> Option<SystemTime> {
    fs::symlink_metadata(path).ok()?.modified().ok()
}

/// The line that starts at `offset`, its newline included when it has one. A line over
/// [`long::LINE_MAX`] is too large.
fn line_at(source: &mut Source, offset: u64) -> Result<Vec<u8>, PictureError> {
    let not_there = |_| PictureError::NotThere;
    let len = source.len();
    if offset >= len {
        return Err(PictureError::NotThere);
    }
    if offset > 0 && source.exact(offset - 1, 1).map_err(not_there)? != b"\n" {
        return Err(PictureError::NotThere);
    }
    let mut line = Vec::new();
    let mut at = offset;
    while at < len {
        let ask = usize::try_from(len - at).map_or(WINDOW, |left| left.min(WINDOW));
        let chunk = source.exact(at, ask).map_err(not_there)?;
        let newline = chunk.iter().position(|&byte| byte == b'\n');
        line.extend_from_slice(&chunk[..newline.map_or(chunk.len(), |n| n + 1)]);
        if line.len() as u64 > long::LINE_MAX {
            return Err(PictureError::TooLarge);
        }
        if newline.is_some() {
            break;
        }
        at += ask as u64;
    }
    Ok(line)
}

/// One open transcript.
struct Source {
    file: SafeFile,
    #[cfg(test)]
    probe: std::sync::Arc<probe::Probe>,
}

impl Source {
    /// The size the file had when it was opened.
    fn len(&self) -> u64 {
        self.file.len()
    }

    /// The `len` bytes at `offset`; a file that got shorter since its open is unreadable.
    fn exact(&mut self, offset: u64, len: usize) -> Result<Vec<u8>, HistoryError> {
        let bytes = self
            .file
            .read_at(offset, len)
            .map_err(|_| HistoryError::Unreadable)?;
        #[cfg(test)]
        self.probe.read(bytes.len());
        if bytes.len() < len {
            return Err(HistoryError::Unreadable);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
impl Drop for Source {
    fn drop(&mut self) {
        self.probe.closed();
    }
}
