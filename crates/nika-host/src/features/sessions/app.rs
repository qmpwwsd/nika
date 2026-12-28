//! Who a connection is, what it may ask and how often: the `identity`, `caps` and `rate` stages of
//! the pipeline, and the table of agents.
//!
//! `identity` reads the client's process once, when its connection is accepted, and at `hello`
//! fixes the connection's caller from that reading for as long as the connection lasts. `caps`
//! applies the role table of `domain::caps` to every request, and `rate` counts it for the caller.

use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard, PoisonError};

use nika_kernel::error::ConflictReason;
use nika_kernel::ids::{AgentId, AgentName, ProjectKey};
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::{AgentRow, AgentStatus};

use crate::features::sessions::domain::agent::AgentRecord;
use crate::features::sessions::domain::identity::{AgentLookup, AgentRoot};
use crate::features::sessions::domain::refused::Refused;
use crate::features::sessions::domain::runtime::{AgentRuntime, HookOutcome, RawHook};
use crate::features::sessions::domain::status::{AgentEvent, AgentState, next_state};
use crate::shared::caller::{AgentRole, Caller};

mod door;
mod owned;
mod stages;
mod start;
mod terminal;
mod viewers;
#[cfg_attr(
    not(all(test, feature = "test-fakes")),
    expect(dead_code, reason = "the rating is E5.2 T12's")
)]
mod writer;

pub(crate) use stages::{Caps, Identity, Rate};
pub(crate) use start::{StartLog, StartPorts};
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use terminal::{Terminal, Waits};
pub(crate) use viewers::{CHUNK_MAX, ClaimError, EndReason, Next, VIEWERS_MAX, Viewer, WatchError};
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use writer::tests::Rig;
pub(crate) use writer::{GuardedWriter, Hands, Held, Interrupt, OwnStroke, Wait, type_command};

/// The agents the host started, kept after they end so `status` can still list them.
///
/// The table is shared behind an `Arc` by the pipeline, the hook router and the spawner. One lock
/// guards it, and no method holds the lock while it calls out of the table.
///
/// A token finds an agent only while the agent is live and its tokens were not taken back with
/// [`revoke`](Self::revoke): an agent that ended has no token that works, whether or not anyone
/// revoked it.
pub(crate) struct Sessions {
    slots: Mutex<Vec<Slot>>,
    /// Set once no new agent is taken; see [`close_door`](Self::close_door).
    closed: AtomicBool,
    /// The agents' terminals, under a lock of their own.
    terminals: terminal::Terminals,
    #[cfg(test)]
    hook: door::DoorHook,
}

/// An agent of the table, and whether its tokens were taken back.
struct Slot {
    record: AgentRecord,
    revoked: bool,
}

impl Slot {
    /// Whether the tokens still prove the agent: it runs and they were not taken back.
    const fn trusts_tokens(&self) -> bool {
        self.record.is_live() && !self.revoked
    }
}

impl Sessions {
    /// A host that knows no agent.
    pub(crate) fn new() -> Self {
        Self {
            slots: Mutex::new(Vec::new()),
            closed: AtomicBool::new(false),
            terminals: terminal::Terminals::default(),
            #[cfg(test)]
            hook: door::DoorHook::default(),
        }
    }

    fn slots(&self) -> MutexGuard<'_, Vec<Slot>> {
        // A panic of another thread leaves the table whole: no method stops half way.
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What starting agents, hooks and the hook listener use: the start road inserts, sets the process
/// and revokes, the hook router applies the events, the hook listener looks hook tokens up and
/// the identity stage asks for the roots.
impl Sessions {
    /// Adds `record` to the table.
    ///
    /// # Errors
    ///
    /// [`Refused::Unavailable`] once the door is closed (see [`close_door`](Self::close_door)).
    /// [`ConflictReason::NameTaken`] when a live agent of the same project has the same name, and
    /// when the table knows the id already, which would be a mistake of the caller.
    pub(crate) fn insert(&self, record: AgentRecord) -> Result<(), Refused> {
        let mut slots = self.slots();
        if self.is_closed() {
            return Err(Refused::Unavailable);
        }
        let taken = slots.iter().any(|slot| {
            let known = &slot.record;
            known.id == record.id
                || (known.is_live() && known.project == record.project && known.name == record.name)
        });
        if taken {
            return Err(Refused::Why(ConflictReason::NameTaken));
        }
        #[cfg(test)]
        self.at_door(door::Step::Start);
        slots.push(Slot {
            record,
            revoked: false,
        });
        Ok(())
    }

    /// Lets `event` happen to the agent `id` at `now_ms` and gives its new state; `None` when the
    /// table does not know the agent. `hook` is Claude's name for the event, when a hook brought
    /// it (see [`next_state`]).
    pub(crate) fn apply(
        &self,
        id: &AgentId,
        event: AgentEvent,
        hook: Option<&'static str>,
        now_ms: u64,
    ) -> Option<AgentState> {
        let mut slots = self.slots();
        let record = &mut slots.iter_mut().find(|slot| slot.record.id == *id)?.record;
        record.state = next_state(&record.state, &event, hook, now_ms);
        Some(record.state.clone())
    }

