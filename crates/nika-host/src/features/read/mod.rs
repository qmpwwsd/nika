//! The `read` feature: the pages of a session's history, of its subagents' and the report of a
//! spawned agent.

mod api;
mod app;
mod domain;
mod infra;
#[cfg(test)]
mod tests;

#[cfg_attr(
    not(all(test, feature = "test-fakes")),
    expect(
        unused_imports,
        reason = "Task 15 of E3.2 builds the host's table with them"
    )
)]
pub(crate) use infra::claude::ClaudeTranscripts;
#[cfg_attr(
    not(test),
    expect(
        unused_imports,
        reason = "Task 15 of E3.2 builds the host's table with them"
    )
)]
pub(crate) use {api::register, app::ReadService};
