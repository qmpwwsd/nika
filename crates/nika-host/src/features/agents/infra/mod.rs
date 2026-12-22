//! The adapters of the `agents` feature: what it learns from the OS and what it makes on disk.

pub(crate) mod env;
pub(crate) mod projects;

#[cfg(feature = "test-fakes")]
pub(crate) mod fakes;
#[cfg(any(test, not(feature = "test-fakes")))]
pub(crate) mod none;
