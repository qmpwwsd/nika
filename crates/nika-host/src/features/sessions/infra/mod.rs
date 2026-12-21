//! The adapters of the `sessions` feature: what it learns from the OS, and the test fake of it.

pub(crate) mod claude;
pub(crate) mod peer;

#[cfg(test)]
pub(crate) mod fake;
