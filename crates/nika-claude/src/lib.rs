//! Everything that depends on Claude Code's formats: the files it writes (registry, transcripts,
//! history, reports and plugins), the argv and settings JSON nika starts it with, and the hooks it
//! posts.
#![forbid(unsafe_code)]

pub mod argv;
pub mod hook;
pub mod settings;
