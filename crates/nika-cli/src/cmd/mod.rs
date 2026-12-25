//! The commands of `nika`, one module each.

pub(crate) mod attach;
pub(crate) mod hook;
pub(crate) mod host;
#[cfg(feature = "test-fakes")]
pub(crate) mod host_fakes;
pub(crate) mod link;
pub(crate) mod projects;
pub(crate) mod spawn;
pub(crate) mod status;
