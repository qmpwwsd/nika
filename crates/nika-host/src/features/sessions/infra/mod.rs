//! The adapters of the `sessions` feature: what it learns from the OS, the secrets and the
//! terminal it starts programs in, and the test fake of the OS.

pub(crate) mod claude;
pub(crate) mod minter;
pub(crate) mod peer;
pub(crate) mod pty;

#[cfg(test)]
pub(crate) mod fake;
