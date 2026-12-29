//! The numbers of the two auto-compact variables a launch of claude gets (ADR 0014).
//!
//! Claude compacts at `min(floor(e * pct / 100), e - 13000)` with `e` the window less the 20000
//! tokens it reserves for the model's output, so "`pct` of the window" is sent as the share of `e`
//! that lands on it.

use nika_kernel::ids::ModelId;

use crate::features::settings::domain::context::{BUFFER, window_and_target};
use crate::features::settings::domain::schema::Compaction;

/// The tokens Claude reserves for the model's output.
const RESERVED: u64 = 20_000;
/// The ten-thousandths in one per cent.
const SCALE: u64 = 10_000;

/// The window and the percent a launch is given. Only [`compact_launch`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(test), expect(dead_code, reason = "used by E6.1 T7"))]
pub(crate) struct CompactPair {
    window: u32,
    pct: String,
}

#[cfg_attr(not(test), expect(dead_code, reason = "used by E6.1 T7"))]
impl CompactPair {
    /// The window in tokens.
    pub(crate) const fn window(&self) -> u32 {
        self.window
    }

    /// The percent, as digits with at most one dot.
    pub(crate) fn pct(&self) -> &str {
        &self.pct
    }
}

/// What a launch on `model` is given to compact at `setting`; `None` with the switch off.
#[cfg_attr(not(test), expect(dead_code, reason = "used by E6.1 T7"))]
pub(crate) fn compact_launch(model: &ModelId, setting: &Compaction) -> Option<CompactPair> {
    if !setting.enabled {
        return None;
    }
    let (window, target) = window_and_target(model.as_str(), setting);
    let pct = if target > window.saturating_sub(BUFFER) {
        "100".to_owned()
    } else {
        let effective = window.saturating_sub(RESERVED).max(1);
        let share = target.saturating_mul(SCALE * 100).div_ceil(effective);
        percent(share)
    };
    Some(CompactPair {
        window: u32::try_from(window).ok()?,
        pct,
    })
}

