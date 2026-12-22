//! The text ids added after E1: runs, signatures, the ids of Claude's own things and the names
//! a request or a file may give. The rules are those of `src/ids.js` of 0.x.

use std::fmt;
use std::ops::{Add, Mul};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{IdError, hex, is_hex16, is_lower_name};

/// 1 to `max` characters, each a letter, a digit or one of `extra`.
fn is_run_of(text: &str, max: usize, extra: &[u8]) -> bool {
    (1..=max).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || extra.contains(&b))
}

/// [`is_run_of`] with a first character that is a letter or a digit.
fn is_named(text: &str, max: usize, extra: &[u8]) -> bool {
    text.bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric())
        && is_run_of(text, max, extra)
}

fn is_subagent_id(text: &str) -> bool {
    is_run_of(text, 64, b"_-")
}

fn is_tool_use_id(text: &str) -> bool {
    is_run_of(text, 128, b"_-")
}

/// `<plugin>@<marketplace>`: `@` is in neither part, so there is exactly one.
fn is_plugin_name(text: &str) -> bool {
    text.split_once('@').is_some_and(|(plugin, market)| {
        is_run_of(plugin, 100, b"._-") && is_run_of(market, 100, b"._-")
    })
}

fn is_command_name(text: &str) -> bool {
    is_named(text, 100, b"._:-")
}

fn is_skill_name(text: &str) -> bool {
    is_named(text, 100, b"._-")
}

fn is_rc_prefix(text: &str) -> bool {
    is_lower_name(text, 20)
}

fn is_rc_name(text: &str) -> bool {
    is_lower_name(text, 64)
}

fn is_kind_name(text: &str) -> bool {
    is_lower_name(text, 40)
}

fn is_template_name(text: &str) -> bool {
    text.strip_suffix(".md")
        .is_some_and(|stem| is_run_of(stem, 64, b"_-"))
}

/// 1 to `max` ASCII digits.
fn is_digits(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

/// The offset, block and part of an image reference, as written.
fn image_fields(text: &str) -> Option<(&str, &str, Option<&str>)> {
    let (offset, rest) = text.split_once(':')?;
    Some(match rest.split_once('.') {
        Some((block, part)) => (offset, block, Some(part)),
        None => (offset, rest, None),
    })
}

fn is_image_ref(text: &str) -> bool {
    image_fields(text).is_some_and(|(offset, block, part)| {
        is_digits(offset, 15) && is_digits(block, 5) && part.is_none_or(|p| is_digits(p, 3))
    })
}

/// The value of `digits`, which were checked to fit `T`.
fn number<T>(digits: &str) -> T
where
    T: From<u8> + Mul<Output = T> + Add<Output = T>,
{
    digits.bytes().fold(T::from(0), |sum, digit| {
        sum * T::from(10) + T::from(digit - b'0')
    })
}

/// A [`text_id!`] that also has `Display`.
macro_rules! name_id {
    ($(#[$meta:meta])* $name:ident, $what:literal, $rule:literal, $check:path) => {
        text_id! {
            $(#[$meta])*
            $name, $what, $rule, $check
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

name_id! {
    /// The id of one run: 16 lowercase hex digits.
    RunId, "run id", "must be 16 lowercase hex digits", is_hex16
}

name_id! {
    /// The signature of a record as a list showed it: 16 lowercase hex digits.
    Sig, "signature", "must be 16 lowercase hex digits", is_hex16
}

name_id! {
    /// The id of a subagent of Claude: 1 to 64 letters, digits, `_` and `-`.
    SubagentId, "subagent id", "must be 1 to 64 letters, digits, _ and -", is_subagent_id
}

name_id! {
    /// The id of a tool use: 1 to 128 letters, digits, `_` and `-`.
    ToolUseId, "tool use id", "must be 1 to 128 letters, digits, _ and -", is_tool_use_id
}

name_id! {
    /// A plugin as Claude Code lists it: `<plugin>@<marketplace>`, each 1 to 100 letters, digits,
    /// `.`, `_` and `-`.
    PluginName, "plugin name", "must be <plugin>@<marketplace>", is_plugin_name
}

name_id! {
    /// A slash command or skill as listed, without the `/`: a letter or digit, then up to 99
    /// letters, digits, `.`, `_`, `:` and `-`.
    CommandName, "command name",
    "must start with a letter or digit and hold at most 100 letters, digits, ., _, : and -",
    is_command_name
}

name_id! {
    /// A user or project skill that can have a state: a [`CommandName`] without `:`.
    SkillName, "skill name",
    "must start with a letter or digit and hold at most 100 letters, digits, ., _ and -",
    is_skill_name
}

name_id! {
    /// The prefix of a Remote Control session name: 1 to 20 of `a-z`, `0-9` and `-`.
    RcPrefix, "remote control prefix",
    "must be 1 to 20 characters of a-z, 0-9 and -, and start with a letter or digit",
    is_rc_prefix
}

name_id! {
    /// A full Remote Control session name: 1 to 64 of `a-z`, `0-9` and `-`.
    RcName, "remote control name",
    "must be 1 to 64 characters of a-z, 0-9 and -, and start with a letter or digit",
    is_rc_name
}

name_id! {
    /// The file name of a rules template: 1 to 64 letters, digits, `_` and `-`, then `.md`.
    TemplateName, "template name",
    "must be 1 to 64 letters, digits, _ and -, then .md",
    is_template_name
}

name_id! {
    /// The name of an agent kind: the rule of an [`AgentName`](super::AgentName).
    KindName, "kind name",
    "must be 1 to 40 characters of a-z, 0-9 and -, and start with a letter or digit",
    is_kind_name
}

name_id! {
    /// A transcript image: `<offset of the line>:<content block>`, with `.<part>` for a part of a
    /// tool result.
    ImageRef, "image reference", "must be <offset>:<block> or <offset>:<block>.<part>",
    is_image_ref
}

impl RunId {
    /// Writes `bytes`, drawn from the OS random source by the caller, as 16 hex digits.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 8]) -> Self {
        Self(hex(&bytes))
    }
}

impl ImageRef {
    /// The offset of the line, the content block and, for a tool result, the part.
    #[must_use]
    pub fn parts(&self) -> (u64, u32, Option<u16>) {
        // A checked reference always has its fields.
        let (offset, block, part) = image_fields(&self.0).unwrap_or_default();
        (number(offset), number(block), part.map(number))
    }
}

#[cfg(test)]
mod tests;
