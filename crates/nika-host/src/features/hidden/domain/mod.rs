//! The list of what the user removed: its file form and its rules, and the port to the file.

pub(crate) mod store;

use nika_kernel::error::ErrorBody;

/// The file the list is kept in.
pub(crate) trait HiddenFile: Send + Sync {
    /// The bytes of the file, `None` when there is none. A file that is there and cannot be read
    /// safely gives no bytes at all (`Some` of an empty vector), so that it is warned about.
    fn load(&self) -> Option<Vec<u8>>;

    /// Replaces the file with `bytes`.
    ///
    /// # Errors
    ///
    /// The refusal the app is answered with when the file is not written.
    fn save(&self, bytes: &[u8]) -> Result<(), ErrorBody>;
}
