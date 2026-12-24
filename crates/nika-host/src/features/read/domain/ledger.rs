//! The usage ledger of one group: the token totals of each transcript by hour and model, and how
//! far the transcript was read. It holds session ids, hour buckets, model ids and token counts,
//! never text.
//!
//! Its file is `{"v":1,"files":{<key>:{size,mtime,offset,last,hours}}}`, where `last` and each of
//! `hours` is `[hour, model, input, output, cache_read, cache_write]`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nika_kernel::error::ErrorBody;
use nika_kernel::ids::{ModelId, SessionId, SubagentId};
use nika_kernel::view::GroupKey;
use serde::{Deserialize, Serialize};

/// The most bytes of a ledger file.
pub(crate) const LEDGER_MAX: u64 = 16 * 1024 * 1024;
/// The hours before its file's time that a total is kept, and the hours the ledger keeps a
/// file that did not change.
const KEEP_HOURS: u64 = 30 * 24;
pub(crate) const HOUR_MS: u64 = 3_600_000;
/// The hours a line of a transcript may be ahead of its file's time.
const AHEAD_HOURS: u64 = 24;
const VERSION: u64 = 1;

/// The most models that one transcript keeps apart; [`OTHER_MODEL`] takes no place among them.
pub(crate) const MODELS_MAX: usize = 32;
/// The model id that holds the tokens of every further model.
pub(crate) const OTHER_MODEL: &str = "claude-other";

/// Under which model id the tokens of a model are kept in one transcript.
pub(crate) struct ModelLimit {
    named: BTreeSet<ModelId>,
}

impl ModelLimit {
    /// The limit of a transcript that holds `models` already.
    pub(crate) fn of<'a>(models: impl IntoIterator<Item = &'a ModelId>) -> Self {
        Self {
            named: models
                .into_iter()
                .filter(|model| model.as_str() != OTHER_MODEL)
                .cloned()
                .collect(),
        }
    }

    /// `model` itself while there is a place for it, else [`OTHER_MODEL`].
    pub(crate) fn file(&mut self, model: &ModelId) -> ModelId {
        if model.as_str() == OTHER_MODEL || self.named.contains(model) {
            return model.clone();
        }
        if self.named.len() < MODELS_MAX {
            self.named.insert(model.clone());
            return model.clone();
        }
        // The id is a valid one, which a test asserts.
        ModelId::parse(OTHER_MODEL).unwrap_or_else(|_| model.clone())
    }
}

/// Whether a total of `hour` is kept for a file changed at `mtime_ms`. The clock takes no
/// part: an hour that a wrong clock dropped would be gone, because the file is not read again.
/// An agent can write a transcript, and this window bounds what one file holds.
pub(crate) fn is_kept(hour: u64, mtime_ms: u64) -> bool {
    let changed = mtime_ms / HOUR_MS;
    hour >= changed.saturating_sub(KEEP_HOURS) && hour <= changed.saturating_add(AHEAD_HOURS)
}

/// The tokens of one or more assistant entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Tokens {
    pub(crate) input: u64,
    pub(crate) output: u64,
    pub(crate) cache_read: u64,
    pub(crate) cache_write: u64,
}

impl Tokens {
    /// Adds `more`, each number stopping at the largest one there is.
    pub(crate) fn add(&mut self, more: Self) {
        self.input = self.input.saturating_add(more.input);
        self.output = self.output.saturating_add(more.output);
        self.cache_read = self.cache_read.saturating_add(more.cache_read);
        self.cache_write = self.cache_write.saturating_add(more.cache_write);
    }
}

/// The numbers of one assistant entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Unix milliseconds / 3,600,000.
    pub(crate) hour: u64,
    pub(crate) model: ModelId,
    pub(crate) tokens: Tokens,
}

/// The transcript of a session, or of one of its subagents.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct UsageKey {
    pub(crate) session: SessionId,
    pub(crate) agent: Option<SubagentId>,
}

impl UsageKey {
    /// Reads the text that [`Display`](fmt::Display) writes.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (session, agent) = match text.split_once('/') {
            Some((session, agent)) => (session, Some(SubagentId::parse(agent).ok()?)),
            None => (text, None),
        };
        Some(Self {
            session: SessionId::parse(session).ok()?,
            agent,
        })
    }
}

impl fmt::Display for UsageKey {
    /// `<session>` or `<session>/<agent>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.session.as_str())?;
        match &self.agent {
            Some(agent) => write!(f, "/{}", agent.as_str()),
            None => Ok(()),
        }
    }
}

/// What the ledger knows of one transcript.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FileUsage {
    /// The size and the time of the file when it was last read.
    pub(crate) size: u64,
    pub(crate) mtime_ms: u64,
    /// The byte of the first line not read yet.
    pub(crate) offset: u64,
    /// The last assistant entry before `offset`.
    pub(crate) last: Option<Entry>,
    /// The totals by hour and model.
    pub(crate) hours: BTreeMap<(u64, ModelId), Tokens>,
}

/// The totals of the transcripts of one group.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Ledger {
    pub(crate) files: BTreeMap<UsageKey, FileUsage>,
}

/// What to do with a transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    /// Nothing is new.
    Skip,
    /// Read from this byte on and add to what is kept.
    From(u64),
    /// It is not the file that was read: the caller drops what is kept and reads from the start.
    Again,
}

