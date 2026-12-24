//! The index service: what Claude's files and the host's records say, joined into the list of
//! sessions, and the answers about one session.
//!
//! `held` keeps the last read of Claude's files and is held only around the source's read, never
//! around another service. The source may lock its own cache below it, and nothing locks them
//! the other way round. `places`, kept with each read, holds the folders already looked up in it;
//! it is taken alone, to read or to add one entry, never around a lookup. A reader that panics
//! leaves both as they were, and the poison is ignored.
//!
//! Over 400 lines: the one service, with the size budget that only its snapshot uses and the
//! questions of the removed list, which join the same read.

use std::cell::OnceCell;
use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use nika_kernel::ids::{AgentId, ProjectKey, SessionId};
use nika_kernel::text::{clean, home_tilde};
use nika_kernel::view::{GroupKey, GroupKind, SessionRow, Snapshot};

use crate::features::index::domain::ReportFile;
use crate::features::index::domain::facts::{Facts, Seen};
use crate::features::index::domain::folders::{CWD_MAX, GitRead, Place, fold_scratchpad, place_of};
use crate::features::index::domain::groups::{Listed, group, key_of, new_group};
use crate::features::index::domain::removed::Removed;
use crate::features::index::domain::rows::{Row, is_running, merge};
use crate::features::index::domain::sources::{
    Gaps, GeneralRecords, SessionSource, Sources, TranscriptRef, Walk,
};
use crate::features::projects::Projects;
use crate::features::sessions::Sessions;
use crate::features::settings::SettingsService;
use crate::shared::clock::Clock;

/// How long a read of Claude's files is used again.
pub(crate) const SOURCE_TTL: Duration = Duration::from_secs(3);
/// The most bytes of an encoded snapshot (decision D-15).
pub(crate) const SNAPSHOT_MAX: usize = 1_000_000;
/// The most characters of a worktree's name.
const WORKTREE_MAX: usize = 120;

/// What the index is built from.
pub(crate) struct IndexPorts {
    pub(crate) source: Arc<dyn SessionSource>,
    pub(crate) sessions: Arc<Sessions>,
    pub(crate) projects: Arc<Projects>,
    pub(crate) settings: Arc<SettingsService>,
    pub(crate) general: Arc<dyn GeneralRecords>,
    pub(crate) git: Arc<dyn GitRead>,
    pub(crate) clock: Arc<dyn Clock>,
    /// The user's home folder, shown as `~`.
    pub(crate) home: Option<String>,
    /// The folder Claude keeps its scratchpads below.
    pub(crate) temp_root: Option<PathBuf>,
}

/// Whether a session runs, as far as Claude's files tell it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Running {
    Yes,
    No,
    /// No process was found for it, and the registry could not be read in full. A caller that
    /// would start a second claude on the session takes it as running.
    Unknown,
}

/// What the index knows of one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Found {
    Row {
        live: Running,
        owned: bool,
        /// The session is the one in the pane that a background session continues.
        host: bool,
        group: GroupKey,
    },
    /// No file that could be read holds the session; one that could not be read may.
    Absent,
}

/// What is known of a folder that is no listed project's, or of a listed project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderInfo {
    pub(crate) name: String,
    /// The folder as it is shown; empty for one too long to climb.
    pub(crate) dir: String,
    /// The rows of the folder that a removal takes off the list; 0 for a listed project.
    pub(crate) sessions: u32,
}

/// The folders asked for that were found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FoldersFound {
    pub(crate) found: BTreeMap<ProjectKey, FolderInfo>,
    /// Every transcript was looked at, so a key that is not in `found` has no folder.
    pub(crate) readable: bool,
}

/// What a session is called and the group it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionLabel {
    pub(crate) name: String,
    pub(crate) project: Option<String>,
}

/// The transcripts could not be listed, so no session can be said to be absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IndexUnreadable;

