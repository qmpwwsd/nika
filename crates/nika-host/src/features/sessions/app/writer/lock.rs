//! One lock and one interrupt slot for each writer. Both are free again when their guard drops,
//! also in a panic.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use nika_kernel::error::ConflictReason;

use crate::shared::clock::Clock;

/// How often one who waits looks at the clock and at the terminal's end.
const LOOK: Duration = Duration::from_millis(5);

/// How long [`hold`](super::GuardedWriter::hold) waits for the lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    /// Not at all.
    No,
    /// This long on the writer's clock.
    UpTo(Duration),
}

/// The two states. Their mutexes are held for a look or a change only.
#[derive(Debug, Default)]
pub(super) struct Locks {
    held: Mutex<bool>,
    freed: Condvar,
    interrupting: Mutex<bool>,
}

/// The lock, until it drops.
#[derive(Debug)]
pub(super) struct Lock<'a>(&'a Locks);

/// The interrupt slot, until it drops.
#[derive(Debug)]
pub(super) struct Slot<'a>(&'a Locks);

/// The state of `mutex`: a `bool` is whole after any panic.
fn state(mutex: &Mutex<bool>) -> MutexGuard<'_, bool> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Locks {
    /// Takes the lock.
    ///
    /// # Errors
    ///
    /// `ended` once `ended` says so, `busy-switching` when the lock is not free within `wait`.
    pub(super) fn take(
        &self,
        wait: Wait,
        clock: &dyn Clock,
        ended: impl Fn() -> bool,
    ) -> Result<Lock<'_>, ConflictReason> {
        let limit = match wait {
            Wait::No => Duration::ZERO,
            Wait::UpTo(limit) => limit,
        };
        let since = clock.now();
        let mut held = state(&self.held);
        loop {
            if ended() {
                return Err(ConflictReason::Ended);
            }
            if !*held {
                *held = true;
                return Ok(Lock(self));
            }
            if clock.now().saturating_duration_since(since) >= limit {
                return Err(ConflictReason::BusySwitching);
            }
            let waited = self.freed.wait_timeout(held, LOOK);
            held = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Takes the interrupt slot; `None` while it is taken.
    pub(super) fn interrupt(&self) -> Option<Slot<'_>> {
        let mut interrupting = state(&self.interrupting);
        if *interrupting {
            return None;
        }
        *interrupting = true;
        Some(Slot(self))
    }

    /// Whether an interrupt runs.
    pub(super) fn interrupting(&self) -> bool {
        *state(&self.interrupting)
    }
}

impl Drop for Lock<'_> {
    fn drop(&mut self) {
        *state(&self.0.held) = false;
        self.0.freed.notify_all();
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *state(&self.0.interrupting) = false;
    }
}