/// `[hour, model, input, output, cache_read, cache_write]`.
#[derive(Serialize, Deserialize)]
struct Row(u64, String, u64, u64, u64, u64);

impl Row {
    fn of(hour: u64, model: &ModelId, tokens: Tokens) -> Self {
        Self(
            hour,
            model.as_str().to_owned(),
            tokens.input,
            tokens.output,
            tokens.cache_read,
            tokens.cache_write,
        )
    }

    fn entry(self) -> Option<Entry> {
        let Self(hour, model, input, output, cache_read, cache_write) = self;
        Some(Entry {
            hour,
            model: ModelId::parse(&model).ok()?,
            tokens: Tokens {
                input,
                output,
                cache_read,
                cache_write,
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
struct Document {
    v: u64,
    files: BTreeMap<String, FileDocument>,
}

#[derive(Serialize, Deserialize)]
struct FileDocument {
    size: u64,
    mtime: u64,
    offset: u64,
    last: Option<Row>,
    hours: Vec<Row>,
}

impl FileDocument {
    fn of(file: &FileUsage) -> Self {
        Self {
            size: file.size,
            mtime: file.mtime_ms,
            offset: file.offset,
            last: (file.last.as_ref()).map(|last| Row::of(last.hour, &last.model, last.tokens)),
            hours: (file.hours.iter())
                .map(|((hour, model), &tokens)| Row::of(*hour, model, tokens))
                .collect(),
        }
    }

    fn usage(self) -> Option<FileUsage> {
        let last = match self.last {
            Some(row) => Some(row.entry()?),
            None => None,
        };
        let mut hours: BTreeMap<_, Tokens> = BTreeMap::new();
        for row in self.hours {
            let entry = row.entry()?;
            let sum = hours.entry((entry.hour, entry.model)).or_default();
            sum.add(entry.tokens);
        }
        Some(FileUsage {
            size: self.size,
            mtime_ms: self.mtime,
            offset: self.offset,
            last,
            hours,
        })
    }
}

impl Ledger {
    /// The ledger of a file's bytes; `None` when they do not parse or a value fails its check.
    pub(crate) fn parse(bytes: &[u8]) -> Option<Self> {
        let document: Document = serde_json::from_slice(bytes).ok()?;
        if document.v != VERSION {
            return None;
        }
        let files = (document.files.into_iter())
            .map(|(key, file)| Some((UsageKey::parse(&key)?, file.usage()?)))
            .collect::<Option<_>>()?;
        Some(Self { files })
    }

    /// The bytes of its file. Writing plain numbers and texts cannot fail; if it did, the empty
    /// bytes would read as no ledger.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let document = Document {
            v: VERSION,
            files: (self.files.iter())
                .map(|(key, file)| (key.to_string(), FileDocument::of(file)))
                .collect(),
        };
        serde_json::to_vec(&document).unwrap_or_default()
    }

    /// What to read of the transcript `key`, which is now `size` bytes, changed at `mtime_ms`.
    pub(crate) fn next(&self, key: &UsageKey, size: u64, mtime_ms: u64) -> Next {
        let Some(file) = self.files.get(key) else {
            return Next::From(0);
        };
        // A read from past the end would find nothing and count as done, for ever.
        if size < file.offset {
            return Next::Again;
        }
        if size == file.size && mtime_ms == file.mtime_ms {
            return if file.offset == size {
                Next::Skip
            } else {
                Next::From(file.offset)
            };
        }
        if size > file.size && mtime_ms >= file.mtime_ms {
            return Next::From(file.offset);
        }
        Next::Again
    }

    /// Whether [`prune`](Self::prune) would drop anything at the hour `now_hour`.
    pub(crate) fn has_old(&self, now_hour: u64) -> bool {
        let oldest = now_hour.saturating_sub(KEEP_HOURS);
        self.files.values().any(|file| {
            let mut hours = file.hours.keys();
            file.mtime_ms / HOUR_MS < oldest
                || hours.any(|&(hour, _)| !is_kept(hour, file.mtime_ms))
        })
    }

    /// Drops the files changed more than 30 days before the hour `now_hour`, which are read
    /// again if the clock was wrong, and of the others the hours that [`is_kept`] refuses.
    pub(crate) fn prune(&mut self, now_hour: u64) {
        let oldest = now_hour.saturating_sub(KEEP_HOURS);
        self.files.retain(|_, file| {
            let mtime_ms = file.mtime_ms;
            file.hours.retain(|&(hour, _), _| is_kept(hour, mtime_ms));
            mtime_ms / HOUR_MS >= oldest
        });
    }
}

/// Where the ledgers are kept, one for each group.
pub(crate) trait LedgerFiles: Send + Sync {
    /// The ledger of `group`; empty when there is none, or what is there is no ledger.
    ///
    /// # Errors
    ///
    /// The file could not be read this time: a good ledger may be there, so the caller saves
    /// nothing over it.
    fn load(&self, group: &GroupKey) -> Result<Ledger, ErrorBody>;

    /// Keeps `ledger` as the one of `group`; the old one stays when this fails.
    fn save(&self, group: &GroupKey, ledger: &Ledger) -> Result<(), ErrorBody>;
}

#[cfg(test)]
mod tests;