/// One read of Claude's files.
struct Taken {
    sources: Sources,
    /// The agents that had ended or failed before the read began (see `resumes` in `rows`).
    ended_before: BTreeSet<AgentId>,
    /// The folders looked up while this read is used, so that a folder is climbed once per read.
    places: Mutex<HashMap<Option<String>, Place>>,
}

impl Taken {
    fn places(&self) -> MutexGuard<'_, HashMap<Option<String>, Place>> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The last read of Claude's files, and when it was made.
struct Held {
    at: Instant,
    taken: Arc<Taken>,
}

/// The sessions on this machine.
pub(crate) struct Index {
    ports: IndexPorts,
    held: Mutex<Option<Held>>,
}

/// The projects and the folder lookups of one operation over one read.
struct Places<'a> {
    index: &'a Index,
    taken: &'a Taken,
    listed: Vec<Listed>,
    /// The roots of the listed projects that exist, asked for once.
    roots: OnceCell<Vec<PathBuf>>,
}

impl Places<'_> {
    fn of(&self, cwd: Option<&str>) -> Place {
        let key = cwd.map(str::to_owned);
        if let Some(place) = self.taken.places().get(&key) {
            return place.clone();
        }
        let place = self.index.place(cwd, &|| self.roots());
        self.taken.places().insert(key, place.clone());
        place
    }

    fn roots(&self) -> &[PathBuf] {
        self.roots.get_or_init(|| {
            let git = &self.index.ports.git;
            let roots = self.listed.iter().map(|listed| &listed.root);
            roots.filter(|root| git.exists(root)).cloned().collect()
        })
    }
}

impl Index {
    pub(crate) fn new(ports: IndexPorts) -> Self {
        Self {
            ports,
            held: Mutex::new(None),
        }
    }

    /// The list the app is shown, at most [`SNAPSHOT_MAX`] bytes: rows of sessions that do not
    /// run go first, then subagents, then running rows that no agent owns. Only the running rows
    /// of nika's own agents can keep it above that. What `removed` covers is left out and only
    /// counted.
    pub(crate) fn snapshot(&self, removed: &Removed) -> Snapshot {
        let taken = self.taken();
        let sources = &taken.sources;
        let facts = self.facts(&taken, sources.seen.clone());
        let places = self.places(&taken);
        let rows = self.rows(&facts, self.ports.clock.unix_ms(), &places);
        let live: BTreeSet<SessionId> = rows
            .iter()
            .filter(|row| row.live)
            .map(|row| row.wire.session.clone())
            .collect();
        let of = |cwd: Option<&str>| places.of(cwd);
        let home = self.ports.home.as_deref();
        let (groups, hidden) = group(rows, &places.listed, home, &of, removed);
        let mut snapshot = Snapshot {
            groups,
            hidden,
            skipped: sources.skipped,
            more: sources.more,
            sessions_readable: sources.sessions_readable,
            transcripts_readable: sources.transcripts_readable,
        };
        fit(&mut snapshot, &live);
        snapshot
    }

    /// The transcript of `session`, as the last read listed it.
    pub(crate) fn transcript(&self, session: &SessionId) -> Option<TranscriptRef> {
        self.taken().sources.files.get(session).cloned()
    }

    /// The report of `session`, when the last read listed one.
    pub(crate) fn report(&self, session: &SessionId) -> Option<ReportFile> {
        self.taken().sources.report_files.get(session).cloned()
    }

    /// The transcripts of the group's sessions of any age, the newest first. `General` has only
    /// the sessions of nika's records that no listed project takes. With them, what the walk
    /// over every transcript did not give, of any group.
    pub(crate) fn transcripts_of(&self, group: &GroupKey) -> (Vec<TranscriptRef>, Gaps) {
        let taken = self.taken();
        let Walk { found, gaps } = self.ports.source.all();
        let (seen, files): (Vec<Seen>, Vec<TranscriptRef>) = found.into_iter().unzip();
        let files: BTreeMap<SessionId, TranscriptRef> = files
            .into_iter()
            .map(|file| (file.session.clone(), file))
            .collect();
        let facts = self.facts(&taken, seen);
        let places = self.places(&taken);
        // A time of 0 sets no age limit: `merge` drops only what is older than a week before it.
        let rows = self.rows(&facts, 0, &places);
        let mut found = Vec::new();
        for row in rows {
            if key(&row, &places) != *group {
                continue;
            }
            for session in std::iter::once(&row.wire.session).chain(&row.host_id) {
                if *group == GroupKey::General && !facts.general.contains(session) {
                    continue;
                }
                found.extend(files.get(session).cloned());
            }
        }
        found.sort_by_key(|file| (Reverse(file.mtime_ms), file.session.clone()));
        (found, gaps)
    }

