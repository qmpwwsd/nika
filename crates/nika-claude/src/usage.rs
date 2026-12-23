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
    /// The byte of the first line to read.
    pub offset: u64,
    /// The last assistant entry before it, for a message that goes on past it.
    pub last: Option<UsageEntry>,
}

/// What a scan did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    /// Where the next scan starts.
    pub resume: Resume,
    /// The bytes of the lines read, the skipped ones included.
    pub read: u64,
    /// The end of the file was reached: no whole line is left.
    pub done: bool,
}

/// Reads the lines of the transcript at `path` from `from` on and gives `each` the numbers of its
/// assistant entries, one per message, with those of its last line.
///
/// It stops before the line that would pass `budget` bytes, but always reads one line, and never
/// reads a line that has no newline yet. A line over 16 MiB is skipped.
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
        done: walked.done,
    })
}
