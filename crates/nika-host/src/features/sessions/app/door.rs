//! The door through which a new agent enters the table, which `shutdown` closes.
//!
//! A start and the closing take the same lock, the table's, so a start that passed the door is
//! in the count the closing gives and a start that comes later is refused.

use std::sync::atomic::Ordering;

use super::Sessions;

/// Which of the two passes of the door a test's hook is in.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// A start has passed the door and is not in the table yet.
    Start,
    /// The live agents are counted and the door is not closed yet.
    Close,
}

/// What a test runs at a [`Step`], with the table's lock held.
#[cfg(test)]
pub(super) type DoorHook = std::sync::Mutex<Option<Box<dyn FnMut(Step) + Send>>>;

impl Sessions {
    /// Counts the live agents and, when `end_agents` is set or none lives, takes no new agent
    /// from then on. A shutdown that is refused leaves the door open.
    pub(crate) fn close_door(&self, end_agents: bool) -> u32 {
        let slots = self.slots();
        let live = slots.iter().filter(|slot| slot.record.is_live()).count();
        let count = u32::try_from(live).unwrap_or(u32::MAX);
        #[cfg(test)]
        self.at_door(Step::Close);
        if end_agents || count == 0 {
            // Written and read only under the table's lock, which orders them.
            self.closed.store(true, Ordering::Relaxed);
        }
        drop(slots);
        count
    }

    /// Whether the door is closed. The caller holds the table's lock.
    pub(super) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(super) fn at_door(&self, step: Step) {
        let mut hook = self
            .hook
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(hook) = hook.as_mut() {
            hook(step);
        }
    }
}

#[cfg(test)]
mod tests;
