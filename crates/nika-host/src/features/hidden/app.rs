//! The service over the removed list.
//!
//! Two locks, neither held while another service is called. `writes` makes one write of the list
//! at a time: it is held across the read, the change and the save of the file. The sessions that
//! always show are asked for right before it. `warned` guards the set of causes already logged
//! and is held only to add to it. A write that finds something ignored, or a file that cannot be
//! read, takes `warned` and then the log's own lock below `writes`; nothing takes them the other
//! way round.
//!
//! A list that cannot be read now may still be whole, so it hides nothing and no write replaces
//! it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::{ProjectKey, SessionId};
use nika_kernel::text::clean;
use nika_kernel::view::{HiddenGroup, HiddenList, HiddenSession};

use crate::features::hidden::domain::store::{Target, add, drop_one, encode, parse, prune};
use crate::features::hidden::domain::{HiddenFile, Unread};
use crate::features::index::{Found, Index, Removed};
use crate::features::projects::Projects;
use crate::shared::clock::Clock;
use crate::shared::log::{HostLog, LogEvent};
use crate::shared::pipeline::{conflict, refusal};

/// The most entries of one kind the list answers.
const SHOWN: usize = 100;
/// The most characters of a folder's name, of the folder, and of a session's name and project.
const LABEL_MAX: usize = 120;
const DIR_MAX: usize = 300;
const NAME_MAX: usize = 80;

/// What the removal of a folder did.
pub(crate) struct GroupRemoved {
    /// The rows of the folder it takes off the list.
    pub(crate) sessions: u32,
    /// The entries the write dropped.
    pub(crate) dropped: u32,
}

/// The sessions and folders the user removed from the list.
pub(crate) struct HiddenService {
    file: Arc<dyn HiddenFile>,
    index: Arc<Index>,
    projects: Arc<Projects>,
    clock: Arc<dyn Clock>,
    log: Option<Arc<HostLog>>,
    writes: Mutex<()>,
    warned: Mutex<BTreeSet<&'static str>>,
}

