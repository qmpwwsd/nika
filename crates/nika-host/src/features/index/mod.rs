//! The `index` feature: the sessions on this machine and the project each one belongs to.

mod app;
mod domain;
mod infra;
#[cfg(test)]
mod tests;

pub(crate) use app::{Found, Index, IndexPorts};
pub(crate) use domain::removed::Removed;
pub(crate) use domain::{ReportFile, sources::TranscriptRef};
// For the tests of the read service, which is above this feature.
#[cfg(test)]
pub(crate) use domain::sources::SessionSource;
pub(crate) use infra::{
    claude::{ClaudeSource, temp_root},
    general::{NoGeneral, NoSource},
    git::OsGit,
};
// For the tests of the removed list, which is above this feature.
#[cfg(test)]
pub(crate) use app::SOURCE_TTL;
#[cfg(test)]
pub(crate) use domain::facts::{
    Live,
    builders::{live, seen},
};
// For the tests of the view service and of the ticker, which are above this feature.
#[cfg(test)]
pub(crate) use infra::fake::{FakeGeneral, FakeGit, FakeSource};
