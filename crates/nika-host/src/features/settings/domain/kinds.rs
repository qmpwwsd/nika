//! The agent kinds: the built-ins and the rules of the user's own.
//!
//! One function judges one entry. The load of the file drops what it refuses, a save refuses the
//! whole list. Entries are named by their number only, so no text of a file or a request comes
//! back (rule 9).

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{BUILTIN_KINDS, KindIcon, KindName, ModelRole};
use nika_kernel::text::clean;
use serde::Serialize;
use serde_json::{Value, json};

use crate::shared::pipeline::{invalid_field, refusal};

/// The most kinds of the user's own.
pub(crate) const KINDS_MAX: usize = 32;

/// The most bytes `kinds.json` may have.
pub(crate) const KINDS_FILE_MAX: u64 = 65_536;

/// The most characters of a kind's label.
pub(crate) const KIND_LABEL_MAX: usize = 40;

/// The fields of one entry.
const FIELDS: [&str; 4] = ["name", "label", "icon", "role"];

/// One kind of agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Kind {
    pub(crate) name: KindName,
    pub(crate) label: String,
    pub(crate) icon: KindIcon,
    pub(crate) role: ModelRole,
}

/// The label, icon and role of each of [`BUILTIN_KINDS`], in its order.
pub(crate) const BUILTIN_LOOK: [(&str, &str, &str); 7] = [
    ("Coder", "terminal", "builder"),
    ("Reviewer", "eye", "reasoner"),
    ("Tester", "check", "builder"),
    ("Designer", "layers", "reasoner"),
    ("Scout", "search", "scout"),
    ("Writer", "pencil", "builder"),
    ("Agent", "bot", "builder"),
];

/// The kinds every project has.
pub(crate) fn builtins() -> Vec<Kind> {
    BUILTIN_KINDS
        .iter()
        .zip(BUILTIN_LOOK)
        .filter_map(|(name, (label, icon, role))| {
            Some(Kind {
                name: KindName::parse(name).ok()?,
                label: label.to_owned(),
                icon: KindIcon::parse(icon).ok()?,
                role: ModelRole::parse(role).ok()?,
            })
        })
        .collect()
}

/// The user's kinds in the file's document `raw`: each bad entry is left out with one warning,
/// and only the first [`KINDS_MAX`] entries are read.
pub(crate) fn kinds_from(raw: &Value, warnings: &mut Vec<String>) -> Vec<Kind> {
    let entries = raw.get("kinds").and_then(Value::as_array);
    let entries = entries.map_or(&[][..], Vec::as_slice);
    let mut kinds = Vec::new();
    for (index, entry) in entries.iter().take(KINDS_MAX).enumerate() {
        match judge(entry, &kinds) {
            Ok(kind) => kinds.push(kind),
            Err(_) => warnings.push(format!("kinds entry {index} dropped")),
        }
    }
    if entries.len() > KINDS_MAX {
        warnings.push(format!(
            "kinds: more than {KINDS_MAX} entries; the first {KINDS_MAX} are kept"
        ));
    }
    kinds
}

/// The user's kinds a request `raw` asks to keep, all of them or none.
///
/// # Errors
///
/// `invalid`: for no list or more than [`KINDS_MAX`] entries, and else with the number of the
/// first bad entry and its first bad field.
pub(crate) fn kinds_for_save(raw: &Value) -> Result<Vec<Kind>, ErrorBody> {
    let entries = raw
        .get("kinds")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_field("kinds", "must be a list"))?;
    if entries.len() > KINDS_MAX {
        return Err(invalid_field("kinds", "at most 32"));
    }
    let mut kinds = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let kind = judge(entry, &kinds).map_err(|field| ErrorBody {
            detail: Some(json!({"index": index, "field": field})),
            ..refusal(ErrorCode::Invalid)
        })?;
        kinds.push(kind);
    }
    Ok(kinds)
}

/// `entry` as a kind beside the built-ins and the `taken` ones, or the first field that is bad:
/// `keys` (not an object, or one with another key), `name`, `label`, `icon` or `role`.
fn judge(entry: &Value, taken: &[Kind]) -> Result<Kind, &'static str> {
    let object = entry
        .as_object()
        .filter(|object| object.keys().all(|key| FIELDS.contains(&key.as_str())))
        .ok_or("keys")?;
    let text = |field: &'static str| object.get(field).and_then(Value::as_str).ok_or(field);
    let name = KindName::parse(text("name")?)
        .ok()
        .filter(|name| !BUILTIN_KINDS.contains(&name.as_str()))
        .filter(|name| taken.iter().all(|kind| kind.name != *name))
        .ok_or("name")?;
    let label = text("label")?;
    // A label that would be shown as another text is refused, not changed.
    if clean(label, KIND_LABEL_MAX).as_deref() != Some(label) {
        return Err("label");
    }
    Ok(Kind {
        name,
        label: label.to_owned(),
        icon: KindIcon::parse(text("icon")?).map_err(|_| "icon")?,
        role: ModelRole::parse(text("role")?).map_err(|_| "role")?,
    })
}

#[cfg(test)]
mod tests;
