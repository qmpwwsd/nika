//! The adapters of the `sessions` feature: what it learns from the OS, the secrets and the
//! terminal it starts programs in, and the test fake of the OS.

pub(crate) mod claude;
pub(crate) mod minter;
pub(crate) mod peer;
pub(crate) mod pty;
pub(crate) mod screen;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) mod screen_contract;
