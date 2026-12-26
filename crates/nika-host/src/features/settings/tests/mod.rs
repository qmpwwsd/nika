//! Tests of the use cases and the ops over the real parts of the feature: the store and its
//! section, and the adapters of the lists. A test inside `app` or `api` may not reach those (the
//! layer rule), so they are here.

use std::sync::Arc;

use nika_platform::user::current_owner;

use crate::features::settings::{KindsFile, Lists, OsTemplates, lists};
use crate::shared::config_fixture::ConfigDir;

mod app_keys;
mod commands;
mod items;
mod ops;
mod use_cases;

/// The lists over the real adapters in the folders of `dir`.
fn lists_of(dir: &ConfigDir) -> Arc<Lists> {
    let owner = current_owner().unwrap();
    lists(
        OsTemplates::new(dir.paths.templates_dir(), owner.clone()),
        KindsFile::new(&dir.paths, owner, Arc::new(|_, _| {})),
    )
}
