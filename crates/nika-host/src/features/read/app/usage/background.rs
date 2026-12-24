//! The thread `nika-host-usage`, and the one turn that all refreshes share.

use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::{io, thread};

use super::{REFRESH_EVERY, UsageService, locked};

/// What the thread runs.
pub(super) type Job = Box<dyn FnOnce() + Send>;
/// Starts a thread that runs a job, or drops the job and says why.
pub(super) type Starter = Box<dyn Fn(Job) -> io::Result<()> + Send + Sync>;

/// The one refresh that may run; it gives the turn back when it is dropped, also by a panic.
pub(super) struct Turn<S: Deref<Target = UsageService>>(S);

impl<S: Deref<Target = UsageService>> Turn<S> {
    pub(super) fn claim(service: S) -> Option<Self> {
        let taken = service.running.swap(true, Ordering::AcqRel);
        (!taken).then(|| Self(service))
    }
}

impl<S: Deref<Target = UsageService>> Drop for Turn<S> {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Release);
    }
}

impl UsageService {
    /// Starts a refresh on the thread `nika-host-usage`, which ends with the process, when none
    /// runs and the last one began [`REFRESH_EVERY`] ago or more. True when it started one.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 5 of E3.3 starts the refreshes")
    )]
    pub(crate) fn refresh_soon(self: &Arc<Self>) -> bool {
        let Some(turn) = Turn::claim(Arc::clone(self)) else {
            return false;
        };
        let now = self.clock.now();
        let before = {
            let mut began = locked(&self.began);
            if began.is_some_and(|began| now.duration_since(began) < REFRESH_EVERY) {
                return false;
            }
            began.replace(now)
        };
        let job: Job = Box::new(move || {
            // The whole turn, so that it lasts as long as the refresh.
            let turn = turn;
            turn.0.run();
        });
        let started = match self.starter.get() {
            Some(start) => start(job),
            None => spawned(job),
        };
        if started.is_err() {
            *locked(&self.began) = before;
            self.warn("thread");
        }
        started.is_ok()
    }

    #[cfg(test)]
    pub(crate) fn start_with(&self, starter: Starter) {
        // The first one stays.
        let _ = self.starter.set(starter);
    }

    #[cfg(test)]
    pub(crate) fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }
}

fn spawned(job: Job) -> io::Result<()> {
    thread::Builder::new()
        .name("nika-host-usage".to_owned())
        .spawn(job)
        .map(drop)
}