    /// Whether `session` runs, is nika's and where it belongs, whatever its age.
    ///
    /// # Errors
    ///
    /// [`IndexUnreadable`] when it is not found and the look was not whole: its listed transcript
    /// cannot be read, the transcripts could not be listed, or Claude's session files were not all
    /// read.
    pub(crate) fn find(&self, session: &SessionId) -> Result<Found, IndexUnreadable> {
        let taken = self.taken();
        let sources = &taken.sources;
        let places = self.places(&taken);
        let mut facts = self.facts(&taken, sources.seen.clone());
        let now = self.ports.clock.unix_ms();
        let complete = sources.sessions_readable && sources.skipped == 0;
        let answer = |rows| row_of(rows, session, &places, complete);
        if let Some(found) = answer(self.rows(&facts, now, &places)) {
            return Ok(found);
        }
        // Too old for the list: its own transcript is read, and only it.
        if let Some(file) = sources.files.get(session) {
            facts.seen = vec![self.ports.source.one(file).ok_or(IndexUnreadable)?];
            if let Some(found) = answer(self.rows(&facts, 0, &places)) {
                return Ok(found);
            }
        }
        if sources.transcripts_readable && complete {
            Ok(Found::Absent)
        } else {
            Err(IndexUnreadable)
        }
    }

    /// The sessions of the rows that always show, and of their hosts: no removal of them would
    /// take a row off the list.
    pub(crate) fn always_shown(&self) -> BTreeSet<SessionId> {
        let taken = self.taken();
        let facts = self.facts(&taken, taken.sources.seen.clone());
        let places = self.places(&taken);
        let rows = self.rows(&facts, self.ports.clock.unix_ms(), &places);
        rows.into_iter()
            .filter(Row::always_shown)
            .flat_map(|row| std::iter::once(row.wire.session).chain(row.host_id))
            .collect()
    }

    /// The key of the folder of the sessions that have none.
    pub(crate) fn unknown_folder(&self) -> ProjectKey {
        self.ports.git.key(None)
    }

    /// The folders of `keys`: the listed projects and the folders of the last read, else those of
    /// one walk over the transcripts of any age. The folder that is unknown is none.
    pub(crate) fn folders(&self, keys: &[ProjectKey]) -> FoldersFound {
        let taken = self.taken();
        let places = self.places(&taken);
        let mut found: BTreeMap<ProjectKey, FolderInfo> = places
            .listed
            .iter()
            .filter(|listed| keys.contains(&listed.key))
            .map(|listed| {
                let info = FolderInfo {
                    name: listed.name.clone(),
                    dir: listed.dir.clone(),
                    sessions: 0,
                };
                (listed.key.clone(), info)
            })
            .collect();
        let mut readable = taken.sources.transcripts_readable;
        let facts = self.facts(&taken, taken.sources.seen.clone());
        let rows = self.rows(&facts, self.ports.clock.unix_ms(), &places);
        self.count_folders(rows, keys, &places, &mut found);
        let missing: Vec<ProjectKey> = keys
            .iter()
            .filter(|key| !found.contains_key(key))
            .cloned()
            .collect();
        if !missing.is_empty() {
            let seen: Vec<Seen> = (self.ports.source.all().found.into_iter())
                .map(|(seen, _)| seen)
                .collect();
            // A walk that is cut at its bound, or that could not read a file, proves no absence.
            let walked: BTreeSet<&SessionId> = seen.iter().map(|seen| &seen.session).collect();
            readable &= taken.sources.files.keys().all(|id| walked.contains(id));
            let facts = self.facts(&taken, seen);
            // A time of 0 sets no age limit.
            let rows = self.rows(&facts, 0, &places);
            self.count_folders(rows, &missing, &places, &mut found);
        }
        FoldersFound { found, readable }
    }

