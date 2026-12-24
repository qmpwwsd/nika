//! The refresh of the usage ledgers: which transcripts are read, how much at once, and when.
//!
//! A ledger is loaded once; after that the one in memory counts, and its file is a copy. No lock
//! is held while a transcript is read or a file is written. A log line names only the kind of a
//! failure.

mod background;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use nika_kernel::view::GroupKey;

use crate::features::index::Index;
use crate::features::projects::Projects;
use crate::features::read::app::usage::background::{Starter, Turn};
use crate::features::read::domain::ledger::{
    FileUsage, HOUR_MS, Ledger, LedgerFiles, Next, UsageKey, not_ahead,
};
use crate::features::read::domain::{Scanned, UsageFile, UsageFiles};
use crate::shared::clock::Clock;
use crate::shared::log::{HostLog, LogEvent};

/// The most transcripts one refresh opens.
pub(crate) const FILES_MAX: u32 = 2_000;
/// The bytes of transcripts one refresh passes; the last scan may go a line past them.
pub(crate) const BYTES_MAX: u64 = 1_073_741_824;
/// The least time between the starts of two refreshes in the background.
pub(crate) const REFRESH_EVERY: Duration = Duration::from_secs(60);
/// A transcript changed longer ago than this is not read.
pub(crate) const FILE_AGE: Duration = Duration::from_hours(30 * 24);
/// The name of the General group, as the index shows it.
const GENERAL: &str = "general";

/// What one refresh did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Refreshed {
    /// The transcripts it opened.
    pub(crate) files: u32,
    /// The bytes it passed.
    pub(crate) bytes: u64,
    /// No transcript was left for a later refresh.
    pub(crate) complete: bool,
}

/// What is known of the usage now.
#[derive(Debug, Clone, Default)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 5 of E3.3 answers usage.summary from it")
)]
pub(crate) struct UsageState {
    /// The ledger of each listed project, and of General, with the group's name.
    pub(crate) groups: Vec<(GroupKey, String, Arc<Ledger>)>,
    /// When the last refresh ended, Unix milliseconds.
    pub(crate) as_of: Option<u64>,
    /// [`Refreshed::complete`] of that refresh.
    pub(crate) complete: bool,
}

/// What stays in memory between refreshes.
#[derive(Default)]
struct Held {
    /// The listed groups, in the order they are shown.
    groups: Vec<(GroupKey, String)>,
    ledgers: BTreeMap<GroupKey, Arc<Ledger>>,
    /// The groups whose ledger is not on disk as it is here.
    unsaved: BTreeSet<GroupKey>,
    /// The size and time of each transcript whose last scan found nothing but a line that has no
    /// newline yet. It is not opened again while both are the same.
    waiting: BTreeMap<(GroupKey, UsageKey), (u64, u64)>,
    as_of: Option<u64>,
    complete: bool,
}

/// What one refresh counts.
struct Round {
    now_ms: u64,
    done: Refreshed,
    /// The kinds of failure that were logged.
    logged: BTreeSet<&'static str>,
}

/// The ledger of one group while a refresh works on it.
struct Group {
    key: GroupKey,
    ledger: Arc<Ledger>,
    /// The planned transcripts not read yet.
    left: usize,
    changed: bool,
    kept: bool,
}

/// A transcript to read, and the place of its group.
struct Planned {
    group: usize,
    file: UsageFile,
}

/// Keeps the usage ledgers of the listed projects and of General current.
pub(crate) struct UsageService {
    index: Arc<Index>,
    projects: Arc<Projects>,
    files: Arc<dyn UsageFiles>,
    ledgers: Arc<dyn LedgerFiles>,
    clock: Arc<dyn Clock>,
    log: OnceLock<Arc<HostLog>>,
    /// Another way to start the thread, for a test.
    starter: OnceLock<Starter>,
    running: AtomicBool,
    began: Mutex<Option<Instant>>,
    held: Mutex<Held>,
}

