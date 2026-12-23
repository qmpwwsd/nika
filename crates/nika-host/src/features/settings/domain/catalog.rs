//! The models the app's Settings page picks from.

use serde::Serialize;

/// One model of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct ModelEntry {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    /// `latest`, `alias` or `older`.
    pub(crate) group: &'static str,
    /// The context window, in tokens.
    pub(crate) window: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<&'static str>,
}

const fn entry(
    id: &'static str,
    label: &'static str,
    group: &'static str,
    window: u32,
) -> ModelEntry {
    ModelEntry {
        id,
        label,
        group,
        window,
        note: None,
    }
}

const fn latest(id: &'static str, label: &'static str) -> ModelEntry {
    entry(id, label, "latest", 1_000_000)
}

const fn alias(id: &'static str, label: &'static str) -> ModelEntry {
    entry(id, label, "alias", 1_000_000)
}

const fn older(id: &'static str, label: &'static str) -> ModelEntry {
    entry(id, label, "older", 1_000_000)
}

/// An older model with the smaller window.
const fn small(id: &'static str, label: &'static str) -> ModelEntry {
    entry(id, label, "older", 200_000)
}

/// Every model, in the order the page lists them.
pub(crate) const MODEL_CATALOG: [ModelEntry; 22] = [
    latest("claude-fable-5-2", "Fable 5.2"),
    latest("claude-opus-5-6", "Opus 5.6"),
    latest("claude-sonnet-5-6", "Sonnet 5.6"),
    latest("claude-haiku-5-5", "Haiku 5.5"),
    alias("best", "Best available"),
    alias("fable", "Fable (latest)"),
    alias("opus", "Opus (latest)"),
    alias("sonnet", "Sonnet (latest)"),
    alias("haiku", "Haiku (latest)"),
    ModelEntry {
        note: Some("Opus in plan mode, Sonnet otherwise"),
        ..alias("opusplan", "Opus plan, Sonnet build")
    },
    alias("opus[1m]", "Opus, 1M context"),
    alias("sonnet[1m]", "Sonnet, 1M context"),
    older("claude-fable-5-1", "Fable 5.1"),
    older("claude-fable-5", "Fable 5"),
    older("claude-opus-5-5", "Opus 5.5"),
    older("claude-opus-5", "Opus 5"),
    older("claude-sonnet-5-5", "Sonnet 5.5"),
    older("claude-sonnet-5", "Sonnet 5"),
    small("claude-opus-4-6", "Opus 4.6"),
    small("claude-sonnet-4-6", "Sonnet 4.6"),
    small("claude-sonnet-4-5", "Sonnet 4.5"),
    small("claude-haiku-4-5", "Haiku 4.5"),
];

/// The entry of `id`, or of `id` without a trailing `-<8 digits>`: a transcript records the
/// dated id.
pub(crate) fn listed(id: &str) -> Option<&'static ModelEntry> {
    let undated = id
        .rsplit_once('-')
        .filter(|(_, date)| date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()))
        .map_or(id, |(name, _)| name);
    MODEL_CATALOG.iter().find(|entry| entry.id == undated)
}

#[cfg(test)]
mod tests;
