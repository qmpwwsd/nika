//! [`Terminals`]: the terminals of the agents, by id, inside [`Sessions`]. Its lock is its own:
//! it is never held with the lock of the agent table, and no terminal is asked under it.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use nika_kernel::ids::AgentId;

use super::Terminal;
use super::state::locked;
use crate::features::sessions::app::Sessions;
use crate::features::sessions::app::writer::GuardedWriter;
use crate::shared::clock::Clock;

/// How often the wait for an exit looks.
const EXIT_LOOK: Duration = Duration::from_millis(5);

/// The terminals of the agents, by id, each with its one writer.
#[derive(Default)]
pub(crate) struct Terminals {
    by_id: Mutex<HashMap<AgentId, Arc<GuardedWriter>>>,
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
        self.writer(id).map(|writer| Arc::clone(writer.terminal()))
    }

    /// The writer of the agent `id`.
    pub(crate) fn writer(&self, id: &AgentId) -> Option<Arc<GuardedWriter>> {
        locked(&self.terminals.by_id).get(id).cloned()
    }

    /// Waits until the process of the agent `id` has ended, `limit` at most on the writer's
    /// clock; whether it has. The process's exit counts, never the screen.
    pub(crate) fn wait_end(&self, id: &AgentId, limit: Duration) -> bool {
        // The writer goes with the agent, so it is taken before the wait.
        let Some(writer) = self.writer(id) else {
            return !self.is_live(id);
        };
        let since = writer.now();
        while self.is_live(id) {
            if writer.now().saturating_duration_since(since) >= limit {
                return false;
            }
            thread::sleep(EXIT_LOOK);
        }
        true
    }

    /// Whether the table has an agent `id`, live or ended.
    pub(crate) fn is_known(&self, id: &AgentId) -> bool {
        self.slots().iter().any(|slot| slot.record.id == *id)
    }

    /// Files the terminal of the agent `id`.
    pub(crate) fn add_terminal(&self, id: AgentId, terminal: Arc<Terminal>, clock: Arc<dyn Clock>) {
        let writer = Arc::new(GuardedWriter::new(terminal, clock));
        let replaced = locked(&self.terminals.by_id).insert(id, writer);
        drop(replaced);
    }

    /// Lets go of the terminal of the agent `id`; whoever holds it still keeps it.
    pub(crate) fn drop_terminal(&self, id: &AgentId) {
        let removed = locked(&self.terminals.by_id).remove(id);
        drop(removed);
    }
}
