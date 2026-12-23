//! The file of the removed list in memory, for tests only.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use nika_kernel::error::{ErrorBody, ErrorCode};

use crate::features::hidden::domain::{HiddenFile, Unread};
use crate::shared::pipeline::refusal;

/// How long a load waits for a second one. Every run of a test that waits takes this long once,
/// when the writes are one at a time and no second load can come.
const MEET: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(crate) struct FakeHiddenFile {
    bytes: Mutex<Option<Vec<u8>>>,
    /// The writes that were kept.
    pub(crate) writes: AtomicU32,
    /// The next write is refused.
    pub(crate) fail_next: AtomicBool,
    /// The next load cannot read the file.
    pub(crate) fail_load: AtomicBool,
    /// A load waits until a second one has read too, for [`MEET`] at most.
    pub(crate) meet: AtomicBool,
    loaded: Mutex<u32>,
    second: Condvar,
}

impl HiddenFile for FakeHiddenFile {
    fn load(&self) -> Result<Option<Vec<u8>>, Unread> {
        if self.fail_load.swap(false, Ordering::SeqCst) {
            return Err(Unread);
        }
        let bytes = self.bytes.lock().unwrap().clone();
        if self.meet.load(Ordering::SeqCst) {
            let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
            *loaded += 1;
            self.second.notify_all();
            let _ = (self.second).wait_timeout_while(loaded, MEET, |loaded| *loaded < 2);
        }
        Ok(bytes)
    }

    fn save(&self, bytes: &[u8]) -> Result<(), ErrorBody> {
        if self.fail_next.swap(false, Ordering::SeqCst) {
            return Err(refusal(ErrorCode::Internal));
        }
        *self.bytes.lock().unwrap() = Some(bytes.to_vec());
        self.writes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
