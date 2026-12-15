//! The exit codes of `nika`.

/// The command did what it was asked.
pub(crate) const OK: u8 = 0;

/// The command could not do it.
pub(crate) const RUNTIME: u8 = 1;

/// The command line asked for something that is not there.
pub(crate) const USAGE: u8 = 2;
