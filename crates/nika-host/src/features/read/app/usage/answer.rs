//! What is known of the usage, and `usage.summary` from it: the ledgers in memory summed, with
//! no wait for a refresh and no lock held while they are.

use std::sync::Arc;

use nika_kernel::view::{GroupKey, UsageGroup, UsagePeriod, UsageSummary};

use super::{UsageService, locked};
use crate::features::read::domain::UsageRecords;
use crate::features::read::domain::ledger::Ledger;
use crate::features::read::domain::prices::{PRICES, PRICES_OF};
use crate::features::read::domain::summary::{Summed, summarize};

/// What is known of the usage now.
#[derive(Clone, Default)]
pub(crate) struct UsageState {
    /// The ledger of each listed project, and of General, with the group's name; empty for one
    /// that did not load.
    pub(crate) groups: Vec<(GroupKey, String, Arc<Ledger>)>,
    /// When the last refresh ended, Unix milliseconds.
    pub(crate) as_of: Option<u64>,
    /// [`Refreshed::complete`](super::Refreshed::complete) of that refresh: of the transcripts
    /// that nika's index and subagent listing name. False from the moment a refresh takes
    /// something out of a ledger, or finds a group gone or new, until it ends.
    pub(crate) complete: bool,
}

impl UsageService {
    /// Takes the hours of nika's agents from `records`; without one there are none.
    pub(crate) fn with_records(mut self, records: Arc<dyn UsageRecords>) -> Self {
        self.records = Some(records);
        self
    }

    /// The ledgers as they are in memory.
    pub(crate) fn state(&self) -> UsageState {
        let held = locked(&self.held);
        let groups = held.groups.iter().map(|(key, name)| {
            let ledger = held.ledgers.get(key).cloned().unwrap_or_default();
            (key.clone(), name.clone(), ledger)
        });
        UsageState {
            groups: groups.collect(),
            as_of: held.as_of,
            complete: held.complete,
        }
    }

    /// The usage of `period` in rows `by`, from the ledgers as they are now. It starts a
    /// refresh when one is due, and does not wait for it.
    pub(crate) fn summary(self: &Arc<Self>, period: UsagePeriod, by: UsageGroup) -> UsageSummary {
        self.refresh_soon();
        let state = self.state();
        let records = self.records.as_ref();
        let agents = records.map_or_else(Vec::new, |records| records.agents());
        let now_ms = self.clock.unix_ms();
        let Summed { buckets, by } = summarize(&state.groups, &agents, PRICES, period, by, now_ms);
        UsageSummary {
            period,
            as_of: state.as_of,
            complete: state.complete,
            prices_of: PRICES_OF.to_owned(),
            buckets,
            by,
        }
    }
}