impl UsageService {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 5 of E3.3 builds it for usage.summary")
    )]
    pub(crate) fn new(
        index: Arc<Index>,
        projects: Arc<Projects>,
        files: Arc<dyn UsageFiles>,
        ledgers: Arc<dyn LedgerFiles>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            index,
            projects,
            files,
            ledgers,
            clock,
            log: OnceLock::new(),
            starter: OnceLock::new(),
            running: AtomicBool::new(false),
            began: Mutex::new(None),
            held: Mutex::new(Held::default()),
        }
    }

    /// Writes the kind of each failure to `log`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 5 of E3.3 gives it the host's log")
    )]
    pub(crate) fn warning_to(&self, log: Arc<HostLog>) {
        // The first log stays.
        let _ = self.log.set(log);
    }

    /// Refreshes on the calling thread. While another refresh runs it does nothing.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 5 of E3.3 starts the refreshes")
    )]
    pub(crate) fn refresh(&self) -> Refreshed {
        let Some(_turn) = Turn::claim(self) else {
            return Refreshed::default();
        };
        *locked(&self.began) = Some(self.clock.now());
        self.run()
    }

    /// The ledgers as they are in memory.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 5 of E3.3 answers usage.summary from it")
    )]
    pub(crate) fn state(&self) -> UsageState {
        let held = locked(&self.held);
        let groups = held.groups.iter().filter_map(|(key, name)| {
            let ledger = held.ledgers.get(key)?;
            Some((key.clone(), name.clone(), Arc::clone(ledger)))
        });
        UsageState {
            groups: groups.collect(),
            as_of: held.as_of,
            complete: held.complete,
        }
    }

    /// One refresh; the caller holds the turn.
    fn run(&self) -> Refreshed {
        let mut round = Round {
            now_ms: self.clock.unix_ms(),
            done: Refreshed {
                complete: true,
                ..Refreshed::default()
            },
            logged: BTreeSet::new(),
        };
        let mut groups = self.open(&mut round);
        let planned = self.plan(&mut groups, round.now_ms);
        self.read(&mut groups, planned, &mut round);
        // What a bound stopped, what had nothing to read and what was not saved before.
        for group in &mut groups {
            self.keep(group, &mut round);
        }
        let mut held = locked(&self.held);
        held.as_of = Some(self.clock.unix_ms());
        held.complete = round.done.complete;
        round.done
    }

    /// The listed groups with their ledgers, loaded when they are not in memory. A group whose
    /// load fails is left out of this refresh.
    fn open(&self, round: &mut Round) -> Vec<Group> {
        let listed: Vec<(GroupKey, String)> = self
            .projects
            .listed_roots()
            .into_iter()
            .map(|(key, name, _)| (GroupKey::Project(key), name))
            .chain([(GroupKey::General, GENERAL.to_owned())])
            .collect();
        {
            let keys: BTreeSet<&GroupKey> = listed.iter().map(|(key, _)| key).collect();
            let mut held = locked(&self.held);
            held.ledgers.retain(|key, _| keys.contains(key));
            held.unsaved.retain(|key| keys.contains(key));
            held.waiting.retain(|(key, _), _| keys.contains(key));
            held.groups.clone_from(&listed);
        }
        let mut groups = Vec::new();
        for (key, _) in listed {
            let Some(ledger) = self.ledger_of(&key) else {
                round.done.complete = false;
                self.warn_once(round, "load");
                continue;
            };
            groups.push(Group {
                key,
                ledger,
                left: 0,
                changed: false,
                kept: false,
            });
        }
        groups
    }

    /// The ledger of `group` from memory, or loaded into it; `None` when the load fails.
    fn ledger_of(&self, group: &GroupKey) -> Option<Arc<Ledger>> {
        let in_memory = locked(&self.held).ledgers.get(group).cloned();
        if in_memory.is_some() {
            return in_memory;
        }
        let ledger = Arc::new(self.ledgers.load(group).ok()?);
        let mut held = locked(&self.held);
        held.ledgers.insert(group.clone(), Arc::clone(&ledger));
        Some(ledger)
    }

    /// The transcripts with something new, the newest first over all groups.
    fn plan(&self, groups: &mut [Group], now_ms: u64) -> Vec<Planned> {
        let age = u64::try_from(FILE_AGE.as_millis()).unwrap_or(u64::MAX);
        let mut planned = Vec::new();
        for (place, group) in groups.iter_mut().enumerate() {
            let listed = self.files.list(&self.index.transcripts_of(&group.key));
            // A transcript listed twice is read once.
            let listed: BTreeMap<UsageKey, UsageFile> = listed
                .into_iter()
                .map(|file| (file.key.clone(), file))
                .collect();
            let held = locked(&self.held);
            for (key, file) in listed {
                let seen = (file.size, file.mtime_ms);
                if now_ms.saturating_sub(file.mtime_ms) > age
                    || held.waiting.get(&(group.key.clone(), key.clone())) == Some(&seen)
                    || group.ledger.next(&key, file.size, file.mtime_ms) == Next::Skip
                {
                    continue;
                }
                group.left += 1;
                planned.push(Planned { group: place, file });
            }
        }
        planned.sort_by(|a, b| {
            let order = |one: &Planned| (Reverse(one.file.mtime_ms), one.file.key.clone());
            order(a).cmp(&order(b))
        });
        planned
    }

    /// Reads the planned transcripts until a bound is met, and keeps each ledger after the last
    /// transcript of its group.
    fn read(&self, groups: &mut [Group], planned: Vec<Planned>, round: &mut Round) {
        for Planned { group, file } in planned {
            if round.done.files >= FILES_MAX || round.done.bytes >= BYTES_MAX {
                round.done.complete = false;
                return;
            }
            let Some(group) = groups.get_mut(group) else {
                continue;
            };
            round.done.files += 1;
            self.read_one(group, &file, round);
            group.left = group.left.saturating_sub(1);
            if group.left == 0 {
                self.keep(group, round);
            }
        }
    }

    /// Scans one transcript into the ledger of its group. A scan that fails changes nothing.
    fn read_one(&self, group: &mut Group, file: &UsageFile, round: &mut Round) {
        let mut entry = match group.ledger.next(&file.key, file.size, file.mtime_ms) {
            Next::Skip => return,
            Next::Again => FileUsage::default(),
            Next::From(_) => (group.ledger.files.get(&file.key).cloned()).unwrap_or_default(),
        };
        let budget = BYTES_MAX.saturating_sub(round.done.bytes);
        let last = entry.last.as_ref();
        let Ok(scanned) = self.files.scan(file, entry.offset, last, budget) else {
            round.done.complete = false;
            self.warn_once(round, "scan");
            return;
        };
        round.done.bytes = round.done.bytes.saturating_add(scanned.read);
        round.done.complete &= scanned.done;
        if scanned.read == 0 {
            let at = (group.key.clone(), file.key.clone());
            let seen = (file.size, file.mtime_ms);
            locked(&self.held).waiting.insert(at, seen);
        }
        add(&mut entry, file, scanned, round.now_ms / HOUR_MS);
        if group.ledger.files.get(&file.key) != Some(&entry) {
            let ledger = Arc::make_mut(&mut group.ledger);
            ledger.files.insert(file.key.clone(), entry);
            group.changed = true;
        }
    }

    /// Prunes and saves the ledger of `group` when it changed or an earlier save failed.
    fn keep(&self, group: &mut Group, round: &mut Round) {
        if group.kept {
            return;
        }
        group.kept = true;
        if !group.changed && !locked(&self.held).unsaved.contains(&group.key) {
            return;
        }
        Arc::make_mut(&mut group.ledger).prune(round.now_ms / HOUR_MS);
        {
            let mut held = locked(&self.held);
            held.ledgers
                .insert(group.key.clone(), Arc::clone(&group.ledger));
            held.unsaved.insert(group.key.clone());
        }
        if self.ledgers.save(&group.key, &group.ledger).is_ok() {
            locked(&self.held).unsaved.remove(&group.key);
        } else {
            self.warn_once(round, "save");
        }
    }

    fn warn_once(&self, round: &mut Round, why: &'static str) {
        if round.logged.insert(why) {
            self.warn(why);
        }
    }

    fn warn(&self, why: &'static str) {
        if let Some(log) = self.log.get() {
            log.write(LogEvent::UsageFailed { why });
        }
    }
}

/// Puts what `scanned` gave of `file` into its `entry`, the hours too far ahead left out.
fn add(entry: &mut FileUsage, file: &UsageFile, scanned: Scanned, now_hour: u64) {
    entry.size = file.size;
    entry.mtime_ms = file.mtime_ms;
    entry.offset = scanned.offset;
    entry.last = scanned.last;
    for one in scanned.entries {
        if not_ahead(one.hour, now_hour) {
            let sum = entry.hours.entry((one.hour, one.model)).or_default();
            sum.add(one.tokens);
        }
    }
}

/// Every change under these locks is whole, so a poisoned one is as good as any other.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
