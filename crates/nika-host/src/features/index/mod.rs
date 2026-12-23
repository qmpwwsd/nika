//! The `index` feature: the sessions on this machine and the project each one belongs to.

mod app;
mod domain;
mod infra;
#[cfg(test)]
mod tests;

// The tests here reach past the facade, so it is unused in every build until Task 10.
#[expect(unused_imports, reason = "Task 10 of E3.1 builds the index")]
pub(crate) use app::{Index, IndexPorts};
#[expect(unused_imports, reason = "Task 10 of E3.1 builds the index")]
pub(crate) use infra::{
    claude::{ClaudeSource, temp_root},
    general::NoGeneral,
    git::OsGit,
};
