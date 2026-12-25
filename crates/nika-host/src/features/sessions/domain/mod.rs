//! The pure rules of the `sessions` feature: no I/O, no clock and nothing of the OS.

pub(crate) mod agent;
pub(crate) mod caps;
pub(crate) mod identity;
pub(crate) mod reading;
pub(crate) mod runtime;
pub(crate) mod start;
pub(crate) mod status;
pub(crate) mod terminal;
