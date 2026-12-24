//! Changes the size of a child's terminal.

use std::fmt;
use std::io;
use std::sync::{Mutex, PoisonError, Weak};

use portable_pty::MasterPty;

use super::PtySize;

/// The terminal itself, as the child holds it.
pub(super) type Master = Mutex<Box<dyn MasterPty + Send>>;

/// Changes the size of a terminal. Between calls it holds nothing open, and after the child is
/// dropped every call fails.
///
/// During a call it keeps the terminal open. A child dropped then leaves the closing of the
/// terminal to that call, which on Windows can then wait. So a caller holds no shared lock while
/// it calls [`PtyResizer::resize`].
#[derive(Clone)]
pub struct PtyResizer(Weak<Master>);

impl fmt::Debug for PtyResizer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PtyResizer").finish_non_exhaustive()
    }
}

impl PtyResizer {
    pub(super) const fn new(master: Weak<Master>) -> Self {
        Self(master)
    }

    /// Gives the terminal the size `size`, which the program in it is told.
    ///
    /// # Errors
    ///
    /// `NotFound` once the child is dropped; else what the OS says.
    pub fn resize(&self, size: PtySize) -> io::Result<()> {
        let Some(master) = self.0.upgrade() else {
            return Err(io::ErrorKind::NotFound.into());
        };
        master
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .resize(portable_pty::PtySize {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| io::Error::other(error.to_string()))
    }
}
