//! The context window of a model and the point at which a session on it compacts.

use nika_kernel::text::clean;

use crate::features::settings::domain::catalog::{ModelEntry, listed};
use crate::features::settings::domain::schema::{CompactWindow, Compaction};

/// The window of an unlisted id that ends in `[1m]`, or of a model of generation 5 or later (R-37).
pub(crate) const NEW_UNKNOWN_WINDOW: u64 = 1_000_000;
/// The window of every other unlisted model.
pub(crate) const UNKNOWN_WINDOW: u64 = 200_000;
/// The first generation whose unlisted models count as [`NEW_UNKNOWN_WINDOW`].
const NEW_GENERATION: u8 = 5;
/// The tokens Claude keeps free below its window: it compacts there at the latest.
const BUFFER: u64 = 33_000;
/// The most characters of a label made from an unlisted id.
const LABEL_MAX: usize = 80;

/// The window Claude compacts against and the point at which it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CompactPoint {
    pub(crate) window: u64,
    pub(crate) at: u64,
}

/// The context window of `id` in tokens: the catalog's, else by a `[1m]` suffix, else by the
/// generation in the id.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Task 8 of E3.1 is the first to reach it, through the join"
    )
)]
pub(crate) fn model_window(id: &str) -> u64 {
    match listed(id) {
        Some(entry) => u64::from(entry.window),
        None if id.ends_with("[1m]") => NEW_UNKNOWN_WINDOW,
        None if generation(id).is_some_and(|major| major >= NEW_GENERATION) => NEW_UNKNOWN_WINDOW,
        None => UNKNOWN_WINDOW,
    }
}

/// The catalog's label of `id`, else the id as display text.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Task 8 of E3.1 is the first to reach it, through the join"
    )
)]
pub(crate) fn model_label(id: &str) -> Option<String> {
    listed(id).map_or_else(
        || clean(id, LABEL_MAX),
        |entry: &ModelEntry| Some(entry.label.to_owned()),
    )
}

/// Where a session on `model` compacts; `None` when auto-compact is off.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Task 8 of E3.1 is the first to reach it, through the join"
    )
)]
pub(crate) fn compact_point(model: &str, setting: &Compaction) -> Option<CompactPoint> {
    if !setting.enabled {
        return None;
    }
    let own = model_window(model);
    let window = match setting.window {
        CompactWindow::Tokens(tokens) => own.min(u64::from(tokens)),
        CompactWindow::Model => own,
    };
    let share = window.saturating_mul(u64::from(setting.pct)) / 100;
    Some(CompactPoint {
        window,
        at: share.min(window.saturating_sub(BUFFER)),
    })
}

/// The `<major>` of `claude-<family>-<major>`, followed by the end or `-`.
fn generation(id: &str) -> Option<u8> {
    let (family, rest) = id.strip_prefix("claude-")?.split_once('-')?;
    let major = rest.split('-').next()?;
    let named = !family.is_empty() && family.bytes().all(|b| b.is_ascii_lowercase());
    let digits = (1..=2).contains(&major.len()) && major.bytes().all(|b| b.is_ascii_digit());
    if named && digits {
        major.parse().ok()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::model_window;
    use super::{CompactPoint, NEW_UNKNOWN_WINDOW, UNKNOWN_WINDOW, compact_point, model_label};
    use crate::features::settings::domain::schema::{CompactWindow, Compaction};

    #[test]
    fn pos_model_windows() {
        for (id, w) in [
            ("claude-sonnet-5-6", 1_000_000),
            ("claude-sonnet-5-6-20261001", 1_000_000),
            ("claude-haiku-4-5", 200_000),
        ] {
            assert_eq!(model_window(id), w, "{id}");
        }
    }

    #[test]
    fn pos_an_unlisted_model_of_generation_5_or_later_counts_as_1m() {
        assert_eq!(NEW_UNKNOWN_WINDOW, 1_000_000);
        for id in [
            "claude-nova-9-1",
            "claude-sonnet-5-99",
            "claude-opus-10",
            "claude-nova-5-20270101",
            "claude-sonnet-5-6-2026",
        ] {
            assert_eq!(model_window(id), 1_000_000, "{id}");
        }
    }

    #[test]
    fn pos_an_unlisted_id_that_ends_in_1m_counts_as_1m() {
        for id in ["claude-opus-4-6[1m]", "nova[1m]"] {
            assert_eq!(model_window(id), 1_000_000, "{id}");
        }
    }

    #[test]
    fn neg_every_other_unlisted_id_counts_as_200k() {
        assert_eq!(UNKNOWN_WINDOW, 200_000);
        for id in [
            "",
            "claude",
            "claude-haiku-4-99",
            "claude-3-5-haiku-20241022",
            "claude-nova-20270101",
            "nova-9-1",
            "claude-Nova-9",
            "claude-nova-9x",
            "claude-haiku-4-99[1m]x",
        ] {
            assert_eq!(model_window(id), 200_000, "{id}");
        }
    }

    fn on(pct: u8, window: CompactWindow) -> Compaction {
        Compaction {
            enabled: true,
            pct,
            window,
        }
    }

    #[test]
    fn pos_compact_points() {
        use CompactWindow::{Model, Tokens};
        for (setting, pct, model, window, at) in [
            (Tokens(200_000), 80, "claude-sonnet-5-6", 200_000, 160_000),
            (Tokens(200_000), 84, "claude-sonnet-5-6", 200_000, 167_000),
            (Tokens(400_000), 80, "claude-sonnet-5-6", 400_000, 320_000),
            (Tokens(400_000), 95, "claude-sonnet-5-6", 400_000, 367_000),
            (Model, 80, "claude-sonnet-5-6", 1_000_000, 800_000),
            (Tokens(1_000_000), 80, "claude-haiku-4-5", 200_000, 160_000),
        ] {
            assert_eq!(
                compact_point(model, &on(pct, setting)),
                Some(CompactPoint { window, at }),
                "{model} {pct}"
            );
        }
    }

    #[test]
    fn neg_no_point_when_off() {
        let off = Compaction {
            enabled: false,
            ..Compaction::default()
        };
        assert_eq!(compact_point("claude-sonnet-5-6", &off), None);
    }

    #[test]
    fn pos_labels() {
        for (id, label) in [
            ("claude-sonnet-5-6", Some("Sonnet 5.6")),
            ("claude-sonnet-5-6-20261001", Some("Sonnet 5.6")),
            ("claude-nova-9-1", Some("claude-nova-9-1")),
            // Only eight digits are a date.
            ("claude-sonnet-5-6-2026", Some("claude-sonnet-5-6-2026")),
            ("", None),
        ] {
            assert_eq!(model_label(id).as_deref(), label, "{id}");
        }
    }

    #[test]
    fn neg_an_unlisted_label_is_cleaned_and_cut() {
        assert_eq!(model_label("a\u{1b}[31mb\nc").as_deref(), Some("ab c"));
        assert_eq!(model_label(&"é".repeat(200)), Some("é".repeat(80)));
    }
}
