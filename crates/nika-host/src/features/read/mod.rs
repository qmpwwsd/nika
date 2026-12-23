//! The `read` feature: the pages of a session's history, of its subagents' and the report of a
//! spawned agent.

mod api;
mod app;
mod domain;
mod infra;
#[cfg(test)]
mod tests;

pub(crate) use {api::register, app::ReadService, infra::claude::ClaudeTranscripts};
