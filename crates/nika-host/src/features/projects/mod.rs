//! The `projects` feature: the project list and its part of `config.json`.

mod domain;
mod infra;

#[expect(
    unused_imports,
    reason = "Task 7 of E2.2 builds the projects use cases on them"
)]
pub(crate) use domain::schema::{
    PROJECTS_MAX, Project, ProjectConfig, ProjectsDoc, projects_from, projects_to,
};
#[expect(unused_imports, reason = "Task 6 of E2.2 registers it in compose")]
pub(crate) use infra::section::ProjectsSection;
