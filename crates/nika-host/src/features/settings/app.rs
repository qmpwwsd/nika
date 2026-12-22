//! The use cases of the global settings: read them and change them.

use std::sync::Arc;

use nika_kernel::error::ErrorBody;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::features::settings::domain::patch::apply_patch;
use crate::features::settings::domain::schema::{Settings, settings_from, settings_to};
use crate::shared::config_doc::ConfigStore;

/// The settings as they are shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct SettingsView {
    pub(crate) settings: Settings,
    /// What the file held that could not be used, and what a migration could not carry over.
    pub(crate) warnings: Vec<String>,
    /// What the user is to be told once about a migration of this process.
    pub(crate) notices: Vec<&'static str>,
}

/// The settings' use cases.
pub(crate) struct SettingsService {
    store: Arc<ConfigStore>,
}

impl SettingsService {
    pub(crate) fn new(store: Arc<ConfigStore>) -> Self {
        Self { store }
    }

    pub(crate) fn get(&self) -> SettingsView {
        // Loaded before the notices are asked: this load may be the one that migrates.
        let loaded = self.store.load();
        SettingsView {
            // The store gives only valid values: nothing gives way here.
            settings: settings_from(&loaded.doc, &mut Vec::new()),
            warnings: loaded.warnings,
            notices: self.store.notices(),
        }
    }

    /// Lays `patch` over the settings and gives them as they then are.
    ///
    /// # Errors
    ///
    /// `invalid` for a patch that cannot be used whole, and the errors of
    /// [`ConfigStore::update`]. Nothing is written on any of them.
    pub(crate) fn set(&self, patch: &Map<String, Value>) -> Result<SettingsView, ErrorBody> {
        // Laid over the document the store hands in, so two changes at once both land.
        self.store.update(&|doc| {
            let current = settings_from(doc, &mut Vec::new());
            doc.extend(settings_to(&apply_patch(&current, patch)?));
            Ok(())
        })?;
        Ok(self.get())
    }
}
