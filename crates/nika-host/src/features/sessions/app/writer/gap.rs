//! The gap after an Escape. It begins when the Escape has left the input queue, not when it was
//! queued: a program reads an Escape and a key that arrive together as one other key.

use std::fmt;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::shared::clock::Clock;

/// How long after an Escape the next stroke waits.
const ESCAPE_GAP: Duration = Duration::from_millis(40);

/// When one Escape was written to the program, on the writer's clock.
pub(in crate::features::sessions::app) struct Stamp {
    clock: Arc<dyn Clock>,
    at: OnceLock<Instant>,
}

impl fmt::Debug for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stamp")
            .field("at", &self.at.get())
            .finish_non_exhaustive()
    }
}

/// How far an Escape's gap is.
pub(super) enum Gap {
    /// The Escape still waits to be written.
    Unwritten,
    /// This much of the gap is left.
    Left(Duration),
}

impl Stamp {
    pub(super) fn new(clock: Arc<dyn Clock>) -> Arc<Self> {
        Arc::new(Self {
            clock,
            at: OnceLock::new(),
        })
    }

    /// The Escape has left the queue: written, or dropped with a queue the program does not read.
    pub(in crate::features::sessions::app) fn written(&self) {
        // The first time is the one.
        let _ = self.at.set(self.clock.now());
    }

    /// What stands in the way of the next stroke at `now`; `None` once the gap is over.
    pub(super) fn gap(&self, now: Instant) -> Option<Gap> {
        match self.at.get() {
            None => Some(Gap::Unwritten),
            Some(&at) => super::left_of(Some(at), now, ESCAPE_GAP).map(Gap::Left),
        }
    }
}
