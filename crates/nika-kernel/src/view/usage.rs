//! The wire shapes of `usage.summary`: tokens and their estimated price over a period.

use serde::{Deserialize, Serialize};

/// How far back a summary goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UsagePeriod {
    /// The last 24 hours, by the hour.
    #[serde(rename = "24h")]
    Day,
    /// The last 7 days, by 24 hours.
    #[serde(rename = "7d")]
    Week,
    /// The last 30 days, by 24 hours.
    #[serde(rename = "30d")]
    Month,
}

/// What the rows of a summary are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UsageGroup {
    /// A row for each group of sessions.
    Project,
    /// A row for each model.
    Model,
    /// A row for each kind of agent.
    Kind,
}

/// The usage of a period.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageSummary {
    /// The period asked for.
    pub period: UsagePeriod,
    /// When the last refresh ended, Unix milliseconds.
    pub as_of: Option<u64>,
    /// `false` when the last refresh left transcripts to read, could not list a folder of them
    /// or could not open a recent one, and while a refresh that took entries out, or met a
    /// changed list of groups, has not ended. It speaks of the transcripts nika's index lists.
    pub complete: bool,
    /// The date and source of the list prices the costs are estimated from.
    pub prices_of: String,
    /// The tokens over time, oldest first.
    pub buckets: Vec<UsageBucket>,
    /// The rows, most tokens first.
    pub by: Vec<UsageRow>,
}

/// The tokens of one hour, or of 24.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageBucket {
    /// Its first moment, Unix milliseconds.
    pub start: u64,
    /// Input tokens.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Tokens read from the cache.
    pub cache_read: u64,
    /// Tokens written to the cache.
    pub cache_write: u64,
}

/// The usage of one group, model or kind, or of the rest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageRow {
    /// The group's key, the model id or the kind; `_none` without one, `_other` for the rest.
    /// No kind can be one of these two: its name starts with a letter or a digit.
    pub key: String,
    /// Its name for the user.
    pub label: String,
    /// Input tokens.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Tokens read from the cache.
    pub cache_read: u64,
    /// Tokens written to the cache.
    pub cache_write: u64,
    /// The sessions with usage in the period; a subagent counts for its session.
    pub sessions: u32,
    /// The hours its agents ran in the period.
    pub agent_hours: f64,
    /// An estimate at list price in US dollars. It is priced low: a long prompt of Haiku 5.5
    /// is counted at the price of a short one, and every cache write at the 5-minute rate. A
    /// message counted twice raises it. `None` when no model of the row has a price.
    pub cost_est: Option<f64>,
    /// Every model with tokens in the row has a price.
    pub cost_complete: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary() -> UsageSummary {
        UsageSummary {
            period: UsagePeriod::Day,
            as_of: None,
            complete: true,
            prices_of: "list".to_owned(),
            buckets: vec![UsageBucket {
                start: 3_600_000,
                input: 1,
                output: 2,
                cache_read: 3,
                cache_write: 4,
            }],
            by: vec![UsageRow {
                key: "general".to_owned(),
                label: "general".to_owned(),
                input: 1,
                output: 2,
                cache_read: 3,
                cache_write: 4,
                sessions: 1,
                agent_hours: 0.5,
                cost_est: None,
                cost_complete: false,
            }],
        }
    }

    #[test]
    fn pos_periods_and_groupings_are_their_words_on_the_wire() {
        for (period, word) in [
            (UsagePeriod::Day, "\"24h\""),
            (UsagePeriod::Week, "\"7d\""),
            (UsagePeriod::Month, "\"30d\""),
        ] {
            assert_eq!(serde_json::to_string(&period).unwrap(), word);
            assert_eq!(serde_json::from_str::<UsagePeriod>(word).unwrap(), period);
        }
        for (by, word) in [
            (UsageGroup::Project, "\"project\""),
            (UsageGroup::Model, "\"model\""),
            (UsageGroup::Kind, "\"kind\""),
        ] {
            assert_eq!(serde_json::to_string(&by).unwrap(), word);
            assert_eq!(serde_json::from_str::<UsageGroup>(word).unwrap(), by);
        }
    }

    #[test]
    fn pos_a_summary_has_these_fields_on_the_wire() {
        let value = serde_json::to_value(summary()).unwrap();

        assert_eq!(
            value,
            serde_json::json!({
                "period": "24h",
                "as_of": null,
                "complete": true,
                "prices_of": "list",
                "buckets": [{
                    "start": 3_600_000, "input": 1, "output": 2,
                    "cache_read": 3, "cache_write": 4,
                }],
                "by": [{
                    "key": "general", "label": "general", "input": 1, "output": 2,
                    "cache_read": 3, "cache_write": 4, "sessions": 1, "agent_hours": 0.5,
                    "cost_est": null, "cost_complete": false,
                }],
            })
        );
        assert_eq!(
            serde_json::from_value::<UsageSummary>(value).unwrap(),
            summary()
        );
    }

    #[test]
    fn neg_other_words_are_no_period_and_no_grouping() {
        for word in ["\"day\"", "\"1d\"", "\"\""] {
            assert!(serde_json::from_str::<UsagePeriod>(word).is_err(), "{word}");
        }
        assert!(serde_json::from_str::<UsageGroup>("\"Project\"").is_err());
    }
}
