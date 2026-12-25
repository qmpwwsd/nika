//! The pure rules of the `sessions` feature: no I/O, no clock and nothing of the OS.

pub(crate) mod agent;
pub(crate) mod caps;
pub(crate) mod identity;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "parts of the press table are E5.1 T9's")
)]
pub(crate) mod press;
pub(crate) mod reading;
pub(crate) mod refused;
pub(crate) mod runtime;
pub(crate) mod start;
pub(crate) mod status;
pub(crate) mod terminal;
