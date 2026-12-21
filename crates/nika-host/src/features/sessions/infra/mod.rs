//! The adapters of the `sessions` feature: what it learns from the OS, and the test fake of it.

#[allow(
    dead_code,
    reason = "Task 6 of E1.4 starts agents through the runtime; until then only the tests use it"
)]
pub(crate) mod claude;
pub(crate) mod peer;

#[cfg(test)]
pub(crate) mod fake;
