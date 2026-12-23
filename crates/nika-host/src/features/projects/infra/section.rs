//! The projects' part of `config.json`.

use std::path::Path;

use nika_platform::paths::project_key_for;
use serde_json::{Map, Value};

use crate::features::projects::domain::schema::{projects_from, projects_to};
use crate::shared::config_doc::Section;

/// The project list and each project's own config.
pub(crate) struct ProjectsSection;

impl Section for ProjectsSection {
    fn keys(&self) -> &'static [&'static str] {
        &["projects", "perProject"]
    }

    fn legacy(&self) -> &'static [&'static str] {
        &["plugins"]
    }

    fn normalize(
        &self,
        doc: &Map<String, Value>,
        warnings: &mut Vec<String>,
        dropped: &mut Vec<&'static str>,
    ) -> Map<String, Value> {
        let key_of = |dir: &str| project_key_for(Path::new(dir)).ok();
        projects_to(&projects_from(doc, &key_of, warnings, dropped))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::shared::demo_project;

    fn normalize(doc: &Value) -> (Value, Vec<String>) {
        let (mut warnings, mut dropped) = (Vec::new(), Vec::new());
        let out = ProjectsSection.normalize(doc.as_object().unwrap(), &mut warnings, &mut dropped);
        (Value::Object(out), warnings)
    }

    #[test]
    fn pos_an_entry_keyed_by_its_folder_is_kept() {
        let (beside, beside_key) = demo_project::sibling("other");
        let doc = json!({"projects": [
            {"key": demo_project::key(), "dir": demo_project::DIR, "name": "demo"},
            {"key": beside_key, "dir": beside, "name": "other"},
        ], "perProject": {}});
        let (out, warnings) = normalize(&doc);
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(out, doc);
        assert_eq!(ProjectsSection.keys(), ["projects", "perProject"]);
        assert_eq!(ProjectsSection.legacy(), ["plugins"]);
    }

    #[test]
    fn neg_an_entry_with_the_key_of_another_folder_is_dropped() {
        let (beside, _) = demo_project::sibling("other");
        let doc = json!({"projects": [
            {"key": demo_project::key(), "dir": beside, "name": "other"},
        ]});
        let (out, warnings) = normalize(&doc);
        assert_eq!(warnings, ["projects entry dropped"]);
        assert_eq!(out, json!({"projects": [], "perProject": {}}));
    }
}
