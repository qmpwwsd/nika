//! A limit on how many tasks run at once: at most `max`, the rest wait in the order they came.
//!
//! The port of `src/limiter.js` of 0.x to threads. It starts no thread of its own: a caller's
//! thread waits, runs its task and frees the slot.

use std::num::NonZeroUsize;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// Runs at most `max` tasks at once; the callers beyond that wait in first-in, first-out order.
///
/// A task that panics frees its slot. A task must not call [`run`](TaskLimiter::run) on the same
/// limiter: with no free slot it would wait for itself.
#[derive(Debug)]
pub struct TaskLimiter {
    max: NonZeroUsize,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct State {
    /// The ticket the next caller takes.
    next_ticket: u64,
    /// The ticket of the oldest caller not yet admitted.
    serving: u64,
    running: usize,
    waiting: usize,
}

/// One running task; dropping it frees the slot, also while the task unwinds.
struct Slot<'a>(&'a TaskLimiter);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.lock().running -= 1;
        self.0.changed.notify_all();
    }
}

impl TaskLimiter {
    /// A limiter for `max` tasks at once.
    #[must_use]
    pub fn new(max: NonZeroUsize) -> Self {
        Self {
            max,
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    /// Waits for this caller's turn and a free slot, runs `task` on this thread and returns its
    /// value.
    pub fn run<T>(&self, task: impl FnOnce() -> T) -> T {
        let _slot = self.take_slot();
        task()
    }

    /// How many tasks run now.
    #[must_use]
    pub fn running(&self) -> usize {
        self.lock().running
    }

    /// How many callers wait for a slot now.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.lock().waiting
    }

    /// The state. No task runs under this lock, and every change of it is whole, so the state of
    /// a poisoned lock is as good as any other.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take_slot(&self) -> Slot<'_> {
        let mut state = self.lock();
        let ticket = state.next_ticket;
        state.next_ticket += 1;
        state.waiting += 1;
        let mut state = self
            .changed
            .wait_while(state, |s| {
                ticket != s.serving || s.running >= self.max.get()
            })
            .unwrap_or_else(PoisonError::into_inner);
        state.serving += 1;
        state.waiting -= 1;
        state.running += 1;
        drop(state);
        // The next ticket may have a free slot too.
        self.changed.notify_all();
        Slot(self)
    }
}