/// `ten_thousandths` of a per cent as a decimal number, without trailing zeros.
fn percent(ten_thousandths: u64) -> String {
    let text = format!("{}.{:04}", ten_thousandths / SCALE, ten_thousandths % SCALE);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use nika_kernel::ids::ModelId;

    use super::{CompactPair, compact_launch};
    use crate::features::settings::domain::catalog::MODEL_CATALOG;
    use crate::features::settings::domain::context::compact_point;
    use crate::features::settings::domain::schema::{CompactWindow, Compaction};

    use CompactWindow::{Model, Tokens};

    /// A model with a 200k window, and one with a 1M window.
    const M2: &str = "claude-sonnet-4-6";
    const M1: &str = "claude-opus-5-5";

    /// Model, percent, window setting, then the window, the percent sent and the point.
    const TABLE: [(&str, u8, CompactWindow, u32, &str, u64); 12] = [
        (M2, 20, Model, 200_000, "22.2223", 40_000),
        (M2, 80, Model, 200_000, "88.8889", 160_000),
        (M2, 95, Model, 200_000, "100", 167_000),
        (M1, 20, Model, 1_000_000, "20.4082", 200_000),
        (M1, 80, Model, 1_000_000, "81.6327", 800_000),
        (M1, 95, Model, 1_000_000, "96.9388", 950_000),
        (M1, 80, Tokens(400_000), 400_000, "84.2106", 320_000),
        (M1, 95, Tokens(400_000), 400_000, "100", 367_000),
        (M1, 80, Tokens(200_000), 200_000, "88.8889", 160_000),
        (M2, 80, Tokens(400_000), 200_000, "88.8889", 160_000),
        (M2, 80, Tokens(1_000_000), 200_000, "88.8889", 160_000),
        (M1, 80, Tokens(1_000_000), 1_000_000, "81.6327", 800_000),
    ];

    const SETTINGS: [CompactWindow; 4] =
        [Tokens(200_000), Tokens(400_000), Tokens(1_000_000), Model];

    fn on(pct: u8, window: CompactWindow) -> Compaction {
        Compaction {
            enabled: true,
            pct,
            window,
        }
    }

    fn launch(model: &str, pct: u8, window: CompactWindow) -> CompactPair {
        let model = ModelId::parse(model).expect("a test model is a model id");
        compact_launch(&model, &on(pct, window)).expect("the switch is on")
    }

    /// The percent in ten-thousandths, after a check of its shape `^\d{1,3}(\.\d{1,4})?$`.
    fn ten_thousandths(pct: &str) -> u64 {
        let (whole, part) = pct.split_once('.').unwrap_or((pct, "0"));
        let digits = |text: &str, most: usize| {
            (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
        };
        assert!(digits(whole, 3) && digits(part, 4), "{pct:?}");
        let whole: u64 = whole.parse().unwrap();
        let part: u64 = format!("{part:0<4}").parse().unwrap();
        whole * 10_000 + part
    }

    #[test]
    fn pos_the_table_of_0x() {
        for (model, pct, setting, window, sent, _) in TABLE {
            let pair = launch(model, pct, setting);
            assert_eq!(
                (pair.window(), pair.pct()),
                (window, sent),
                "{model} {pct} {setting:?}"
            );
        }
    }

    #[test]
    fn pos_the_point_is_the_one_the_meter_shows() {
        for (model, pct, setting, window, _, point) in TABLE {
            let meter = compact_point(model, &on(pct, setting)).unwrap();
            assert_eq!(
                (meter.window, meter.at),
                (u64::from(window), point),
                "{model} {pct} {setting:?}"
            );
        }
    }

    #[test]
    fn neg_no_pair_with_the_switch_off() {
        let off = Compaction {
            enabled: false,
            ..Compaction::default()
        };
        for model in [M1, M2, "claude-foo-4"] {
            let model = ModelId::parse(model).unwrap();
            assert_eq!(compact_launch(&model, &off), None, "{model:?}");
        }
    }

    #[test]
    fn neg_every_catalogue_model_and_every_percent_gives_a_value_claude_takes() {
        for entry in &MODEL_CATALOG {
            for setting in SETTINGS {
                for pct in 20..=95 {
                    let pair = launch(entry.id, pct, setting);
                    let sent = ten_thousandths(pair.pct());
                    let what = format!("{} {pct} {setting:?}", entry.id);
                    assert!((100_000..=1_000_000).contains(&pair.window()), "{what}");
                    assert!(sent > 0 && sent <= 1_000_000, "{what}");
                }
            }
        }
    }

    #[test]
    fn pos_a_dated_model_id_is_looked_up_as_the_meter_does() {
        for (model, window) in [
            ("claude-sonnet-5-5-20260101", 1_000_000),
            ("claude-sonnet-5-5", 1_000_000),
            ("claude-sonnet-4-6-20260101", 200_000),
            ("claude-foo-4-20260101", 200_000),
        ] {
            assert_eq!(launch(model, 80, Model).window(), window, "{model}");
        }
    }

    #[test]
    fn pos_the_percent_is_100_exactly_when_the_target_is_above_the_cap() {
        for model in [M1, M2] {
            for setting in SETTINGS {
                for pct in 20..=95 {
                    let pair = launch(model, pct, setting);
                    let window = u64::from(pair.window());
                    let target = window * u64::from(pct) / 100;
                    let cap = window - 33_000;
                    let what = format!("{model} {setting:?} {pct}");
                    assert_eq!(pair.pct() == "100", target > cap, "{what}");
                    let point = compact_point(model, &on(pct, setting)).unwrap();
                    assert_eq!(point.at, target.min(cap), "{what}");
                    // What Claude computes from the pair lands on the target, or on its own cap.
                    let effective = window - 20_000;
                    let fires = (effective * ten_thousandths(pair.pct()) / 1_000_000)
                        .min(effective - 13_000);
                    if target <= cap {
                        assert!(
                            fires >= target && fires - target <= 1 + effective / 1_000_000,
                            "{what}: {fires} vs {target}"
                        );
                    } else {
                        assert_eq!(fires, cap, "{what}");
                    }
                }
            }
        }
    }

    #[test]
    fn pos_a_custom_or_unknown_model_of_version_4_is_limited_to_200k() {
        let pair = launch("claude-foo-4", 80, Model);
        assert_eq!((pair.window(), pair.pct()), (200_000, "88.8889"));
        assert_eq!(launch("claude-foo-4[1m]", 80, Model).window(), 1_000_000);
    }
}
