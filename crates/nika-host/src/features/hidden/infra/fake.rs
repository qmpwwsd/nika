//! The file of the removed list in memory, for tests only.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use nika_kernel::error::{ErrorBody, ErrorCode};

use crate::features::hidden::domain::HiddenFile;
use crate::shared::pipeline::refusal;

#[derive(Default)]
pub(crate) struct FakeHiddenFile {
    bytes: Mutex<Option<Vec<u8>>>,
    /// The writes that were kept.
    pub(crate) writes: AtomicU32,
    /// The next write is refused.
    pub(crate) fail_next: AtomicBool,
}

impl HiddenFile for FakeHiddenFile {
    fn load(&self) -> Option<Vec<u8>> {
        self.bytes.lock().unwrap().clone()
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
