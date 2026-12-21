//! The features of the host. A feature uses only the ones before it in the architecture table,
//! and only through their facades.

pub(crate) mod agents;
#[allow(
    dead_code,
    unused_imports,
    reason = "wired into compose by Task 8; until then nothing outside the feature uses it or its facade"
)]
pub(crate) mod hooks;
pub(crate) mod host;
pub(crate) mod sessions;
