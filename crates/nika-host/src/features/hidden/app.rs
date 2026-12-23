//! The service over the removed list.
//!
//! Two locks, neither held while another service is called. `writes` makes one write of the list
//! at a time: it is held across the read, the change and the save of the file. The running agents
//! are asked for before it. `warned` guards the set of causes already logged and is held only to
//! add to it. A write that finds something ignored takes `warned` and then the log's own lock
//! below `writes`; nothing takes them the other way round.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use nika_kernel::error::ErrorBody;
use nika_kernel::ids::SessionId;
use nika_kernel::proto::AgentStatus;

use crate::features::hidden::domain::HiddenFile;
use crate::features::hidden::domain::store::{Target, add, drop_one, encode, parse, prune};
use crate::features::index::{Index, Removed};
use crate::features::projects::Projects;
use crate::features::sessions::Sessions;
use crate::shared::clock::Clock;
use crate::shared::log::{HostLog, LogEvent};

/// The sessions and folders the user removed from the list.
pub(crate) struct HiddenService {
    file: Arc<dyn HiddenFile>,
    #[expect(dead_code, reason = "Task 14 of E3.2 asks who a session is with it")]
    index: Arc<Index>,
    sessions: Arc<Sessions>,
    #[expect(
        dead_code,
        reason = "Task 14 of E3.2 asks which folders are projects with it"
    )]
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
        sessions: Arc<Sessions>,
        projects: Arc<Projects>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            file,
            index,
            sessions,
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

    /// What is removed now: the entries past their age or the cap do not count.
    pub(crate) fn removed(&self) -> Removed {
        let now = self.clock.unix_ms();
        let mut removed = self.read(now);
        prune(&mut removed, &BTreeSet::new(), now);
        removed
    }

    /// Removes `target` from the list; the number of entries this write dropped.
    ///
    /// # Errors
    ///
    /// The refusal of the save; the list is as it was.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 14 of E3.2 answers `hidden.add` with it")
    )]
    pub(crate) fn remove(&self, target: Target) -> Result<u32, ErrorBody> {
        let live = self.live();
        let _writes = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.clock.unix_ms();
        let mut removed = self.read(now);
        add(&mut removed, target, now);
        let dropped = prune(&mut removed, &live, now);
        self.file.save(&encode(&removed))?;
        Ok(dropped)
    }

    /// Shows `target` again. A target that is not removed writes nothing.
    ///
    /// # Errors
    ///
    /// The refusal of the save; the list is as it was.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 14 of E3.2 answers `hidden.remove` with it")
    )]
    pub(crate) fn show(&self, target: &Target) -> Result<(), ErrorBody> {
        let live = self.live();
        let _writes = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.clock.unix_ms();
        let mut removed = self.read(now);
        if !drop_one(&mut removed, target) {
            return Ok(());
        }
        prune(&mut removed, &live, now);
        self.file.save(&encode(&removed))
    }

    /// The sessions of the agents of nika's that run.
    fn live(&self) -> BTreeSet<SessionId> {
        let running = |status| matches!(status, AgentStatus::Working | AgentStatus::Waiting);
        (self.sessions.owned().into_iter())
            .filter(|agent| running(agent.row.status))
            .map(|agent| agent.session)
            .collect()
    }

    /// The well-formed entries of the file.
    fn read(&self, now_ms: u64) -> Removed {
        let Some(bytes) = self.file.load() else {
            return Removed::default();
        };
        let (removed, ignored) = parse(&bytes, now_ms);
        if let Some(why) = ignored {
            self.warn(why);
        }
        removed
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
