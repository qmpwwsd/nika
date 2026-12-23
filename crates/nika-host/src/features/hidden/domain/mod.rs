//! The list of what the user removed: its file form and its rules, and the port to the file.

pub(crate) mod store;

use nika_kernel::error::ErrorBody;

/// The file cannot be read now. It may still hold the list, so nothing may replace it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unread;

/// The file the list is kept in.
pub(crate) trait HiddenFile: Send + Sync {
    /// The bytes of the file, `None` when there is none. A file that is there and is refused (a
    /// link, another owner, not a regular file, too large) gives no bytes at all (`Some` of an
    /// empty vector), so that it is warned about and the next write replaces it.
    ///
    /// # Errors
    ///
    /// [`Unread`] when the OS does not let the file be read.
    fn load(&self) -> Result<Option<Vec<u8>>, Unread>;

    /// Replaces the file with `bytes`.
    ///
    /// # Errors
    ///
    /// The refusal the app is answered with when the file is not written.
    fn save(&self, bytes: &[u8]) -> Result<(), ErrorBody>;
}
