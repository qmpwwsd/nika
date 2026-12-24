//! The usage numbers over Claude's own files, as the types of this feature.

use std::collections::BTreeMap;

use nika_claude::subagents::listed_transcripts;
use nika_claude::transcript::TranscriptFile;
use nika_claude::usage::{Resume, UsageEntry, scan};
use nika_platform::user::Owner;

use crate::features::index::TranscriptRef;
use crate::features::read::domain::ledger::{Entry, ModelLimit, Tokens, UsageKey, is_kept};
use crate::features::read::domain::{ReadError, Scanned, UsageFile, UsageFiles};

/// The transcripts of one user.
pub(crate) struct ClaudeUsage {
    owner: Owner,
}

impl ClaudeUsage {
    pub(crate) fn new(owner: Owner) -> Self {
        Self { owner }
    }
}

impl UsageFiles for ClaudeUsage {
    fn list(&self, of: &[TranscriptRef]) -> (Vec<UsageFile>, bool) {
        let mut found = Vec::new();
        let mut whole = true;
        for at in of {
            found.push(UsageFile {
                key: UsageKey {
                    session: at.session.clone(),
                    agent: None,
                },
                path: at.path.clone(),
                size: at.size,
                mtime_ms: at.mtime_ms,
            });
            let file = TranscriptFile {
                session: at.session.clone(),
                path: at.path.clone(),
                mtime_ms: at.mtime_ms,
                size: at.size,
            };
            let (subagents, listed) = listed_transcripts(&file);
            whole &= listed;
            found.extend(subagents.into_iter().map(|sub| UsageFile {
                key: UsageKey {
                    session: at.session.clone(),
                    agent: Some(sub.id),
                },
                path: sub.path,
                size: sub.size,
                mtime_ms: sub.mtime_ms,
            }));
        }
        (found, whole)
    }

    fn scan(
        &self,
        file: &UsageFile,
        offset: u64,
        last: Option<&Entry>,
        budget: u64,
    ) -> Result<Scanned, ReadError> {
        let from = Resume {
            offset,
            last: last.map(|last| UsageEntry {
                hour: last.hour,
                model: last.model.clone(),
                tokens: nika_claude::usage::Tokens {
                    input: last.tokens.input,
                    output: last.tokens.output,
                    cache_read: last.tokens.cache_read,
                    cache_write: last.tokens.cache_write,
                },
            }),
        };
        // What a failed scan gave is dropped with `sums`.
        let mut sums: BTreeMap<_, Tokens> = BTreeMap::new();
        // The map of one scan stays as small as the one in the ledger.
        let mut limit = ModelLimit::of([]);
        let done = scan(&file.path, &self.owner, &from, budget, &mut |one| {
            // Before the sum, so that the map holds no more hours than the ledger keeps.
            if is_kept(one.hour, file.mtime_ms) {
                let sum = sums.entry((one.hour, limit.file(&one.model))).or_default();
                sum.add(entry_of(one).tokens);
            }
        })
        .map_err(|_| ReadError::Unreadable)?;
        Ok(Scanned {
            entries: sums
                .into_iter()
                .map(|((hour, model), tokens)| Entry {
                    hour,
                    model,
                    tokens,
                })
                .collect(),
            offset: done.resume.offset,
            last: done.resume.last.as_ref().map(entry_of),
            read: done.read,
            from_disk: done.from_disk,
            done: done.done,
        })
    }
}

fn entry_of(one: &UsageEntry) -> Entry {
    Entry {
        hour: one.hour,
        model: one.model.clone(),
        tokens: Tokens {
            input: one.tokens.input,
            output: one.tokens.output,
            cache_read: one.tokens.cache_read,
            cache_write: one.tokens.cache_write,
        },
    }
}
