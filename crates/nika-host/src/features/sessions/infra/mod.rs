//! The adapters of the `sessions` feature: what it learns from the OS, and the test fake of it.

#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "E1.3's identity stage (Task 5) asks the adapter; until then only its tests do"
    )
)]

pub(crate) mod peer;

#[cfg(any(test, feature = "test-fakes"))]
pub(crate) mod fake;