impl HiddenService {
    pub(crate) fn new(
        file: Arc<dyn HiddenFile>,
        index: Arc<Index>,
        projects: Arc<Projects>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            file,
            index,
            projects,
            clock,
            log: None,
            writes: Mutex::new(()),
            warned: Mutex::default(),
        }
    }

    /// The service, saying in `log` once for each cause that the file or a part of it is ignored.
    pub(crate) fn warning_to(mut self, log: Arc<HostLog>) -> Self {
        self.log = Some(log);
        self
    }

    /// What is removed now: the entries past their age or the cap do not count. A list that
    /// cannot be read now hides nothing.
    pub(crate) fn removed(&self) -> Removed {
        self.current().unwrap_or_default()
    }

    /// [`Self::removed`], which tells a list that cannot be read from an empty one.
    fn current(&self) -> Result<Removed, Unread> {
        let now = self.clock.unix_ms();
        let mut removed = self.read(now)?;
        prune(&mut removed, &BTreeSet::new(), now, None);
        Ok(removed)
    }

    /// The newest [`SHOWN`] of each kind, with what nika can tell of them.
    pub(crate) fn list(&self) -> HiddenList {
        let removed = self.removed();
        let (sessions, sessions_more) = newest(removed.sessions);
        let (groups, groups_more) = newest(removed.groups);
        HiddenList {
            sessions: self.named_sessions(sessions),
            groups: self.named_groups(groups),
            sessions_more,
            groups_more,
        }
    }

    fn named_sessions(&self, sessions: Vec<(SessionId, u64)>) -> Vec<HiddenSession> {
        if sessions.is_empty() {
            return Vec::new();
        }
        let ids: Vec<SessionId> = sessions.iter().map(|(id, _)| id.clone()).collect();
        let labels = self.index.labels(&ids);
        let named = |(session, at): (SessionId, u64)| {
            let label = labels.get(&session);
            HiddenSession {
                name: label.and_then(|label| clean(&label.name, NAME_MAX)),
                project: label.and_then(|label| clean(label.project.as_deref()?, NAME_MAX)),
                session,
                at,
            }
        };
        sessions.into_iter().map(named).collect()
    }

    fn named_groups(&self, groups: Vec<(ProjectKey, u64)>) -> Vec<HiddenGroup> {
        if groups.is_empty() {
            return Vec::new();
        }
        let keys: Vec<ProjectKey> = groups.iter().map(|(key, _)| key.clone()).collect();
        let found = self.index.folders(&keys).found;
        let named = |(group, at): (ProjectKey, u64)| {
            let folder = found.get(&group);
            HiddenGroup {
                name: folder.and_then(|folder| clean(&folder.name, LABEL_MAX)),
                dir: folder.and_then(|folder| clean(&folder.dir, DIR_MAX)),
                group,
                at,
            }
        };
        groups.into_iter().map(named).collect()
    }

    /// Removes the session of its own row; the number of entries the write dropped.
    ///
    /// # Errors
    ///
    /// `unavailable` when the index cannot tell or the list cannot be read, `not_found` for a
    /// session no row is, `conflict` `live` for one that always shows, and the refusal of the save.
    pub(crate) fn remove_session(&self, session: SessionId) -> Result<u32, ErrorBody> {
        match self.index.find(&session) {
            Err(_) => Err(refusal(ErrorCode::Unavailable)),
            Ok(Found::Absent | Found::Row { host: true, .. }) => Err(refusal(ErrorCode::NotFound)),
            Ok(Found::Row { .. }) => self.remove(Target::Session(session)),
        }
    }

    /// Removes the folder of `key`. A key that is stored is stamped again even when no folder has
    /// it now.
    ///
    /// # Errors
    ///
    /// `not_found` for no folder, `conflict` `registered` for a project, `unavailable` when the
    /// index cannot tell that there is none or the list cannot be read, and the refusal of the
    /// save.
    pub(crate) fn remove_group(&self, key: ProjectKey) -> Result<GroupRemoved, ErrorBody> {
        if key == self.index.unknown_folder() {
            return Err(refusal(ErrorCode::NotFound));
        }
        let listed = self.projects.listed_roots();
        if listed.iter().any(|(project, ..)| *project == key) {
            return Err(conflict(ConflictReason::Registered, None));
        }
        let folders = self.index.folders(std::slice::from_ref(&key));
        let folder = folders.found.get(&key);
        let stored = || self.current().map_err(unavailable);
        if folder.is_none() && !stored()?.groups.contains_key(&key) {
            return Err(refusal(if folders.readable {
                ErrorCode::NotFound
            } else {
                ErrorCode::Unavailable
            }));
        }
        let sessions = folder.map_or(0, |folder| folder.sessions);
        let dropped = self.remove(Target::Group(key))?;
        Ok(GroupRemoved { sessions, dropped })
    }

    /// Removes `target` from the list; the number of entries this write dropped.
    ///
    /// # Errors
    ///
    /// `conflict` `live` for a session that always shows, `unavailable` when the list cannot be
    /// read, and the refusal of the save; the list is as it was.
    pub(crate) fn remove(&self, target: Target) -> Result<u32, ErrorBody> {
        let shown = self.index.always_shown();
        if let Target::Session(session) = &target
            && shown.contains(session)
        {
            return Err(conflict(ConflictReason::Live, None));
        }
        let _writes = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.clock.unix_ms();
        let mut removed = self.read(now).map_err(unavailable)?;
        let added = target.clone();
        add(&mut removed, target, now);
        let dropped = prune(&mut removed, &shown, now, Some(&added));
        self.file.save(&encode(&removed))?;
        Ok(dropped)
    }

    /// Shows `target` again. When there is nothing to take out, nothing is written.
    ///
    /// # Errors
    ///
    /// `unavailable` when the list cannot be read, and the refusal of the save; the list is as it
    /// was.
    pub(crate) fn show(&self, target: &Target) -> Result<(), ErrorBody> {
        let shown = self.index.always_shown();
        let _writes = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.clock.unix_ms();
        let mut removed = self.read(now).map_err(unavailable)?;
        let had = drop_one(&mut removed, target);
        if prune(&mut removed, &shown, now, None) == 0 && !had {
            return Ok(());
        }
        self.file.save(&encode(&removed))
    }

    /// The well-formed entries of the file.
    fn read(&self, now_ms: u64) -> Result<Removed, Unread> {
        let loaded = self.file.load().inspect_err(|_| self.warn("cannot-read"))?;
        let Some(bytes) = loaded else {
            return Ok(Removed::default());
        };
        let (removed, ignored) = parse(&bytes, now_ms);
        if let Some(why) = ignored {
            self.warn(why);
        }
        Ok(removed)
    }

    fn warn(&self, why: &'static str) {
        let Some(log) = &self.log else { return };
        let first = self
            .warned
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(why);
        if first {
            log.write(LogEvent::HiddenIgnored { why });
        }
    }
}

/// The answer of a write when the list cannot be read.
fn unavailable(_: Unread) -> ErrorBody {
    refusal(ErrorCode::Unavailable)
}

/// The newest [`SHOWN`] entries, of two as new the lower id first, and how many are left out.
fn newest<K: Ord>(entries: BTreeMap<K, u64>) -> (Vec<(K, u64)>, u32) {
    let mut entries: Vec<(K, u64)> = entries.into_iter().collect();
    // A stable sort of a list in id order.
    entries.sort_by_key(|(_, at)| Reverse(*at));
    let more = entries.len().saturating_sub(SHOWN);
    entries.truncate(SHOWN);
    (entries, u32::try_from(more).unwrap_or(u32::MAX))
}
