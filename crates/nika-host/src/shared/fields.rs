//! The checks of single values of `config.json` that more than one feature needs.
//!
//! Pure. A check gives the value, or the reason it refused it: the caller puts the value's path
//! before the reason and what it did instead after it. A reason never holds text of the file, and
//! a name of the file reaches a warning only through [`shown`].

use std::collections::BTreeMap;

use nika_kernel::ids::{ModelId, PermissionMode};
use nika_kernel::text::clean;
use serde_json::{Map, Value};

/// The most entries a map of names to states may have.
pub(crate) const ITEMS_MAX: usize = 200;

/// The most characters of a name a warning shows.
const SHOWN_MAX: usize = 40;

/// Names a page cannot use as a key of an object: no plugin or skill may have one.
const RESERVED_NAMES: [&str; 3] = ["__proto__", "constructor", "prototype"];

/// Whether `name` is one no plugin or skill may have.
pub(crate) fn is_reserved(name: &str) -> bool {
    RESERVED_NAMES.contains(&name)
}

/// The banned permission mode.
const BYPASS: &str = "bypassPermissions";

/// `text` of the file as a warning shows it.
pub(crate) fn shown(text: &str) -> String {
    clean(text, SHOWN_MAX).unwrap_or_else(|| "?".to_owned())
}

/// A warning for each key of `object` that is not in `known`, in byte order. `at` is the path of
/// the object.
pub(crate) fn unknown_keys(
    object: &Map<String, Value>,
    known: &[&str],
    at: &str,
    warnings: &mut Vec<String>,
) {
    let unknown = object.keys().filter(|key| !known.contains(&key.as_str()));
    warnings.extend(unknown.map(|key| format!("unknown key {at}.{} dropped", shown(key))));
}

/// A JSON integer from `low` to `high`; a number with a fraction or an exponent is none.
pub(crate) fn integer(value: &Value, low: u64, high: u64) -> Option<u64> {
    value.as_u64().filter(|n| (low..=high).contains(n))
}

/// The agent limit: 1 to 8.
pub(crate) fn max_agents(value: &Value) -> Result<u8, &'static str> {
    integer(value, 1, 8)
        .and_then(|n| u8::try_from(n).ok())
        .ok_or("must be an integer from 1 to 8")
}

/// A model id or alias.
pub(crate) fn model(value: &Value) -> Result<ModelId, &'static str> {
    value
        .as_str()
        .and_then(|text| ModelId::parse(text).ok())
        .ok_or("must be a Claude model id or alias")
}

/// A permission mode, never `bypassPermissions`.
pub(crate) fn permission_mode(value: &Value) -> Result<PermissionMode, &'static str> {
    if value.as_str() == Some(BYPASS) {
        return Err("bypassPermissions is never allowed");
    }
    value
        .as_str()
        .and_then(|text| PermissionMode::parse(text).ok())
        .ok_or("must be default, manual, acceptEdits, plan, auto or dontAsk")
}

/// Why a map of names to states was refused as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemsError {
    /// It is not an object.
    NotObject,
    /// It has more than [`ITEMS_MAX`] entries.
    TooMany,
}

impl ItemsError {
    pub(crate) const fn why(self) -> &'static str {
        match self {
            Self::NotObject => "must be an object",
            Self::TooMany => "more than 200 entries",
        }
    }
}

/// The states of named items (plugins or skills). An entry whose name or state is bad is left
/// out, with the warning `<at>: entry <name> dropped`.
pub(crate) fn item_map<N: Ord, S>(
    value: &Value,
    name: impl Fn(&str) -> Option<N>,
    state: impl Fn(&str) -> Option<S>,
    at: &str,
    warnings: &mut Vec<String>,
) -> Result<BTreeMap<N, S>, ItemsError> {
    let object = value.as_object().ok_or(ItemsError::NotObject)?;
    if object.len() > ITEMS_MAX {
        return Err(ItemsError::TooMany);
    }
    let mut items = BTreeMap::new();
    for (key, value) in object {
        let named = (!is_reserved(key)).then(|| name(key)).flatten();
        match named.zip(value.as_str().and_then(&state)) {
            Some((item, state)) => {
                items.insert(item, state);
            }
            None => warnings.push(format!("{at}: entry {} dropped", shown(key))),
        }
    }
    Ok(items)
}
