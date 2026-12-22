//! The `settings` feature: the global settings and their part of `config.json`.

mod domain;
mod infra;

#[expect(
    unused_imports,
    reason = "Task 9 of E2.2 builds the settings use cases on them"
)]
pub(crate) use domain::schema::{SETTINGS_KEYS, Settings, settings_from, settings_to};
pub(crate) use infra::section::SettingsSection;
