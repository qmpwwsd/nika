//! When nika typed `/exit` into an agent, which Force end needs to know (D-58), and the writer's
//! clock for the waits around it.

use std::sync::PoisonError;
use std::time::Instant;

use super::GuardedWriter;

impl GuardedWriter {
    /// The time on the writer's clock.
    pub(crate) fn now(&self) -> Instant {
        self.clock.now()
    }

    /// Keeps that Enter has just sent `/exit`.
    pub(crate) fn exit_typed(&self) {
        let at = self.now();
        *self.exit_at.lock().unwrap_or_else(PoisonError::into_inner) = Some(at);
    }

    /// When nika last sent `/exit` to this agent.
    pub(crate) fn exit_typed_at(&self) -> Option<Instant> {
        *self.exit_at.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
