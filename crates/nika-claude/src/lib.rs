//! Everything that depends on Claude Code's formats: the files it writes (registry, transcripts,
//! history, reports and plugins), the argv and settings JSON nika starts it with, and the hooks it
//! posts.
#![forbid(unsafe_code)]

pub mod argv;
pub mod dates;
pub mod dirs;
pub mod history;
pub mod hook;
pub mod liveness;
pub mod picture;
pub mod registry;
pub mod reports;
pub mod settings;
pub mod subagents;
#[cfg(any(test, feature = "test-fakes"))]
pub mod testing;
pub mod transcript;
