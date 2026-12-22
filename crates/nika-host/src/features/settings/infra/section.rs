//! The settings' part of `config.json`.

use serde_json::{Map, Value};

use crate::features::settings::domain::schema::{SETTINGS_KEYS, settings_from, settings_to};
use crate::shared::config_doc::Section;

/// 0.x settings that no longer exist.
const DROPPED: [&str; 2] = ["fit", "panePlacement"];

/// The ten keys of the settings.
pub(crate) struct SettingsSection;

impl Section for SettingsSection {
    fn keys(&self) -> &'static [&'static str] {
        &SETTINGS_KEYS
    }

    fn normalize(
        &self,
        doc: &Map<String, Value>,
        warnings: &mut Vec<String>,
        dropped: &mut Vec<&'static str>,
    ) -> Map<String, Value> {
        dropped.extend(DROPPED.into_iter().filter(|key| doc.contains_key(*key)));
        settings_to(&settings_from(doc, warnings))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::features::settings::domain::schema::Settings;

    #[test]
    fn pos_fit_and_pane_placement_go_to_dropped_with_no_warning() {
        let doc = json!({"fit": {"mode": "auto"}, "panePlacement": "beside"});
        let (mut warnings, mut dropped) = (Vec::new(), Vec::new());
        let out = SettingsSection.normalize(doc.as_object().unwrap(), &mut warnings, &mut dropped);
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(dropped, ["fit", "panePlacement"]);
        assert_eq!(out, settings_to(&Settings::default()));
    }

    #[test]
    fn neg_a_document_without_them_drops_nothing_and_writes_every_key() {
        let doc = json!({"limits": {"maxAgents": 2}, "projects": []});
        let (mut warnings, mut dropped) = (Vec::new(), Vec::new());
        let out = SettingsSection.normalize(doc.as_object().unwrap(), &mut warnings, &mut dropped);
        assert!(warnings.is_empty() && dropped.is_empty());
        assert_eq!(out["limits"], json!({"maxAgents": 2}));
        assert_eq!(out.len(), SettingsSection.keys().len());
        assert!(
            SettingsSection
                .keys()
                .iter()
                .all(|key| out.contains_key(*key))
        );
        assert_eq!(out.get("projects"), None::<&Value>);
    }
}
