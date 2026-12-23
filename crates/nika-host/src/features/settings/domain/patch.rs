//! The change a patch makes to the settings: laid over them and read as the file is, with
//! nothing allowed to give way to its default.

use nika_kernel::error::ErrorBody;
use serde_json::{Map, Value};

use crate::features::settings::domain::schema::{
    SETTINGS_KEYS, Settings, settings_exact, settings_to,
};
use crate::shared::pipeline::invalid_field;

/// The setting that another op changes, one item at a time.
const READ_ONLY: &str = "defaults";

/// `current` with `patch` laid over it: one level deep where both sides are objects, and as a
/// plain replacement otherwise.
///
/// # Errors
///
/// `invalid`, which names a constant field and reason: first for a key a patch may not have,
/// then for the first value that cannot be used, in the order of [`SETTINGS_KEYS`].
pub(crate) fn apply_patch(
    current: &Settings,
    patch: &Map<String, Value>,
) -> Result<Settings, ErrorBody> {
    let allowed = |key: &str| key != READ_ONLY && SETTINGS_KEYS.contains(&key);
    if !patch.keys().all(|key| allowed(key)) {
        return Err(invalid_field("patch", "unknown or read-only key"));
    }
    let mut doc = settings_to(current);
    for (key, value) in patch {
        match (doc.get_mut(key), value) {
            (Some(Value::Object(old)), Value::Object(new)) => old.extend(new.clone()),
            _ => {
                doc.insert(key.clone(), value.clone());
            }
        }
    }
    settings_exact(&doc)
}

#[cfg(test)]
mod tests;