    /// Adds to `found` the folders of `rows` whose key is in `wanted` and no listed project's.
    fn count_folders(
        &self,
        rows: Vec<Row>,
        wanted: &[ProjectKey],
        places: &Places<'_>,
        found: &mut BTreeMap<ProjectKey, FolderInfo>,
    ) {
        let home = self.ports.home.as_deref();
        for row in rows {
            let GroupKey::Project(own) = key(&row, places) else {
                continue;
            };
            let place = places.of(row.place_cwd.as_deref());
            let listed = places.listed.iter().any(|listed| listed.key == own);
            if listed || place.root.is_none() || !wanted.contains(&own) {
                continue;
            }
            let info = found.entry(own.clone()).or_insert_with(|| {
                let group = new_group(GroupKey::Project(own), &place, home);
                FolderInfo {
                    name: group.name,
                    dir: group.dir.unwrap_or_default(),
                    sessions: 0,
                }
            });
            if !row.always_shown() {
                info.sessions = info.sessions.saturating_add(1);
            }
        }
    }

    /// What the sessions of `ids` are called, whatever their age. One that nika knows nothing of
    /// has no entry.
    pub(crate) fn labels(&self, ids: &[SessionId]) -> BTreeMap<SessionId, SessionLabel> {
        let taken = self.taken();
        let places = self.places(&taken);
        let mut facts = self.facts(&taken, taken.sources.seen.clone());
        let mut labels = BTreeMap::new();
        let rows = self.rows(&facts, self.ports.clock.unix_ms(), &places);
        self.label_rows(rows, ids, &places, &mut labels);
        // Too old for the list: their own transcripts are read, and only those.
        facts.seen = ids
            .iter()
            .filter(|id| !labels.contains_key(id))
            .filter_map(|id| self.ports.source.one(taken.sources.files.get(id)?))
            .collect();
        if !facts.seen.is_empty() {
            let rows = self.rows(&facts, 0, &places);
            self.label_rows(rows, ids, &places, &mut labels);
        }
        labels
    }

    /// Adds to `labels` the rows that are a session of `ids`, or host one, and have none yet.
    fn label_rows(
        &self,
        rows: Vec<Row>,
        ids: &[SessionId],
        places: &Places<'_>,
        labels: &mut BTreeMap<SessionId, SessionLabel>,
    ) {
        let home = self.ports.home.as_deref();
        for row in rows {
            let sessions = std::iter::once(&row.wire.session).chain(&row.host_id);
            for session in sessions.filter(|session| ids.contains(session)) {
                labels.entry(session.clone()).or_insert_with(|| {
                    let group = key(&row, places);
                    let listed = places
                        .listed
                        .iter()
                        .find(|listed| group == GroupKey::Project(listed.key.clone()));
                    let project = match listed {
                        Some(listed) => listed.name.clone(),
                        None => new_group(group, &places.of(row.place_cwd.as_deref()), home).name,
                    };
                    SessionLabel {
                        name: row.wire.name.clone(),
                        project: Some(project),
                    }
                });
            }
        }
    }

    /// Panics a thread while it holds the folders of the last read.
    #[cfg(test)]
    pub(crate) fn poison_places(&self) {
        let taken = self.taken();
        std::thread::scope(|scope| {
            let holder = scope.spawn(|| {
                let _places = taken.places();
                panic!("poisoned for a test");
            });
            assert!(holder.join().is_err());
        });
        assert!(taken.places.is_poisoned());
    }

