//! The ledgers of a period summed, with the estimated price of the tokens.
//!
//! One window for all: the hours of the buckets. Older hours and hours after the current one are
//! in no bucket, row, session count or cost.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use nika_kernel::ids::{KindName, ModelId, SessionId};
use nika_kernel::view::{GroupKey, UsageBucket, UsageGroup, UsagePeriod, UsageRow};

use crate::features::read::domain::ledger::{HOUR_MS, Ledger, Tokens};
use crate::features::read::domain::prices::{Price, price};

/// The most rows besides the one of the rest.
const ROWS_MAX: usize = 100;
const OTHER: (&str, &str) = ("other", "Other");
const NONE: &str = "none";

/// One agent nika started, as its own records have it.
#[derive(Debug, Clone)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 5 of E3.3 builds it from nika's records")
)]
pub(crate) struct AgentUse {
    pub(crate) session: SessionId,
    pub(crate) group: GroupKey,
    pub(crate) model: Option<ModelId>,
    pub(crate) kind: Option<KindName>,
    /// When it started, Unix milliseconds.
    pub(crate) from: u64,
    /// When it ended; `None` while it runs.
    pub(crate) to: Option<u64>,
}

/// The buckets and rows of a period.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 5 of E3.3 answers usage.summary from it")
)]
pub(crate) struct Summed {
    pub(crate) buckets: Vec<UsageBucket>,
    pub(crate) by: Vec<UsageRow>,
}

/// The hours of a period: `count` buckets of `width` hours that end with the current hour.
#[derive(Clone, Copy)]
struct Window {
    first: u64,
    width: u64,
    count: u64,
    now_ms: u64,
}

impl Window {
    fn of(period: UsagePeriod, now_ms: u64) -> Self {
        let (width, count) = match period {
            UsagePeriod::Day => (1, 24),
            UsagePeriod::Week => (24, 7),
            UsagePeriod::Month => (24, 30),
        };
        Self {
            first: (now_ms / HOUR_MS).saturating_sub(width * count - 1),
            width,
            count,
            now_ms,
        }
    }

    fn buckets(self) -> Vec<UsageBucket> {
        (0..self.count)
            .map(|place| UsageBucket {
                start: (self.first.saturating_add(place * self.width)).saturating_mul(HOUR_MS),
                input: 0,
                output: 0,
                cache_read: 0,
                cache_write: 0,
            })
            .collect()
    }

    /// The place of the bucket that holds `hour`, when one does.
    fn place(self, hour: u64) -> Option<usize> {
        if hour > self.now_ms / HOUR_MS {
            return None;
        }
        usize::try_from(hour.checked_sub(self.first)? / self.width).ok()
    }

    /// The milliseconds of a record that are inside the period; `None` when it is not in it.
    fn inside(self, agent: &AgentUse) -> Option<u64> {
        let start = self.first.saturating_mul(HOUR_MS);
        let to = agent.to.unwrap_or(self.now_ms);
        if to < agent.from || agent.from > self.now_ms {
            return None;
        }
        let end = to.min(self.now_ms);
        (end > start || agent.from >= start).then(|| end.saturating_sub(agent.from.max(start)))
    }
}

/// What is summed for one row.
#[derive(Default)]
struct Tally {
    label: String,
    tokens: Tokens,
    sessions: BTreeSet<SessionId>,
    ms: u64,
    /// In US dollars, not rounded; `None` while no model with a price was counted.
    cost: Option<f64>,
    /// Tokens of a model without a price were counted.
    unpriced: bool,
}

impl Tally {
    fn count(&mut self, tokens: Tokens, price: Option<&Price>) {
        self.tokens.add(tokens);
        match price {
            Some(price) => *self.cost.get_or_insert(0.0) += cost_of(tokens, price),
            None => self.unpriced |= tokens != Tokens::default(),
        }
    }

    fn merge(&mut self, more: Self) {
        self.tokens.add(more.tokens);
        self.sessions.extend(more.sessions);
        self.ms = self.ms.saturating_add(more.ms);
        if let Some(cost) = more.cost {
            *self.cost.get_or_insert(0.0) += cost;
        }
        self.unpriced |= more.unpriced;
    }

    fn total(&self) -> u128 {
        let tokens = self.tokens;
        [
            tokens.input,
            tokens.output,
            tokens.cache_read,
            tokens.cache_write,
        ]
        .into_iter()
        .map(u128::from)
        .sum()
    }

    fn row(self, key: String) -> UsageRow {
        UsageRow {
            key,
            label: self.label,
            input: self.tokens.input,
            output: self.tokens.output,
            cache_read: self.tokens.cache_read,
            cache_write: self.tokens.cache_write,
            sessions: u32::try_from(self.sessions.len()).unwrap_or(u32::MAX),
            agent_hours: two_decimals(float(self.ms) / float(HOUR_MS)),
            cost_est: self.cost.map(two_decimals),
            cost_complete: !self.unpriced,
        }
    }
}

/// A count as the factor of a price or a time: the last digits of a huge one do not matter.
#[expect(
    clippy::cast_precision_loss,
    reason = "only estimates are made from it"
)]
fn float(number: u64) -> f64 {
    number as f64
}

fn two_decimals(number: f64) -> f64 {
    (number * 100.0).round() / 100.0
}

fn cost_of(tokens: Tokens, price: &Price) -> f64 {
    (float(tokens.input) * price.input
        + float(tokens.output) * price.output
        + float(tokens.cache_read) * price.cache_read
        + float(tokens.cache_write) * price.cache_write)
        / 1_000_000.0
}

