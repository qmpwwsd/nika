//! The requests of one agent's keys in the last second.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Requests in [`WINDOW`], at most.
const PER_WINDOW: usize = 20;

/// The window, which slides.
const WINDOW: Duration = Duration::from_secs(1);

/// When the counted requests came, the oldest first.
#[derive(Debug, Default)]
pub(super) struct Rate(Mutex<VecDeque<Instant>>);

impl Rate {
    /// Counts a request at `now`, and says whether there was room for it. One that found none is
    /// not counted.
    pub(super) fn count(&self, now: Instant) -> bool {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let old = |at: &Instant| now.saturating_duration_since(*at) >= WINDOW;
        while counted.front().is_some_and(old) {
            counted.pop_front();
        }
        if counted.len() >= PER_WINDOW {
            return false;
        }
        counted.push_back(now);
        true
    }
}
