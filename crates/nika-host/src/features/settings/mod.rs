//! The `settings` feature: the global settings, their ops, the lists their page picks from and
//! their part of `config.json`.

use std::sync::Arc;

mod api;
mod app;
mod domain;
mod infra;
#[cfg(test)]
mod tests;

pub(crate) use api::{register, register_lists};
pub(crate) use app::{Lists, SettingsService};
#[expect(
    unused_imports,
    reason = "Task 7 of E3.1 gives each session its window, label and compact point"
)]
pub(crate) use domain::context::{
    CompactPoint, UNKNOWN_WINDOW, compact_point, model_label, model_window,
};
pub(crate) use infra::kinds_file::KindsFile;
pub(crate) use infra::section::SettingsSection;
pub(crate) use infra::templates::OsTemplates;

/// The lists over the two adapters the composition root builds. They are joined here and not in
/// `app`, which may not reach an adapter.
pub(crate) fn lists(templates: OsTemplates, kinds: KindsFile) -> Arc<Lists> {
    let kinds = Arc::new(kinds);
    let read = Arc::clone(&kinds);
    Arc::new(Lists::new(
        Box::new(move || templates.names()),
        Box::new(move || {
            let (own, warnings, _) = read.load();
            (own, warnings)
        }),
        Box::new(move |own| kinds.save(own)),
    ))
}
