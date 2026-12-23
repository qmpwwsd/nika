//! The `projects` feature: the project list, its ops and its part of `config.json`.

mod api;
mod app;
mod domain;
mod infra;
#[cfg(test)]
mod tests;

pub(crate) use api::register;
pub(crate) use app::Projects;
pub(crate) use domain::items::ItemChange;
pub(crate) use infra::folders::OsFolders;
pub(crate) use infra::section::ProjectsSection;
