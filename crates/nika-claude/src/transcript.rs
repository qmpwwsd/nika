//! Claude's transcripts: `<claude dir>/projects/<slug>/<session>.jsonl`, one file per session.
//!
//! A transcript can be hundreds of megabytes, so only its two ends are read: 64 KiB of head and
//! 256 KiB of tail, once 2 MiB of tail when the smaller one holds no whole line. Each is opened
//! through the safe read (rule 9), and of a line only the keys of [`Facts`] are kept (rule 4).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::io;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use nika_kernel::ids::SessionId;
use nika_kernel::lru::Lru;
use nika_platform::private_fs::FsError;
use nika_platform::safe_read::{SafeFile, is_real_dir, open_regular};
use nika_platform::user::Owner;
use serde_json::{Map, Value};

use crate::dates::iso_ms;
use crate::dirs::ClaudeDir;

mod context;
pub(crate) mod lines;

pub use context::{ContextSize, LastTurn};
use context::{context_size, last_turn};
use lines::objects;

/// The most bytes kept of one text of [`Facts`].
const FACT_TEXT_MAX: usize = 4096;
/// The bytes read from the start of a large file.
const HEAD_BYTES: u64 = 64 * 1024;
/// The bytes read from its end.
const TAIL_BYTES: u64 = 256 * 1024;
/// The bytes read from its end when [`TAIL_BYTES`] hold no whole line.
const WIDE_TAIL_BYTES: u64 = 2 * 1024 * 1024;
/// The facts kept above the number of transcripts on disk.
const CACHE_SLACK: usize = 64;
/// The facts kept until the number of transcripts is known.
const CACHE_FIRST: NonZeroUsize = NonZeroUsize::MIN.saturating_add(4095);

/// One transcript as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptFile {
    /// The session, from the file's name.
    pub session: SessionId,
    /// The file.
    pub path: PathBuf,
    /// When it was last written, Unix milliseconds.
    pub mtime_ms: u64,
    /// Its size in bytes.
    pub size: u64,
}

/// The transcripts on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptIndex {
    /// One file per session.
    pub files: BTreeMap<SessionId, TranscriptFile>,
    /// The `projects` folder is there, is no link, it and every folder below it could be
    /// listed, and every transcript named there could be looked at.
    pub readable: bool,
}

/// What the two ends of a transcript say. The texts are as Claude wrote them, not cleaned for
/// display, and each is at most 4096 bytes: a longer title or prompt is cut at a character
/// boundary, and a longer folder, branch, version, id or model is no value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// The folder the session started in.
    pub cwd: Option<String>,
    /// The git branch.
    pub git_branch: Option<String>,
    /// Claude's version.
    pub version: Option<String>,
    /// The title Claude gave the session.
    pub ai_title: Option<String>,
    /// The title the user gave it.
    pub custom_title: Option<String>,
    /// The last prompt.
    pub last_prompt: Option<String>,
    /// The id of the session on claude.ai, raw: check it as an id before use (`clean()` is not).
    pub bridge: Option<String>,
    /// The model of the last reply.
    pub model: Option<String>,
    /// The first time in the head, Unix milliseconds.
    pub started_at: Option<u64>,
    /// The last time in the tail, Unix milliseconds.
    pub last_at: Option<u64>,
    /// A prompt or a reply was seen.
    pub has_conversation: bool,
    /// How full the context is. It and `last_turn` come from the tail or the whole small file,
    /// never from a head far behind the end.
    pub context: Option<ContextSize>,
    /// Who spoke last, and when.
    pub last_turn: Option<LastTurn>,
}

/// Lists the transcripts of `dir`: regular files named `<uuid>.jsonl` in the folders of
/// `projects`, no link followed. Of two files of one session the newer one is kept.
#[must_use]
pub fn index_transcripts(dir: &ClaudeDir) -> TranscriptIndex {
    let mut index = TranscriptIndex {
        files: BTreeMap::new(),
        readable: false,
    };
    let root = dir.projects();
    if !is_real_dir(&root) {
        return index;
    }
    let Ok(listing) = fs::read_dir(&root) else {
        return index;
    };
    index.readable = true;
    let mut slugs = Vec::new();
    for item in listing {
        match item {
            Ok(item) => slugs.push(item.path()),
            Err(_) => index.readable = false,
        }
    }
    if slugs.iter().any(|slug| hidden(slug)) {
        index.readable = false;
    }
    slugs.retain(|slug| is_real_dir(slug));
    slugs.sort();
    for slug in slugs {
        if list_folder(&slug, &mut index.files).is_err() {
            index.readable = false;
        }
    }
    index
}

