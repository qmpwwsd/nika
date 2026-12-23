//! What a test sees of the files a reader opens.

use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

/// What a test does to the file right after it is opened, once.
#[derive(Default)]
pub(super) struct Hook(pub(super) Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl fmt::Debug for Hook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Hook")
    }
}

/// Counts of one reader.
#[derive(Debug, Default)]
pub(super) struct Probe {
    pub(super) after_open: Hook,
    /// Files opened.
    pub(super) opens: AtomicUsize,
    /// Bytes read.
    pub(super) bytes: AtomicUsize,
    /// Long lines read, not the pages found kept.
    pub(super) long_reads: AtomicUsize,
    /// The most files open at once.
    pub(super) max_open: AtomicUsize,
    /// The most long lines read at once.
    pub(super) max_long: AtomicUsize,
    /// The first opens wait for each other until this many files are open; 0 for no wait.
    pub(super) meet: AtomicUsize,
    /// The files open now, and whether the meeting has happened.
    open: Mutex<(usize, bool)>,
    met: Condvar,
    long: AtomicUsize,
}

impl Probe {
    pub(super) fn opened(self: &Arc<Self>) -> Arc<Self> {
        self.opens.fetch_add(1, SeqCst);
        self.count_open();
        let hook = self
            .after_open
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(hook) = hook {
            hook();
        }
        Arc::clone(self)
    }

    fn count_open(&self) {
        let meet = self.meet.load(SeqCst);
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.0 += 1;
        self.max_open.fetch_max(open.0, SeqCst);
        if open.0 >= meet {
            open.1 = true;
            self.met.notify_all();
        }
        let _met = self
            .met
            .wait_timeout_while(open, Duration::from_secs(5), |open| !open.1)
            .unwrap_or_else(PoisonError::into_inner);
    }

    pub(super) fn closed(&self) {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).0 -= 1;
    }

    /// The files open now.
    pub(super) fn open_now(&self) -> usize {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    pub(super) fn read(&self, bytes: usize) {
        self.bytes.fetch_add(bytes, SeqCst);
    }

    /// One long line is read by `read`. A read lasts a moment, so that two at once are seen.
    pub(super) fn reading_long<T>(&self, read: impl FnOnce() -> T) -> T {
        self.long_reads.fetch_add(1, SeqCst);
        let now = self.long.fetch_add(1, SeqCst) + 1;
        self.max_long.fetch_max(now, SeqCst);
        if self.meet.load(SeqCst) > 0 {
            std::thread::sleep(Duration::from_millis(20));
        }
        let done = read();
        self.long.fetch_sub(1, SeqCst);
        done
    }
}