    /// The last read of Claude's files, a new one when it is [`SOURCE_TTL`] old. A read takes the
    /// sessions of nika's agents at that time, so one of an agent that starts inside those seconds
    /// is picked up by the next read.
    fn taken(&self) -> Arc<Taken> {
        // Before `held`: no lock is held while another service is called. And before the read: an
        // agent that ended by now has left nothing of its own process for the read to find.
        let agents = self.ports.sessions.owned();
        let ended_before: BTreeSet<AgentId> = agents
            .iter()
            .filter(|agent| !is_running(agent.row.status))
            .map(|agent| agent.row.id.clone())
            .collect();
        let owned: BTreeSet<SessionId> = agents.into_iter().map(|agent| agent.session).collect();
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = held.as_ref()
            && self.ports.clock.now().duration_since(held.at) < SOURCE_TTL
        {
            return Arc::clone(&held.taken);
        }
        let taken = Arc::new(Taken {
            sources: self.ports.source.read(self.ports.clock.unix_ms(), &owned),
            ended_before,
            places: Mutex::default(),
        });
        *held = Some(Held {
            // After the read: a slow one is not old on arrival.
            at: self.ports.clock.now(),
            taken: Arc::clone(&taken),
        });
        taken
    }

    /// What is joined: the read `taken` with the transcripts of `seen`, the host's agents and
    /// nika's records as they are now.
    fn facts(&self, taken: &Taken, seen: Vec<Seen>) -> Facts {
        let sources = &taken.sources;
        Facts {
            live: sources.live.clone(),
            seen,
            subs: sources.subs.clone(),
            reports: sources.reports.clone(),
            owned: self.ports.sessions.owned(),
            ended_before_read: taken.ended_before.clone(),
            general: self.ports.general.sessions().into_iter().collect(),
        }
    }

    fn places<'a>(&'a self, taken: &'a Taken) -> Places<'a> {
        let home = self.ports.home.as_deref().unwrap_or_default();
        let listed = self.ports.projects.listed_roots();
        Places {
            index: self,
            taken,
            listed: listed
                .into_iter()
                .map(|(key, name, root)| Listed {
                    key,
                    name,
                    dir: home_tilde(&root.to_string_lossy(), home),
                    root,
                })
                .collect(),
            roots: OnceCell::new(),
        }
    }

    /// The project of `cwd`: the one of its repository, or, for a folder in a scratchpad that is
    /// gone, the listed project whose sessions made it (0.x `foldScratchpad`). `roots` gives the
    /// listed folders that exist.
    fn place<'a>(&self, cwd: Option<&str>, roots: &dyn Fn() -> &'a [PathBuf]) -> Place {
        let git = &*self.ports.git;
        let place = place_of(cwd, git);
        let (Some(cwd), Some(temp_root), Some(root)) =
            (cwd, self.ports.temp_root.as_deref(), place.root.as_deref())
        else {
            return place;
        };
        // A folder over the limit is not asked about: the stat could only fail.
        if place.worktree.is_some() || cwd.len() > CWD_MAX || git.exists(root) {
            return place;
        }
        let cwd = Path::new(cwd);
        let Some(found) = fold_scratchpad(cwd, temp_root, roots()) else {
            return place;
        };
        let name = |path: &Path| path.file_name().map(|n| n.to_string_lossy().into_owned());
        Place {
            key: git.key(Some(&found)),
            label: name(&found).unwrap_or_default(),
            worktree: name(cwd).and_then(|name| clean(&name, WORKTREE_MAX)),
            root: Some(found),
        }
    }

    fn rows(&self, facts: &Facts, now_ms: u64, places: &Places<'_>) -> Vec<Row> {
        let compaction = self.ports.settings.compaction();
        let of = |cwd: Option<&str>| places.of(cwd);
        merge(facts, now_ms, &compaction, self.ports.home.as_deref(), &of)
    }
}

