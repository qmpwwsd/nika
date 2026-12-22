//! The `settings` feature: the global settings and their part of `config.json`.

mod domain;
mod infra;

#[expect(unused_imports, reason = "Task 6 of E2.2 builds the store in compose")]
pub(crate) use domain::schema::{SETTINGS_KEYS, Settings, settings_from, settings_to};
#[expect(unused_imports, reason = "Task 6 of E2.2 registers it in compose")]
pub(crate) use infra::section::SettingsSection;
