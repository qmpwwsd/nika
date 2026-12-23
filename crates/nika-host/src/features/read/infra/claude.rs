//! Transcripts and reports over Claude's own files.

use std::collections::{BTreeMap, BTreeSet};

use std::path::PathBuf;

use nika_claude::history::{HistoryError, HistoryReader, PictureError as LineError, RawEntry};
use nika_claude::subagents::{Subagent, read_subagents, transcripts};
use nika_claude::transcript::TranscriptFile;
use nika_kernel::ids::{ImageRef, SubagentId, ToolUseId};
use nika_kernel::view::{HistoryEntry, HistoryPage, PageRequest};
use nika_platform::safe_read::{SafeFile, open_regular};
use nika_platform::user::Owner;

use crate::features::index::{ReportFile, TranscriptRef};
use crate::features::read::domain::{
    Picture, PictureError, REPORT_MAX, ReadError, ReportText, Transcripts,
};

/// Lists the metas of a session's subagents.
pub(crate) type Metas = Box<dyn Fn(&TranscriptFile, &Owner) -> Vec<Subagent> + Send + Sync>;

/// The reader of the whole host: its [`HistoryReader`] holds the slots every page is read in.
pub(crate) struct ClaudeTranscripts {
    reader: HistoryReader,
    owner: Owner,
    metas: Metas,
}

impl ClaudeTranscripts {
    #[cfg_attr(
        not(all(test, feature = "test-fakes")),
        expect(dead_code, reason = "Task 15 of E3.2 builds the host's read service")
    )]
    pub(crate) fn new(owner: Owner) -> Self {
        Self {
            reader: HistoryReader::new(),
            owner,
            metas: Box::new(read_subagents),
        }
    }

    /// As [`Self::new`], with another listing of the metas.
    #[cfg(all(test, feature = "test-fakes"))]
    pub(crate) fn with_metas(owner: Owner, metas: Metas) -> Self {
        Self {
            metas,
            ..Self::new(owner)
        }
    }

    /// Which subagent each tool call started: a call that exactly one meta names, and whose
    /// subagent has a transcript. A listing that fails gives no links.
    fn links(&self, file: &TranscriptFile) -> BTreeMap<ToolUseId, SubagentId> {
        let mut named: BTreeMap<ToolUseId, Option<SubagentId>> = BTreeMap::new();
        for sub in (self.metas)(file, &self.owner) {
            if let Some(tool_use) = sub.tool_use {
                named
                    .entry(tool_use)
                    .and_modify(|id| *id = None)
                    .or_insert(Some(sub.id));
            }
        }
        let listed: BTreeSet<SubagentId> = transcripts(file).into_iter().map(|f| f.id).collect();
        named
            .into_iter()
            .filter_map(|(tool_use, id)| Some((tool_use, id.filter(|id| listed.contains(id))?)))
            .collect()
    }

    /// The entries as they are shown, a call that started a subagent linked to it.
    fn linked(&self, file: &TranscriptFile, raw: &[RawEntry]) -> Vec<HistoryEntry> {
        let calls = raw.iter().any(|entry| entry.tool_use().is_some());
        let links = if calls {
            self.links(file)
        } else {
            BTreeMap::new()
        };
        raw.iter()
            .map(|raw| {
                let mut entry = raw.entry().clone();
                entry.subagent = raw.tool_use().and_then(|id| links.get(id)).cloned();
                entry
            })
            .collect()
    }
}

impl Transcripts for ClaudeTranscripts {
    fn page(
        &self,
        at: &TranscriptRef,
        agent: Option<&SubagentId>,
        request: &PageRequest,
    ) -> Result<HistoryPage, ReadError> {
        let file = transcript_file(at);
        let path = path_of(&file, agent).ok_or(ReadError::NoSubagent)?;
        let page = self
            .reader
            .page(&path, &self.owner, request)
            .map_err(|error| match error {
                HistoryError::BeforePastEnd => ReadError::BeforePastEnd,
                HistoryError::Unreadable => ReadError::Unreadable,
            })?;
        // A subagent's own page carries no links.
        let entries = match agent {
            None => self.linked(&file, &page.entries),
            Some(_) => page.entries.iter().map(|raw| raw.entry().clone()).collect(),
        };
        Ok(HistoryPage {
            entries,
            next_before: page.next_before,
            cut: page.cut,
        })
    }

    fn picture(
        &self,
        at: &TranscriptRef,
        agent: Option<&SubagentId>,
        image: &ImageRef,
    ) -> Result<Picture, PictureError> {
        let file = transcript_file(at);
        let path = path_of(&file, agent).ok_or(PictureError::NotThere)?;
        match self.reader.picture(&path, &self.owner, image) {
            Ok(found) => Ok(Picture {
                kind: found.kind,
                bytes: found.bytes,
            }),
            Err(LineError::NotThere) => Err(PictureError::NotThere),
            Err(LineError::NotImage) => Err(PictureError::NotImage),
            Err(LineError::TooLarge) => Err(PictureError::TooLarge),
        }
    }

    fn report(&self, file: &ReportFile) -> Result<ReportText, ReadError> {
        let open = open_regular(&file.path, &self.owner).map_err(|_| ReadError::Unreadable)?;
        report_text(open)
    }
}

fn transcript_file(at: &TranscriptRef) -> TranscriptFile {
    TranscriptFile {
        session: at.session.clone(),
        path: at.path.clone(),
        mtime_ms: at.mtime_ms,
        size: at.size,
    }
}

/// The transcript of `file`, or of its subagent `agent` as the session's listing has it.
fn path_of(file: &TranscriptFile, agent: Option<&SubagentId>) -> Option<PathBuf> {
    match agent {
        None => Some(file.path.clone()),
        Some(agent) => transcripts(file)
            .into_iter()
            .find(|listed| listed.id == *agent)
            .map(|listed| listed.path),
    }
}

/// The text of the report `open`. Whether it is cut is judged by what was read, so a report that
/// grows while it is read is flagged.
pub(crate) fn report_text(mut open: SafeFile) -> Result<ReportText, ReadError> {
    let mut bytes = open
        .read_at(0, REPORT_MAX + 1)
        .map_err(|_| ReadError::Unreadable)?;
    let truncated = bytes.len() > REPORT_MAX;
    bytes.truncate(REPORT_MAX);
    let kept = if truncated {
        whole_characters(&bytes)
    } else {
        &bytes
    };
    Ok(ReportText {
        text: String::from_utf8_lossy(kept).into_owned(),
        truncated,
    })
}

/// `bytes` without the start of a character that the end of `bytes` cuts.
fn whole_characters(bytes: &[u8]) -> &[u8] {
    let tail = bytes.utf8_chunks().last().map_or(&[][..], |c| c.invalid());
    let cut = std::str::from_utf8(tail).is_err_and(|e| e.error_len().is_none());
    let end = bytes.len() - if cut { tail.len() } else { 0 };
    bytes.get(..end).unwrap_or(bytes)
}
