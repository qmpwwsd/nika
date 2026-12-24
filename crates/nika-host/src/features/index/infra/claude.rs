//! The index's source over Claude's own files: the registry, the transcripts, the subagents and
//! the report files, turned into the index's words.
//!
//! It takes one lock, its cache of transcript facts, and calls nothing outside `nika_claude`
//! while it holds it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use nika_claude::dirs::ClaudeDir;
use nika_claude::liveness::{Liveness, liveness};
use nika_claude::registry::{JobId, RegistryEntry, read_registry};
use nika_claude::reports::{index_reports, report_dirs};
use nika_claude::subagents::{label, read_subagents};
use nika_claude::transcript::{Facts, FactsCache, TranscriptFile, index_transcripts};
use nika_kernel::ids::{ProjectKey, SessionId};
use nika_kernel::view::{SubagentRow, SubagentState, TurnView};
use nika_platform::safe_read::is_real_dir;
use nika_platform::user::Owner;

use crate::features::index::domain::ReportFile;
use crate::features::index::domain::facts::{Live, Reported, Seen, SeenContext, SeenFacts, Sub};
use crate::features::index::domain::rows::ACTIVE_WINDOW_MS;
use crate::features::index::domain::sources::{Gaps, SessionSource, Sources, TranscriptRef, Walk};

/// The most transcripts one read takes the facts of.
pub(crate) const TRANSCRIPTS_MAX: usize = 4096;

/// The most of nika's project folders one read looks for reports in.
const PROJECTS_MAX: usize = 4096;

/// The folder Claude keeps the scratchpads of `owner` below; none on Windows.
pub(crate) fn temp_root(owner: &Owner) -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        "/private/tmp"
    } else {
        "/tmp"
    };
    match owner {
        Owner::Uid(uid) if !cfg!(windows) => Some(PathBuf::from(format!("{base}/claude-{uid}"))),
        Owner::Uid(_) | Owner::Sid(_) => None,
    }
}

/// Claude's folder and the report folders, read as the user `owner`.
pub(crate) struct ClaudeSource {
    dir: ClaudeDir,
    owner: Owner,
    temp_root: Option<PathBuf>,
    /// nika's `projects` folder: `<key>/reports` of each project holds nika's own reports.
    projects: Option<PathBuf>,
    /// The most transcripts one read takes; a test sets a small one.
    max: usize,
    cache: Mutex<FactsCache>,
}

impl ClaudeSource {
    pub(crate) fn new(
        dir: ClaudeDir,
        owner: Owner,
        temp_root: Option<PathBuf>,
        projects: Option<PathBuf>,
    ) -> Self {
        Self {
            dir,
            owner,
            temp_root,
            projects,
            max: TRANSCRIPTS_MAX,
            cache: Mutex::new(FactsCache::new()),
        }
    }

    /// The facts of `files`, leaving out one that cannot be read, and the newest time of those
    /// left out, as [`Gaps::refused`] has it. `listed` is how many transcripts are on disk,
    /// which sizes the cache.
    fn facts_of(
        &self,
        files: &[&TranscriptFile],
        listed: usize,
    ) -> (Vec<(Seen, TranscriptRef)>, Option<u64>) {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.keep_for(listed);
        let mut refused = None;
        let found = files
            .iter()
            .filter_map(|file| {
                let Ok(facts) = cache.facts(file, &self.owner) else {
                    // 0 is a time the OS did not say.
                    let at = Some(file.mtime_ms).filter(|&at| at > 0);
                    refused = refused.max(Some(at.unwrap_or(u64::MAX)));
                    return None;
                };
                Some((seen_of(file, &facts), ref_of(file)))
            })
            .collect();
        (found, refused)
    }

