//! Who holds which of the host's connection slots (S7), and what a new connection gets.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nika_kernel::ids::AgentId;

use crate::shared::server::ServerLimits;

/// How the slots of the host are held at the moment.
#[derive(Default)]
struct Held {
    /// The app's slots that are taken.
    reserved: u32,
    /// The other slots that are taken.
    ordinary: u32,
    /// Threads that are telling a client that it gets no slot.
    refusing: u32,
    /// How many connections each count has: an agent's, its hooks' among them, or the one of all
    /// clients whose tree could not be read.
    counted: HashMap<Counted, u32>,
    /// The counts that a thread is turning a connection away from.
    turned_away: HashSet<Counted>,
}

/// Whose count a connection is part of, besides the slot it holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Counted {
    /// The agent in whose process tree the client is.
    Agent(AgentId),
    /// Every client whose process tree could not be read, all together: an agent cannot leave
    /// its count by making its own tree unreadable.
    Unresolved,
}

/// Counts who holds what, and says what a new connection gets.
pub(super) struct Slots {
    pub(super) limits: ServerLimits,
    held: Mutex<Held>,
}

/// What a new connection gets.
pub(super) enum Admission {
    /// It is served, and holds the slot while it is open.
    Serve(Slot),
    /// There is no slot for it: it is told so, by a thread that holds `slot` meanwhile.
    Refuse { slot: Slot, running: u32, max: u32 },
    /// There is no thread for it: it is closed unread.
    Full,
}

/// Which count a [`Slot`] is part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Reserved,
    Ordinary,
    Refusing,
}

/// One connection's place, given back when it is dropped.
pub(super) struct Slot {
    slots: Arc<Slots>,
    kind: Kind,
}

/// One connection's place in its [`Counted`] count, given back when it is dropped.
pub(super) struct CountedSlot {
    slots: Arc<Slots>,
    counted: Counted,
}

/// The one thread that is turning a connection of a count away, until it is dropped.
pub(super) struct Turnaway {
    slots: Arc<Slots>,
    counted: Counted,
}

impl Slots {
    pub(super) fn new(limits: ServerLimits) -> Arc<Self> {
        Arc::new(Self {
            limits,
            held: Mutex::new(Held::default()),
        })
    }

    /// The place of a new connection. `is_app` is asked on every accept that is not already full,
    /// that is, unless every thread is taken and the app's slots are held too: then the client is
    /// closed unread, whoever it is.
    ///
    /// The app takes one of its own slots first, also when threads that refuse others have filled
    /// the limit, and an ordinary one when both are taken. Anyone else takes an ordinary one.
    /// With none left the client is refused, and telling it that takes a thread of its own.
    pub(super) fn admit(self: &Arc<Self>, is_app: impl FnOnce() -> bool) -> Admission {
        // Read the client's program outside the lock. It is read on every accept that is not
        // already full: only a host with every thread and the app's slots taken closes the client
        // without reading it.
        {
            let held = self.lock();
            if self.busy(&held) && held.reserved >= self.limits.app_reserved {
                return Admission::Full;
            }
        }
        let app = is_app();
        let mut held = self.lock();
        let ordinary_max = self
            .limits
            .max_threads
            .saturating_sub(self.limits.app_reserved);
        let kind = if app && held.reserved < self.limits.app_reserved {
            Kind::Reserved
        } else if self.busy(&held) {
            return Admission::Full;
        } else if held.ordinary < ordinary_max {
            Kind::Ordinary
        } else {
            Kind::Refusing
        };
        *held.count(kind) += 1;
        let slot = Slot {
            slots: Arc::clone(self),
            kind,
        };
        if kind == Kind::Refusing {
            let running = held.ordinary;
            Admission::Refuse {
                slot,
                running,
                max: ordinary_max,
            }
        } else {
            Admission::Serve(slot)
        }
    }

    /// Whether every thread is taken.
    fn busy(&self, held: &Held) -> bool {
        held.reserved + held.ordinary + held.refusing >= self.limits.max_threads
    }

    /// A place for one more connection in the count of `counted`; `None` when it has as many as
    /// one agent may.
    pub(super) fn claim_counted(self: &Arc<Self>, counted: &Counted) -> Option<CountedSlot> {
        let mut held = self.lock();
        let count = held.counted.get(counted).copied().unwrap_or(0);
        if count >= self.limits.per_agent {
            return None;
        }
        held.counted.insert(counted.clone(), count + 1);
        Some(CountedSlot {
            slots: Arc::clone(self),
            counted: counted.clone(),
        })
    }

    /// The right to turn a connection of `counted` away with an answer; `None` while another of
    /// its connections is being answered, and then this one is closed unread. A count therefore
    /// never holds more than one refusing thread.
    pub(super) fn claim_turnaway(self: &Arc<Self>, counted: &Counted) -> Option<Turnaway> {
        let free = self.lock().turned_away.insert(counted.clone());
        free.then(|| Turnaway {
            slots: Arc::clone(self),
            counted: counted.clone(),
        })
    }

    /// The counts. A thread that panicked while it held them leaves them as they were.
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Held {
    /// The count that a slot of `kind` is part of.
    fn count(&mut self, kind: Kind) -> &mut u32 {
        match kind {
            Kind::Reserved => &mut self.reserved,
            Kind::Ordinary => &mut self.ordinary,
            Kind::Refusing => &mut self.refusing,
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut held = self.slots.lock();
        let count = held.count(self.kind);
        *count = count.saturating_sub(1);
    }
}

impl Drop for CountedSlot {
    fn drop(&mut self) {
        let mut held = self.slots.lock();
        if let Some(count) = held.counted.get_mut(&self.counted) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                held.counted.remove(&self.counted);
            }
        }
    }
}

impl Drop for Turnaway {
    fn drop(&mut self) {
        self.slots.lock().turned_away.remove(&self.counted);
    }
}

#[cfg(test)]
mod tests;