/// Adds the transcripts of the folder `slug` to `files`.
fn list_folder(slug: &Path, files: &mut BTreeMap<SessionId, TranscriptFile>) -> io::Result<()> {
    let mut whole = Ok(());
    for item in fs::read_dir(slug)? {
        let path = item?.path();
        if hidden(&path) {
            whole = Err(io::ErrorKind::PermissionDenied.into());
        }
        let Some(found) = transcript_at(path) else {
            continue;
        };
        match files.entry(found.session.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(found);
            }
            Entry::Occupied(mut kept) => {
                if found.mtime_ms > kept.get().mtime_ms {
                    kept.insert(found);
                }
            }
        }
    }
    whole
}

/// Whether something is at `path` that cannot be looked at, as in a folder without the right to
/// search it. What is not there is not hidden.
pub(crate) fn hidden(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|error| {
        !matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        )
    })
}

/// The transcript at `path`: a regular file named `<uuid>.jsonl`.
fn transcript_at(path: PathBuf) -> Option<TranscriptFile> {
    let stem = path.file_name()?.to_str()?.strip_suffix(".jsonl")?;
    let session = SessionId::parse(stem).ok()?;
    let meta = fs::symlink_metadata(&path)
        .ok()
        .filter(fs::Metadata::is_file)?;
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .and_then(|since| u64::try_from(since.as_millis()).ok())
        .unwrap_or(0);
    Some(TranscriptFile {
        session,
        path,
        mtime_ms,
        size: meta.len(),
    })
}

/// Reads the facts of `file`, only when `owner` owns it.
///
/// # Errors
///
/// As [`open_regular`]; [`FsError::Io`] also when a read fails.
pub fn read_facts(file: &TranscriptFile, owner: &Owner) -> Result<Facts, FsError> {
    Ends::open(&file.path, owner)?.facts()
}

/// A transcript open for reading its two ends.
struct Ends {
    file: SafeFile,
    /// How many ranges were read.
    #[cfg(test)]
    reads: u32,
}

impl Ends {
    fn open(path: &Path, owner: &Owner) -> Result<Self, FsError> {
        Ok(Self {
            file: open_regular(path, owner)?,
            #[cfg(test)]
            reads: 0,
        })
    }

    /// The facts of the whole file when it is small, else of its head and its tail. The size is
    /// the one at the open: a file that shrank since gives fewer lines.
    fn facts(&mut self) -> Result<Facts, FsError> {
        let size = self.file.len();
        if size <= HEAD_BYTES + TAIL_BYTES {
            let whole = self.range(0, size)?;
            let lines = objects(&whole, false, false);
            return Ok(with_end(facts_of(&lines, &[]), &lines));
        }
        let head = objects(&self.range(0, HEAD_BYTES)?, false, true);
        let mut tail = objects(&self.range(size - TAIL_BYTES, TAIL_BYTES)?, true, false);
        if tail.is_empty() {
            // The tail sits inside one huge line: widen once.
            let wide = size.min(WIDE_TAIL_BYTES);
            tail = objects(&self.range(size - wide, wide)?, size > wide, false);
        }
        Ok(with_end(facts_of(&head, &tail), &tail))
    }

    /// At most `length` bytes from `offset`.
    fn range(&mut self, offset: u64, length: u64) -> Result<Vec<u8>, FsError> {
        #[cfg(test)]
        {
            self.reads += 1;
        }
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        self.file.read_at(offset, length)
    }
}

/// `cwd` and `started_at` from the head first; every other fact from the tail, else from the head.
/// Without a line in `tail`, the head stands for it.
fn facts_of(head: &[Map<String, Value>], tail: &[Map<String, Value>]) -> Facts {
    let first = scan(head, Wins::First);
    let last = scan(if tail.is_empty() { head } else { tail }, Wins::Last);
    Facts {
        cwd: first.cwd.or(last.cwd),
        git_branch: last.git_branch.or(first.git_branch),
        version: last.version.or(first.version),
        ai_title: last.ai_title.or(first.ai_title),
        custom_title: last.custom_title.or(first.custom_title),
        last_prompt: last.last_prompt.or(first.last_prompt),
        bridge: last.bridge.or(first.bridge),
        model: last.model.or(first.model),
        started_at: first.started_at.or(last.started_at),
        last_at: last.last_at.or(first.last_at),
        has_conversation: first.has_conversation || last.has_conversation,
        context: None,
        last_turn: None,
    }
}

