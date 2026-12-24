//! The usage numbers of a transcript, for the reports.
//!
//! Of each assistant entry only its time, its model, its four token numbers and its message id
//! are read (rule 4). The id tells the lines of one message apart while one scan runs: it is kept
//! nowhere else.

use std::path::Path;

use nika_kernel::ids::ModelId;
use nika_platform::private_fs::FsError;
use nika_platform::safe_read::{SafeFile, open_regular};
use nika_platform::user::Owner;

mod entry;
mod held;
mod lines;
#[cfg(test)]
mod tests;

use held::Held;

/// The most bytes of a transcript line that is read, its newline included.
pub(crate) const LINE_MAX: u64 = 16_777_216;

/// The tokens of one or more assistant entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tokens {
    /// Input tokens that no cache gave.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Input tokens read from the cache.
    pub cache_read: u64,
    /// Input tokens written to the cache.
    pub cache_write: u64,
}

impl Tokens {
    /// Adds `more`, each number stopping at the largest one there is.
    pub fn add(&mut self, more: Self) {
        self.input = self.input.saturating_add(more.input);
        self.output = self.output.saturating_add(more.output);
        self.cache_read = self.cache_read.saturating_add(more.cache_read);
        self.cache_write = self.cache_write.saturating_add(more.cache_write);
    }
}

/// The numbers of one assistant entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageEntry {
    /// The hour of the entry: Unix milliseconds / 3,600,000.
    pub hour: u64,
    /// The model that answered.
    pub model: ModelId,
    /// What it used.
    pub tokens: Tokens,
}

impl UsageEntry {
    /// The model and the numbers are the same, whenever the two were written.
    fn repeats(&self, other: &Self) -> bool {
        self.model == other.model && self.tokens == other.tokens
    }
}

/// Where a scan starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resume {
    /// The byte to read from: the start of a line, or a byte inside a line that is too long.
    pub offset: u64,
    /// The last assistant entry before it, for a message that goes on past it.
    pub last: Option<UsageEntry>,
}

/// What a scan did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    /// Where the next scan starts.
    pub resume: Resume,
    /// The bytes passed: the lines read, the skipped ones included, and what was read of a line
    /// that is too long.
    pub read: u64,
    /// The bytes read from the disk. They are more than `read` by a line that waits for its
    /// newline, or by the rest of the window in which the budget ended.
    pub from_disk: u64,
    /// The end of the file was reached: nothing is left but a line that may still grow to a
    /// whole one.
    pub done: bool,
}

/// Reads the lines of the transcript at `path` from `from` on and gives `each` the numbers of its
/// assistant entries, one per message, with those of its last line.
///
/// It stops before the line that would pass `budget` bytes, but always reads one line. A line
/// with no newline yet and of 16 MiB at most is left for a later scan.
///
/// A line over 16 MiB is skipped, newline or not: its bytes count as they are read, and the scan
/// stops inside it once they pass `budget`. One scan reads at most the larger of `budget` and
/// 16 MiB, plus 1 MiB. The next scan starts inside that line. Its rest is a piece of JSON that
/// does not parse, so it gives no entry; a rest that is a whole JSON object by itself would
/// count. A rest of 16 MiB at most with no newline is left for a later scan like any other line.
///
/// A message is one only inside one scan. Split over two scans, it counts again when its numbers
/// differ, and also when they are equal but the line of another message is between.
///
/// # Errors
///
/// As [`open_regular`]; [`FsError::Io`] also when a read fails, and what `each` had by then does
/// not count.
pub fn scan(
    path: &Path,
    owner: &Owner,
    from: &Resume,
    budget: u64,
    each: &mut dyn FnMut(&UsageEntry),
) -> Result<Scan, FsError> {
    let mut file: SafeFile = open_regular(path, owner)?;
    let mut held = Held::after(from.last.clone());
    let walked = lines::walk(&mut file, from.offset, budget, &mut |line| {
        if let Some((id, entry)) = entry::parse(line) {
            held.take(id, entry, each);
        }
    })?;
    let last = held.finish(each);
    Ok(Scan {
        resume: Resume {
            offset: from.offset.saturating_add(walked.read),
            last,
        },
        read: walked.read,
        from_disk: walked.from_disk,
        done: walked.done,
    })
}