    /// What a hook of the agent `id` does to the table, at `now_ms`.
    ///
    /// `runtime` says what the hook means; the event is then applied with Claude's name for it as
    /// the reason (see [`apply`](Self::apply)). The outcome is [`HookOutcome::Hold`] for a
    /// permission request of a running agent, which the caller keeps open, and
    /// [`HookOutcome::Ignored`] when nothing was applied: the runtime has no meaning for the
    /// event, the table does not know the agent, or the agent has ended or failed, so a late hook
    /// changes nothing and holds nothing.
    pub(crate) fn on_hook(
        &self,
        id: &AgentId,
        raw: &RawHook,
        runtime: &dyn AgentRuntime,
        now_ms: u64,
    ) -> HookOutcome {
        let Some(event) = runtime.map_hook(raw) else {
            return HookOutcome::Ignored;
        };
        let Some(state) = self.apply(id, event, Some(raw.event), now_ms) else {
            return HookOutcome::Ignored;
        };
        // A hook never ends an agent, so a state that is not running was not running before, and
        // `apply` left it as it was.
        if !matches!(state.status, AgentStatus::Working | AgentStatus::Waiting) {
            return HookOutcome::Ignored;
        }
        if event == AgentEvent::PermissionAsked {
            HookOutcome::Hold
        } else {
            HookOutcome::Applied
        }
    }

    /// Notes the root process of the agent `id`, once the host has started it. `false` when the
    /// table does not know the agent.
    pub(crate) fn set_process(&self, id: &AgentId, pid: u32, start: ProcStart) -> bool {
        let mut slots = self.slots();
        let Some(slot) = slots.iter_mut().find(|slot| slot.record.id == *id) else {
            return false;
        };
        slot.record.process = Some((pid, start));
        true
    }

    /// Takes back both tokens of the agent `id`: from now on neither finds an agent. The agent
    /// keeps its row and its state.
    ///
    /// Revoking is a flag on the record, not a removal: in E1 an ended or failed agent stays in
    /// the table, with its row and its (unusable) tokens, for as long as the host runs.
    pub(crate) fn revoke(&self, id: &AgentId) {
        if let Some(slot) = self.slots().iter_mut().find(|slot| slot.record.id == *id) {
            slot.revoked = true;
        }
    }

    /// Whether the tokens of the agent `id` were taken back with [`revoke`](Self::revoke). An
    /// agent that ended has no working token either way, so only this tells the order of the two.
    #[cfg(test)]
    pub(crate) fn is_revoked(&self, id: &AgentId) -> bool {
        self.slots()
            .iter()
            .any(|slot| slot.record.id == *id && slot.revoked)
    }

    /// The agent whose hook token is `token`, compared in constant time.
    pub(crate) fn by_hook_token(&self, token: &str) -> Option<AgentId> {
        self.find_by_token(|record| record.hook_token.ct_eq(token))
    }

    /// The root processes of the live agents that have one.
    pub(crate) fn roots(&self) -> Vec<AgentRoot> {
        let slots = self.slots();
        slots
            .iter()
            .filter(|slot| slot.record.is_live())
            .filter_map(|slot| {
                let (pid, start) = slot.record.process?;
                Some(AgentRoot {
                    id: slot.record.id.clone(),
                    pid,
                    start,
                })
            })
            .collect()
    }
}

impl Sessions {
    /// The id of the agent whose record `matches`, looking only at agents whose tokens still
    /// count.
    ///
    /// Every such agent is compared, also after a match, so the time does not tell which agent
    /// the token belongs to, or whether it belongs to one.
    fn find_by_token(&self, matches: impl Fn(&AgentRecord) -> bool) -> Option<AgentId> {
        let slots = self.slots();
        let mut found = None;
        for slot in slots.iter().filter(|slot| slot.trusts_tokens()) {
            if matches(&slot.record) {
                found = Some(slot.record.id.clone());
            }
        }
        found
    }

    /// The agents `caller` may see, ended and failed ones included: the user and the app see all
    /// of them, an agent only itself, and an outside agent or a hook none.
    pub(crate) fn rows(&self, caller: &Caller) -> Vec<AgentRow> {
        let slots = self.slots();
        let records = slots.iter().map(|slot| &slot.record);
        match caller {
            Caller::User | Caller::VerifiedApp => records.map(AgentRecord::row).collect(),
            Caller::Agent { id, .. } => records
                .filter(|record| record.id == *id)
                .map(AgentRecord::row)
                .collect(),
            Caller::Hook { .. } | Caller::OutsideAgent => Vec::new(),
        }
    }

    /// Whether the agent `id` still runs: it is Working or Waiting. An agent the table does not
    /// know does not.
    pub(crate) fn is_live(&self, id: &AgentId) -> bool {
        self.slots()
            .iter()
            .any(|slot| slot.record.id == *id && slot.record.is_live())
    }

    /// How many agents run: those that are Working or Waiting.
    pub(crate) fn agent_count(&self) -> u32 {
        let live = self
            .slots()
            .iter()
            .filter(|slot| slot.record.is_live())
            .count();
        u32::try_from(live).unwrap_or(u32::MAX)
    }
}

impl AgentLookup for Sessions {
    fn by_token(&self, token: &str) -> Option<AgentId> {
        self.find_by_token(|record| record.agent_token.ct_eq(token))
    }

    fn role(&self, id: AgentId) -> Option<AgentRole> {
        let slots = self.slots();
        slots
            .iter()
            .find(|slot| slot.record.id == id)
            .map(|slot| slot.record.role)
    }

    fn is_live(&self, id: &AgentId) -> bool {
        Sessions::is_live(self, id)
    }

    fn label(&self, id: AgentId) -> Option<(ProjectKey, AgentName)> {
        let slots = self.slots();
        let record = &slots.iter().find(|slot| slot.record.id == id)?.record;
        Some((record.project.clone(), record.name.clone()))
    }
}

#[cfg(test)]
mod runtime_tests;

#[cfg(test)]
mod start_tests;

#[cfg(test)]
mod table_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_a_host_that_starts_no_agent_knows_none() {
        let sessions = Sessions::new();
        assert_eq!(sessions.rows(&Caller::User), Vec::new());
        assert_eq!(sessions.agent_count(), 0);
    }
}