/// `facts` with what only the lines at the end of the file say.
fn with_end(mut facts: Facts, end: &[Map<String, Value>]) -> Facts {
    facts.context = context_size(end, facts.model.as_deref());
    facts.last_turn = last_turn(end);
    facts
}

/// Which value of a key a scan keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wins {
    First,
    Last,
}

impl Wins {
    fn keep(self, slot: &mut Option<String>, value: Option<String>) {
        if value.is_some() && (self == Self::Last || slot.is_none()) {
            *slot = value;
        }
    }
}

/// The facts of `lines`. `started_at` is the earliest time and `last_at` the one written last,
/// whichever value `wins`.
fn scan(lines: &[Map<String, Value>], wins: Wins) -> Facts {
    let mut facts = Facts::default();
    for line in lines {
        wins.keep(&mut facts.cwd, name(line, "cwd"));
        wins.keep(&mut facts.git_branch, name(line, "gitBranch"));
        wins.keep(&mut facts.version, name(line, "version"));
        if let Some(at) = line
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(iso_ms)
        {
            facts.started_at = Some(facts.started_at.map_or(at, |first| first.min(at)));
            facts.last_at = Some(at);
        }
        match line.get("type").and_then(Value::as_str) {
            Some("ai-title") => wins.keep(&mut facts.ai_title, prose(line, "aiTitle")),
            Some("custom-title") => {
                wins.keep(&mut facts.custom_title, prose(line, "customTitle"));
            }
            Some("last-prompt") => wins.keep(&mut facts.last_prompt, prose(line, "lastPrompt")),
            Some("bridge-session") => {
                wins.keep(&mut facts.bridge, name(line, "bridgeSessionId"));
            }
            Some("user") => facts.has_conversation = true,
            Some("assistant") => {
                facts.has_conversation = true;
                wins.keep(&mut facts.model, model_of(line));
            }
            _ => {}
        }
    }
    facts
}

/// The non-empty string of `key`, still as long as the line has it.
fn text<'a>(line: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    line.get(key)?.as_str().filter(|text| !text.is_empty())
}

/// A text to read: cut to [`FACT_TEXT_MAX`] bytes, before the character the limit would split.
fn prose(line: &Map<String, Value>, key: &str) -> Option<String> {
    let text = text(line, key)?;
    text.get(..text.floor_char_boundary(FACT_TEXT_MAX))
        .map(str::to_owned)
}

/// A value that is compared or used as a name: one over [`FACT_TEXT_MAX`] bytes is none, since a
/// cut one would be another value.
fn name(line: &Map<String, Value>, key: &str) -> Option<String> {
    text(line, key)
        .filter(|text| text.len() <= FACT_TEXT_MAX)
        .map(str::to_owned)
}

/// `message.model` of a reply. A name that starts with `<` is no model: Claude writes such a reply
/// itself, for an interrupt or an error.
fn model_of(line: &Map<String, Value>) -> Option<String> {
    let message = line.get("message")?.as_object()?;
    name(message, "model").filter(|model| !model.starts_with('<'))
}

/// The facts read before, by file.
pub struct FactsCache {
    held: Lru<PathBuf, Held>,
}

/// The facts of a file as it was.
struct Held {
    mtime_ms: u64,
    size: u64,
    facts: Arc<Facts>,
}

impl FactsCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self {
            held: Lru::new(CACHE_FIRST),
        }
    }

    /// The facts of `file`: the ones kept when its path, time and size are the same, else read
    /// again as [`read_facts`] does.
    ///
    /// # Errors
    ///
    /// As [`read_facts`].
    pub fn facts(&mut self, file: &TranscriptFile, owner: &Owner) -> Result<Arc<Facts>, FsError> {
        if let Some(held) = self.held.get(&file.path)
            && held.mtime_ms == file.mtime_ms
            && held.size == file.size
        {
            return Ok(Arc::clone(&held.facts));
        }
        let facts = Arc::new(read_facts(file, owner)?);
        self.held.insert(
            file.path.clone(),
            Held {
                mtime_ms: file.mtime_ms,
                size: file.size,
                facts: Arc::clone(&facts),
            },
        );
        Ok(facts)
    }

    /// Makes room for `files_on_disk` transcripts and a few more.
    pub fn keep_for(&mut self, files_on_disk: usize) {
        let room = files_on_disk.saturating_add(CACHE_SLACK - 1);
        self.held.resize(NonZeroUsize::MIN.saturating_add(room));
    }
}

impl Default for FactsCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
