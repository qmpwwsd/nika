//! The `extensions` feature: the installed plugins and the skills, what each one brings and the
//! states set for them.

mod api;
mod app;
mod domain;
#[cfg(test)]
mod edit_tests;
mod infra;
#[cfg(test)]
mod tests;

pub(crate) use {
    api::register, app::ExtensionsService, infra::claude::ClaudeLibrary,
    infra::project_files::OsProjectFiles,
};