/// The answer about `session` from the row that is it, or the row it hosts. `complete` says that
/// the registry was read in full, so a row without a process does not run.
fn row_of(
    rows: Vec<Row>,
    session: &SessionId,
    places: &Places<'_>,
    complete: bool,
) -> Option<Found> {
    let row = rows
        .into_iter()
        .find(|row| row.wire.session == *session || row.host_id.as_ref() == Some(session))?;
    let live = match (row.live, complete) {
        (true, _) => Running::Yes,
        (false, true) => Running::No,
        (false, false) => Running::Unknown,
    };
    Some(Found::Row {
        live,
        owned: row.wire.agent.is_some(),
        host: row.wire.session != *session,
        group: key(&row, places),
    })
}

/// The group `row` belongs to.
fn key(row: &Row, places: &Places<'_>) -> GroupKey {
    let place = places.of(row.place_cwd.as_deref());
    key_of(row.project.as_ref(), row.general, &place, &places.listed)
}

/// Makes `snapshot` encode to at most [`SNAPSHOT_MAX`] bytes, taking in this order until it
/// does: the rows of sessions not in `live`; the subagents of the rows left, each counted in its
/// row's `subagents_more`; the rows no agent owns. Within each step the least recently active
/// goes first. Each row left out counts in `more`. A live row that an agent owns always stays.
fn fit(snapshot: &mut Snapshot, live: &BTreeSet<SessionId>) {
    // Most snapshots fit, and the ticker asks once a second: one encoding, not one per step.
    if size(snapshot) <= SNAPSHOT_MAX {
        return;
    }
    drop_rows(snapshot, |row| !live.contains(&row.session));
    empty_subagents(snapshot);
    drop_rows(snapshot, |row| row.agent.is_none());
}

/// The bytes of `value` as the app gets it.
fn size<T: serde::Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(0, |bytes| bytes.len())
}

/// The order rows are taken in: the least recently active first.
fn older(a: &SessionRow, b: &SessionRow) -> Ordering {
    (a.last_activity, &b.session).cmp(&(b.last_activity, &a.session))
}

/// Empties the subagents of rows, the oldest first, while `snapshot` is too big.
fn empty_subagents(snapshot: &mut Snapshot) {
    loop {
        let excess = size(snapshot).saturating_sub(SNAPSHOT_MAX);
        let groups = snapshot.groups.iter_mut();
        let mut rows: Vec<&mut SessionRow> = groups
            .flat_map(|group| &mut group.sessions)
            .filter(|row| !row.subagents.is_empty())
            .collect();
        if excess == 0 || rows.is_empty() {
            return;
        }
        rows.sort_by(|a, b| older(a, b));
        let mut freed = 0;
        for row in rows {
            if freed >= excess {
                break;
            }
            // Less the brackets that stay.
            freed += size(&row.subagents).saturating_sub(2);
            let count = u32::try_from(row.subagents.len()).unwrap_or(u32::MAX);
            row.subagents_more = row.subagents_more.saturating_add(count);
            row.subagents.clear();
        }
    }
}

/// Leaves out rows that `may` go, the oldest first, while `snapshot` is too big, and then the
/// groups that are no project and have no row left.
fn drop_rows(snapshot: &mut Snapshot, may: impl Fn(&SessionRow) -> bool) {
    loop {
        let excess = size(snapshot).saturating_sub(SNAPSHOT_MAX);
        if excess == 0 {
            return;
        }
        let rows = snapshot.groups.iter().flat_map(|group| &group.sessions);
        let mut candidates: Vec<_> = rows.filter(|row| may(row)).collect();
        candidates.sort_by(|a, b| older(a, b));
        let mut freed = 0;
        let dropped: BTreeSet<SessionId> = candidates
            .into_iter()
            .take_while(|row| {
                let needed = freed < excess;
                // The row and its comma.
                freed += size(row) + 1;
                needed
            })
            .map(|row| row.session.clone())
            .collect();
        if dropped.is_empty() {
            return;
        }
        for group in &mut snapshot.groups {
            group.sessions.retain(|row| !dropped.contains(&row.session));
        }
        snapshot
            .groups
            .retain(|group| group.kind == GroupKind::Project || !group.sessions.is_empty());
        let count = u32::try_from(dropped.len()).unwrap_or(u32::MAX);
        snapshot.more = snapshot.more.saturating_add(count);
    }
}
