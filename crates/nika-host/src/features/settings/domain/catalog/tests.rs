//! Tests of the model catalog.

use std::collections::BTreeSet;

use nika_kernel::ids::{ModelId, ModelRole};

use super::*;

#[test]
fn pos_model_catalog() {
    assert_eq!(MODEL_CATALOG.len(), 22);
    assert_eq!(MODEL_CATALOG[0].id, "claude-fable-5-2");
    assert_eq!(
        MODEL_CATALOG[9].note,
        Some("Opus in plan mode, Sonnet otherwise")
    );
    assert_eq!(MODEL_CATALOG[21].window, 200_000);
    for m in MODEL_CATALOG {
        assert!(ModelId::parse(m.id).is_ok(), "{}", m.id);
    }
}

#[test]
fn pos_settings_model_defaults_are_in_the_catalog() {
    for role in ModelRole::ALL {
        let id = ModelId::default_for(role);
        assert!(
            MODEL_CATALOG.iter().any(|m| m.id == id.as_str()),
            "{}",
            id.as_str()
        );
    }
}

#[test]
fn neg_the_catalog_lists_no_model_twice_and_no_unknown_group() {
    let ids: BTreeSet<&str> = MODEL_CATALOG.iter().map(|m| m.id).collect();
    assert_eq!(ids.len(), MODEL_CATALOG.len());
    for m in MODEL_CATALOG {
        assert!(["latest", "alias", "older"].contains(&m.group), "{}", m.id);
    }
}