/// The key and label of the row that usage counts in. The names are clean already: a group's
/// name is kept only as `clean()` leaves it, and a model id and a kind are checked ids.
fn row_of(
    by: UsageGroup,
    group: &GroupKey,
    name: Option<&str>,
    model: Option<&ModelId>,
    kind: Option<&KindName>,
) -> (String, String) {
    let same = |key: &str| (key.to_owned(), key.to_owned());
    let none = |label: &str| (NONE.to_owned(), label.to_owned());
    match by {
        UsageGroup::Project => {
            let key = match group {
                GroupKey::Project(key) => key.as_str(),
                GroupKey::General => "general",
            };
            (key.to_owned(), name.unwrap_or(key).to_owned())
        }
        UsageGroup::Model => {
            model.map_or_else(|| none("No model recorded"), |model| same(model.as_str()))
        }
        UsageGroup::Kind => {
            kind.map_or_else(|| none("No kind recorded"), |kind| same(kind.as_str()))
        }
    }
}

/// The kind of each session: that of its record with the latest start, of equal ones the last.
fn kinds(agents: &[AgentUse]) -> BTreeMap<&SessionId, &AgentUse> {
    let mut latest: BTreeMap<&SessionId, &AgentUse> = BTreeMap::new();
    for agent in agents {
        let kept = latest.entry(&agent.session).or_insert(agent);
        if agent.from >= kept.from {
            *kept = agent;
        }
    }
    latest
}

struct Sum<'a> {
    window: Window,
    by: UsageGroup,
    prices: &'a [Price],
    buckets: Vec<UsageBucket>,
    rows: BTreeMap<String, Tally>,
}

impl Sum<'_> {
    fn tally(&mut self, (key, label): (String, String)) -> &mut Tally {
        self.rows.entry(key).or_insert_with(|| Tally {
            label,
            ..Tally::default()
        })
    }

    fn tokens(&mut self, groups: &[(GroupKey, String, Arc<Ledger>)], agents: &[AgentUse]) {
        let kinds = kinds(agents);
        for (group, name, ledger) in groups {
            for (file, usage) in &ledger.files {
                let kind = kinds
                    .get(&file.session)
                    .and_then(|agent| agent.kind.as_ref());
                for ((hour, model), &tokens) in &usage.hours {
                    let Some(place) = self.window.place(*hour) else {
                        continue;
                    };
                    if let Some(bucket) = self.buckets.get_mut(place) {
                        add_to(bucket, tokens);
                    }
                    let price = price(self.prices, model.as_str());
                    let row = row_of(self.by, group, Some(name), Some(model), kind);
                    let tally = self.tally(row);
                    tally.count(tokens, price);
                    tally.sessions.insert(file.session.clone());
                }
            }
        }
    }

    fn agents(&mut self, groups: &[(GroupKey, String, Arc<Ledger>)], agents: &[AgentUse]) {
        for agent in agents {
            let Some(ms) = self.window.inside(agent) else {
                continue;
            };
            let name = (groups.iter())
                .find(|(key, ..)| *key == agent.group)
                .map(|(_, name, _)| name.as_str());
            let (model, kind) = (agent.model.as_ref(), agent.kind.as_ref());
            let row = row_of(self.by, &agent.group, name, model, kind);
            let tally = self.tally(row);
            tally.ms = tally.ms.saturating_add(ms);
        }
    }
}

fn add_to(bucket: &mut UsageBucket, tokens: Tokens) {
    bucket.input = bucket.input.saturating_add(tokens.input);
    bucket.output = bucket.output.saturating_add(tokens.output);
    bucket.cache_read = bucket.cache_read.saturating_add(tokens.cache_read);
    bucket.cache_write = bucket.cache_write.saturating_add(tokens.cache_write);
}

/// Most tokens first, then by key; those past [`ROWS_MAX`] as one row at the end.
fn ranked(rows: BTreeMap<String, Tally>) -> Vec<UsageRow> {
    let mut rows: Vec<(String, Tally)> = rows.into_iter().collect();
    // The sort is stable, so equal totals stay in the order of the keys.
    rows.sort_by_key(|(_, tally)| Reverse(tally.total()));
    let rest = rows.split_off(rows.len().min(ROWS_MAX));
    let other = (!rest.is_empty()).then(|| {
        let mut other = Tally {
            label: OTHER.1.to_owned(),
            ..Tally::default()
        };
        for (_, tally) in rest {
            other.merge(tally);
        }
        (OTHER.0.to_owned(), other)
    });
    rows.into_iter()
        .chain(other)
        .map(|(key, tally)| tally.row(key))
        .collect()
}

/// The buckets of `period` up to `now_ms` and the rows `by` of them, from the ledger of each
/// group and from nika's records of its agents. A cost is at the list prices `prices`: an
/// estimate and a lower bound.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 5 of E3.3 answers usage.summary from it")
)]
pub(crate) fn summarize(
    groups: &[(GroupKey, String, Arc<Ledger>)],
    agents: &[AgentUse],
    prices: &[Price],
    period: UsagePeriod,
    by: UsageGroup,
    now_ms: u64,
) -> Summed {
    let window = Window::of(period, now_ms);
    let mut sum = Sum {
        window,
        by,
        prices,
        buckets: window.buckets(),
        rows: BTreeMap::new(),
    };
    sum.tokens(groups, agents);
    sum.agents(groups, agents);
    Summed {
        buckets: sum.buckets,
        by: ranked(sum.rows),
    }
}

#[cfg(test)]
mod tests;
