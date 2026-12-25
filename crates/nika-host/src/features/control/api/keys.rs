//! `session.keys` on the wire: checks its arguments, before anything counts or is sent, and maps
//! them to the [`ControlService`](crate::features::control::app::ControlService). No error
//! quotes anything of the request.

use std::sync::Arc;

use nika_kernel::error::ErrorBody;
use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use serde_json::{Map, Value};

use super::args;
use crate::features::control::app::{ControlService, KeysAsk};
use crate::features::sessions::{KEYS_MAX, NamedKey, PASTE_MAX, paste_text, typed_text};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::invalid_field;

/// Adds `session.keys` to `table`.
pub(super) fn register(table: OpTable, service: &Arc<ControlService>) -> OpTable {
    let service = Arc::clone(service);
    table.with(
        OpName::SessionKeys,
        check,
        Box::new(move |ctx| {
            let (id, ask) = keys_args(args(ctx)?)?;
            service.keys(&id, ask)
        }),
    )
}

fn check(args: &Value) -> Result<(), ErrorBody> {
    keys_args(args).map(drop)
}

/// The agent and what to type, from `args`.
fn keys_args(args: &Value) -> Result<(AgentId, KeysAsk), ErrorBody> {
    let fields = ["agent", "keys", "text", "paste"];
    let object = args
        .as_object()
        .filter(|o| o.keys().all(|key| fields.contains(&key.as_str())))
        .ok_or_else(|| invalid_field("args", "must be an object of agent, keys, text and paste"))?;
    let id = object
        .get("agent")
        .and_then(Value::as_str)
        .and_then(|text| AgentId::parse(text).ok())
        .ok_or_else(|| invalid_field("agent", "must be an agent id"))?;
    let (text, paste) = (string(object, "text")?, string(object, "paste")?);
    if text.is_some() && paste.is_some() {
        return Err(invalid_field("paste", "must not go with a text"));
    }
    let ask = KeysAsk {
        text: text.map(typed).transpose()?,
        paste: paste.map(pasted).transpose()?.flatten(),
        keys: keys(object)?,
    };
    if ask.text.is_none() && ask.paste.is_none() && ask.keys.is_empty() {
        return Err(invalid_field("args", "must hold a key, a text or a paste"));
    }
    Ok((id, ask))
}

/// The string of the field `name`; `None` when it is absent, `null` or empty.
fn string<'a>(
    object: &'a Map<String, Value>,
    name: &'static str,
) -> Result<Option<&'a str>, ErrorBody> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok((!text.is_empty()).then_some(text.as_str())),
        Some(_) => Err(invalid_field(name, "must be a string")),
    }
}

fn typed(text: &str) -> Result<String, ErrorBody> {
    let why = "must be at most 1024 characters with no control character";
    let text = typed_text(text).ok_or_else(|| invalid_field("text", why))?;
    Ok(text.to_owned())
}

/// The text to paste; `None` when nothing is left of it once the controls are gone.
fn pasted(raw: &str) -> Result<Option<String>, ErrorBody> {
    if raw.len() > PASTE_MAX {
        return Err(invalid_field("paste", "must be at most 16 KiB"));
    }
    Ok(paste_text(raw))
}

fn keys(object: &Map<String, Value>) -> Result<Vec<NamedKey>, ErrorBody> {
    let why = || invalid_field("keys", "must be a list of at most 8 key names");
    let names = match object.get("keys") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(value) => value.as_array().ok_or_else(why)?,
    };
    if names.len() > KEYS_MAX {
        return Err(why());
    }
    let parsed = names
        .iter()
        .map(|name| name.as_str().and_then(NamedKey::parse));
    parsed.collect::<Option<_>>().ok_or_else(why)
}

// Two attributes: clippy knows test code by `cfg(test)` alone.
#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod tests;
