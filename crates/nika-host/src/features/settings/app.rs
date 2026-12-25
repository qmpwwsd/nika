//! The use cases of the settings: read and change the global ones, and give the lists their page
//! picks from, the user's kinds among them.

mod commands;

pub(crate) use commands::CommandsService;

use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody};
use nika_kernel::ids::{PermissionMode, TemplateName};
use nika_kernel::view::ItemStates;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::features::projects::ItemChange;
use crate::features::settings::domain::kinds::{Kind, builtins, kinds_for_save};
use crate::features::settings::domain::patch::apply_patch;
use crate::features::settings::domain::schema::{Compaction, Settings, settings_from, settings_to};
use crate::shared::config_doc::ConfigStore;

/// The settings as they are shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct SettingsView {
    pub(crate) settings: Settings,
    /// What the file held that could not be used, and what a migration could not carry over.
    pub(crate) warnings: Vec<String>,
    /// What the user is to be told about a migration, until the app has shown it.
    pub(crate) notices: Vec<String>,
}

/// Gives the names of the user's templates.
pub(crate) type TemplateNames = Box<dyn Fn() -> Vec<TemplateName> + Send + Sync>;

/// Gives the user's own kinds and the warnings of their file.
pub(crate) type LoadKinds = Box<dyn Fn() -> (Vec<Kind>, Vec<String>) + Send + Sync>;

/// Writes the user's own kinds, all of them.
pub(crate) type StoreKinds = Box<dyn Fn(&[Kind]) -> Result<(), ErrorBody> + Send + Sync>;

/// A kind as it is listed.
#[derive(Debug, Serialize)]
pub(crate) struct KindRow {
    #[serde(flatten)]
    kind: Kind,
    builtin: bool,
}

/// The kinds as they are shown: the built-ins first.
#[derive(Debug, Serialize)]
pub(crate) struct KindsView {
    kinds: Vec<KindRow>,
    warnings: Vec<String>,
}

/// The lists the Settings page picks from, and the save of the one the user makes.
pub(crate) struct Lists {
    templates: TemplateNames,
    load_kinds: LoadKinds,
    store_kinds: StoreKinds,
}

impl Lists {
    pub(crate) fn new(
        templates: TemplateNames,
        load_kinds: LoadKinds,
        store_kinds: StoreKinds,
    ) -> Self {
        Self {
            templates,
            load_kinds,
            store_kinds,
        }
    }

    pub(crate) fn templates(&self) -> Vec<TemplateName> {
        (self.templates)()
    }

    pub(crate) fn kinds(&self) -> KindsView {
        let (own, warnings) = (self.load_kinds)();
        let row = |builtin| move |kind| KindRow { kind, builtin };
        let kinds = builtins()
            .into_iter()
            .map(row(true))
            .chain(own.into_iter().map(row(false)))
            .collect();
        KindsView { kinds, warnings }
    }

    /// Replaces the user's kinds by those of the request `args` and gives the kinds as they then
    /// are.
    ///
    /// # Errors
    ///
    /// The errors of [`kinds_for_save`] and of the write. Nothing is written on any of them.
    pub(crate) fn save_kinds(&self, args: &Value) -> Result<KindsView, ErrorBody> {
        (self.store_kinds)(&kinds_for_save(args)?)?;
        Ok(self.kinds())
    }
}

/// The states of plugins and skills of the settings of `doc`.
fn items_of(doc: &Map<String, Value>) -> ItemStates {
    let defaults = settings_from(doc, &mut Vec::new()).defaults;
    ItemStates {
        plugins: defaults.plugins,
        skills: defaults.skills,
    }
}

/// The permission modes there are; `bypassPermissions` is none of them.
pub(crate) fn modes_answer() -> Value {
    json!({"modes": PermissionMode::ALL.map(PermissionMode::as_str)})
}

/// The settings' use cases.
pub(crate) struct SettingsService {
    store: Arc<ConfigStore>,
}

impl SettingsService {
    pub(crate) fn new(store: Arc<ConfigStore>) -> Self {
        Self { store }
    }

    /// The states of plugins and skills that hold for every project.
    pub(crate) fn items(&self) -> ItemStates {
        items_of(&self.store.load().doc)
    }

    /// Sets or clears the state of one plugin or skill for every project and gives those states
    /// as they then are. `unfound` says why nika cannot find the item.
    ///
    /// # Errors
    ///
    /// The errors of [`ItemChange::apply`] and of [`ConfigStore::update`].
    pub(crate) fn set_item(
        &self,
        change: &ItemChange,
        unfound: Option<ConflictReason>,
    ) -> Result<ItemStates, ErrorBody> {
        let doc = self.store.update(&|doc| {
            let mut current = settings_from(doc, &mut Vec::new());
            let defaults = &mut current.defaults;
            change.apply(&mut defaults.plugins, &mut defaults.skills, unfound)?;
            doc.extend(settings_to(&current));
            Ok(())
        })?;
        Ok(items_of(&doc))
    }

    /// The auto-compact settings as they are.
    pub(crate) fn compaction(&self) -> Compaction {
        self.get().settings.compaction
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

    /// The app has shown the notices of a migration.
    ///
    /// # Errors
    ///
    /// The errors of [`ConfigStore::notices_seen`].
    pub(crate) fn notices_seen(&self) -> Result<(), ErrorBody> {
        self.store.notices_seen()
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
