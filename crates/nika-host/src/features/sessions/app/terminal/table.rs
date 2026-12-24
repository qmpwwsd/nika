//! [`Terminals`]: the terminals of the agents, by id, inside [`Sessions`]. Its lock is its own:
//! it is never held with the lock of the agent table, and no terminal is asked under it.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use nika_kernel::ids::AgentId;

use super::Terminal;
use super::state::locked;
use crate::features::sessions::app::Sessions;

/// The terminals of the agents, by id.
#[derive(Default)]
pub(crate) struct Terminals {
    by_id: Mutex<HashMap<AgentId, Arc<Terminal>>>,
}

impl fmt::Debug for Terminals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = locked(&self.by_id).len();
        f.debug_struct("Terminals").field("count", &count).finish()
    }
}

impl Sessions {
    /// The terminal of the agent `id`.
    pub(crate) fn terminal(&self, id: &AgentId) -> Option<Arc<Terminal>> {
        locked(&self.terminals.by_id).get(id).cloned()
    }

    /// Whether the table has an agent `id`, live or ended.
    pub(crate) fn is_known(&self, id: &AgentId) -> bool {
        self.slots().iter().any(|slot| slot.record.id == *id)
    }

    /// Files the terminal of the agent `id`.
    pub(crate) fn add_terminal(&self, id: AgentId, terminal: Arc<Terminal>) {
        let replaced = locked(&self.terminals.by_id).insert(id, terminal);
        drop(replaced);
    }

    /// Lets go of the terminal of the agent `id`; whoever holds it still keeps it.
    pub(crate) fn drop_terminal(&self, id: &AgentId) {
        let removed = locked(&self.terminals.by_id).remove(id);
        drop(removed);
    }
}
