//! The clock the rate limit reads, so a test can move time by hand.

use std::time::Instant;
#[cfg(test)]
use std::{
    sync::{Mutex, PoisonError},
    time::Duration,
};

/// Tells the time.
pub(crate) trait Clock: Send + Sync {
    /// The moment it is now. It never goes back.
    fn now(&self) -> Instant;
}

/// The machine's monotonic clock.
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// A clock for tests: it stands still until [`advance`](Self::advance) moves it.
#[cfg(test)]
pub(crate) struct FakeClock {
    start: Instant,
    ahead: Mutex<Duration>,
}

#[cfg(test)]
impl FakeClock {
    /// A clock that stands at the moment it is made.
    pub(crate) fn new() -> Self {
        Self {
            start: Instant::now(),
            ahead: Mutex::new(Duration::ZERO),
        }
    }

    /// Moves the clock forward by `by`.
    pub(crate) fn advance(&self, by: Duration) {
        *self.ahead.lock().unwrap_or_else(PoisonError::into_inner) += by;
    }
}

#[cfg(test)]
impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.start + *self.ahead.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