    fn subagents(
        &self,
        sessions: &BTreeSet<SessionId>,
        files: &BTreeMap<SessionId, TranscriptFile>,
    ) -> BTreeMap<SessionId, Vec<Sub>> {
        let of = |session: &SessionId| {
            let subs: Vec<Sub> = read_subagents(files.get(session)?, &self.owner)
                .into_iter()
                .map(|sub| Sub {
                    finished: sub.finished,
                    row: SubagentRow {
                        id: sub.id,
                        label: label(sub.agent_type.as_deref()),
                        description: sub.description,
                        model: sub.model,
                        // The index decides the state from `finished` and the session.
                        state: SubagentState::Finished,
                        last_activity: sub.last_activity,
                    },
                })
                .collect();
            (!subs.is_empty()).then(|| (session.clone(), subs))
        };
        sessions.iter().filter_map(of).collect()
    }

    /// What the reports of `sessions` say, and where those that have a report file are.
    fn reports(
        &self,
        sessions: &BTreeSet<SessionId>,
    ) -> (
        BTreeMap<SessionId, Reported>,
        BTreeMap<SessionId, ReportFile>,
    ) {
        let own = self.projects.as_deref();
        let own = own.map(|projects| project_reports(projects, PROJECTS_MAX));
        let dirs = report_dirs(self.temp_root.as_deref(), &own.unwrap_or_default());
        let index = index_reports(&dirs, &self.owner);
        let mut reports = BTreeMap::new();
        let mut files = BTreeMap::new();
        for session in sessions {
            let Some(report) = index.get(session) else {
                continue;
            };
            if let Some(path) = &report.file {
                let file = ReportFile {
                    name: report.name.clone(),
                    path: path.clone(),
                };
                files.insert(session.clone(), file);
            }
            let reported = Reported {
                name: report.name.clone(),
                status: report.status.clone(),
                rc: report.rc,
                has_file: report.file.is_some(),
            };
            reports.insert(session.clone(), reported);
        }
        (reports, files)
    }
}

/// `<projects>/<key>/reports` for every real folder of `projects` that a project key names.
/// `report_dirs` then keeps those whose `reports` is a real folder.
fn project_reports(projects: &Path, max: usize) -> Vec<PathBuf> {
    // nika's folders are agent-writable (rule 9): a link is not followed.
    if !is_real_dir(projects) {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(projects) else {
        return Vec::new();
    };
    let mut names: Vec<OsString> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.file_name())
        .filter(|name| name.to_str().is_some_and(|n| ProjectKey::parse(n).is_ok()))
        .collect();
    // The bound cuts the same folders each time, and only folders a key names count against it.
    names.sort_unstable();
    names.truncate(max);
    names
        .iter()
        .map(|name| projects.join(name).join("reports"))
        .collect()
}

impl SessionSource for ClaudeSource {
    fn read(&self, now_ms: u64, owned: &BTreeSet<SessionId>) -> Sources {
        let index = index_transcripts(&self.dir);
        let registry = read_registry(&self.dir, &self.owner);
        let cutoff = now_ms.saturating_sub(ACTIVE_WINDOW_MS);
        let live = live_of(&registry.entries);
        // These are read at any age, and before the others.
        let mut kept: BTreeSet<SessionId> = live.iter().map(|live| live.session.clone()).collect();
        kept.extend(owned.iter().cloned());
        let mut wanted = newest_first(&index.files);
        wanted.retain(|file| file.mtime_ms >= cutoff || kept.contains(&file.session));
        // A stable sort: each half stays newest first.
        wanted.sort_by_key(|file| !kept.contains(&file.session));
        let more = wanted.len().saturating_sub(self.max);
        wanted.truncate(self.max);
        let seen: Vec<Seen> = self
            .facts_of(&wanted, index.files.len())
            .0
            .into_iter()
            .map(|(seen, _)| seen)
            .collect();
        let mut sessions = kept;
        sessions.extend(seen.iter().map(|seen| seen.session.clone()));
        let (reports, report_files) = self.reports(&sessions);
        Sources {
            subs: self.subagents(&sessions, &index.files),
            reports,
            report_files,
            files: index
                .files
                .values()
                .map(|file| (file.session.clone(), ref_of(file)))
                .collect(),
            live,
            seen,
            skipped: registry.skipped,
            more: u32::try_from(more).unwrap_or(u32::MAX),
            sessions_readable: registry.readable,
            transcripts_readable: index.readable,
        }
    }

