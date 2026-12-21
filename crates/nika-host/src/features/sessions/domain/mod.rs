//! The pure rules of the `sessions` feature: no I/O, no clock and nothing of the OS.

pub(crate) mod agent;
pub(crate) mod caps;
pub(crate) mod identity;
#[allow(
    dead_code,
    reason = "Tasks 6 and 7 of E1.4 build the specs and feed the hooks; until then only the tests and the adapter use them"
)]
pub(crate) mod runtime;
pub(crate) mod status;
