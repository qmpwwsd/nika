//! The `settings` feature: the global settings, their ops and their part of `config.json`.

mod api;
mod app;
mod domain;
mod infra;
#[cfg(test)]
mod tests;

pub(crate) use api::register;
pub(crate) use app::SettingsService;
pub(crate) use infra::section::SettingsSection;
