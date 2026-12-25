//! [`Refused`]: why nothing went to an agent's terminal.

use nika_kernel::error::ConflictReason;

/// Why a key, a text or a lock was refused. It holds no screen and no typed text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The state refuses it.
    Why(ConflictReason),
    /// Too many requests in a second.
    Rate,
    /// The screen cannot be read, the program does not read its input, or the stroke is not one
    /// nika sends.
    Unavailable,
}