    fn all(&self) -> Walk {
        let index = index_transcripts(&self.dir);
        let mut files = newest_first(&index.files);
        files.truncate(self.max);
        let (found, refused) = self.facts_of(&files, index.files.len());
        // A Claude folder without transcripts is whole.
        let none = fs::symlink_metadata(self.dir.projects())
            .is_err_and(|error| error.kind() == ErrorKind::NotFound);
        let gaps = Gaps {
            unlisted: !index.readable && !none,
            refused,
        };
        Walk { found, gaps }
    }

    fn one(&self, file: &TranscriptRef) -> Option<Seen> {
        let file = TranscriptFile {
            session: file.session.clone(),
            path: file.path.clone(),
            mtime_ms: file.mtime_ms,
            size: file.size,
        };
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let facts = cache.facts(&file, &self.owner).ok()?;
        Some(seen_of(&file, &facts))
    }
}

/// The newest first, and of two as new by session.
fn newest_first(files: &BTreeMap<SessionId, TranscriptFile>) -> Vec<&TranscriptFile> {
    let mut files: Vec<&TranscriptFile> = files.values().collect();
    files.sort_by_key(|file| (Reverse(file.mtime_ms), &file.session));
    files
}

fn ref_of(file: &TranscriptFile) -> TranscriptRef {
    TranscriptRef {
        session: file.session.clone(),
        path: file.path.clone(),
        mtime_ms: file.mtime_ms,
        size: file.size,
    }
}

fn seen_of(file: &TranscriptFile, facts: &Facts) -> Seen {
    Seen {
        session: file.session.clone(),
        mtime_ms: file.mtime_ms,
        facts: SeenFacts {
            cwd: facts.cwd.clone(),
            git_branch: facts.git_branch.clone(),
            version: facts.version.clone(),
            ai_title: facts.ai_title.clone(),
            custom_title: facts.custom_title.clone(),
            last_prompt: facts.last_prompt.clone(),
            bridge: facts.bridge.clone(),
            model: facts.model.clone(),
            started_at: facts.started_at,
            last_at: facts.last_at,
            has_conversation: facts.has_conversation,
            context: facts.context.as_ref().map(|context| SeenContext {
                tokens: context.tokens,
                model: context.model.clone(),
            }),
            last_turn: facts.last_turn.map(|turn| TurnView {
                by: turn.by,
                at: turn.at,
            }),
        },
    }
}

/// The name of `job`: its place among the distinct job ids in `jobs`, which gets it when new.
fn job_name<'a>(jobs: &mut Vec<&'a JobId>, job: Option<&'a JobId>) -> Option<String> {
    let job = job?;
    let at = jobs.iter().position(|known| *known == job);
    let at = at.unwrap_or_else(|| {
        jobs.push(job);
        jobs.len() - 1
    });
    Some(at.to_string())
}

/// The entries whose process lives. A job id is only compared for equality, so each distinct one
/// is named by the order it came in.
fn live_of(entries: &[RegistryEntry]) -> Vec<Live> {
    let mut jobs: Vec<&JobId> = Vec::new();
    let mut live = Vec::new();
    for entry in entries {
        let found = liveness(entry);
        if !found.is_live() {
            continue;
        }
        live.push(Live {
            session: entry.session.clone(),
            cwd: entry.cwd.clone(),
            name: entry.name.clone(),
            status: entry.status.clone(),
            job: job_name(&mut jobs, entry.job.as_ref()),
            parked_job: job_name(&mut jobs, entry.parked_job.as_ref()),
            version: entry.version.clone(),
            bridge: entry.bridge.clone(),
            name_by_user: entry.name_by_user,
            background: entry.background,
            unverified: found == Liveness::Unverified,
            started_at: entry.started_at,
            updated_at: entry.updated_at,
        });
    }
    live
}

// The fixture of a Claude folder is behind the feature.
#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod tests;
