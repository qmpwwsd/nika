//! The count of the calls a transport has handed to the router and not yet answered. The host's
//! exit waits for it to fall to none.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// The calls that wait for an answer to be written, counted: from the moment a call is handed over
/// to the moment its answer is written or its sink is dropped.
#[derive(Default)]
pub(crate) struct Live {
    count: Mutex<usize>,
    none: Condvar,
}

impl Live {
    fn count(&self) -> MutexGuard<'_, usize> {
        self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts one call until the guard is dropped.
    pub(crate) fn enter(self: &Arc<Self>) -> LiveGuard {
        *self.count() += 1;
        LiveGuard(Arc::clone(self))
    }

    /// Waits until no call is counted or `limit` has passed. `true` when none is.
    pub(crate) fn wait_none(&self, limit: Duration) -> bool {
        let count = self.count();
        let (count, _) = self
            .none
            .wait_timeout_while(count, limit, |waiting| *waiting > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *count == 0
    }
}

/// One call counted in [`Live`].
pub(crate) struct LiveGuard(Arc<Live>);

impl Drop for LiveGuard {
    fn drop(&mut self) {
        let mut count = self.0.count();
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.0.none.notify_all();
        }
    }
}
