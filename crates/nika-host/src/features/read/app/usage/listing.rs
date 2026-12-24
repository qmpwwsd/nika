//! What each group lists now: what moved out of a ledger, and what is to be read.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::Arc;

use super::{FILE_AGE, Group, Planned, Round, UsageService, locked};
use crate::features::read::domain::UsageFile;
use crate::features::read::domain::ledger::{Next, UsageKey};

/// The transcripts of one group.
pub(super) type Listed = BTreeMap<UsageKey, UsageFile>;

/// Whether a transcript changed at `mtime_ms` is young enough to be read at `now_ms`.
fn is_young(mtime_ms: u64, now_ms: u64) -> bool {
    u128::from(now_ms.saturating_sub(mtime_ms)) <= FILE_AGE.as_millis()
}

/// Leaves each transcript in one of `lists` only: one listed in two, because it moved during the
/// listing, stays where its time is the newer, of equal times in the later list.
pub(super) fn one_group_each(lists: &mut [Listed]) {
    let mut best: BTreeMap<UsageKey, (u64, usize)> = BTreeMap::new();
    for (place, list) in lists.iter().enumerate() {
        for (key, file) in list {
            let here = (file.mtime_ms, place);
            let kept = best.entry(key.clone()).or_insert(here);
            *kept = here.max(*kept);
        }
    }
    for (place, list) in lists.iter_mut().enumerate() {
        list.retain(|key, _| best.get(key).is_some_and(|&(_, at)| at == place));
    }
}

impl UsageService {
    /// The transcripts of each of `groups`, in their order. One listed twice is in there once.
    /// The round is not complete when a transcript of the last 30 days may be missing.
    pub(super) fn list(&self, groups: &[Group], round: &mut Round) -> Vec<Listed> {
        groups
            .iter()
            .map(|group| {
                let (of, gaps) = self.index.transcripts_of(&group.key);
                let (files, whole) = self.files.list(&of);
                let young = |at| is_young(at, round.now_ms);
                if !whole || gaps.unlisted || gaps.refused.is_some_and(young) {
                    round.done.complete = false;
                }
                files
                    .into_iter()
                    .map(|file| (file.key.clone(), file))
                    .collect()
            })
            .collect()
    }

    /// Takes out of each ledger the transcripts that another group lists now, so that each is
    /// counted in one group only. A group whose ledger did not load is not one of `groups`.
    pub(super) fn drop_moved(&self, groups: &mut [Group], listed: &[Listed]) {
        for (place, group) in groups.iter_mut().enumerate() {
            let elsewhere = |key: &UsageKey| {
                let mut others = listed.iter().enumerate().filter(|(at, _)| *at != place);
                others.any(|(_, files)| files.contains_key(key))
            };
            // A tail that waited here is read again if its transcript comes back.
            let mine = &group.key;
            let waiting_elsewhere = |at: &(_, UsageKey)| at.0 == *mine && elsewhere(&at.1);
            (locked(&self.held).waiting).retain(|at, _| !waiting_elsewhere(at));
            if !group.ledger.files.keys().any(elsewhere) {
                continue;
            }
            let ledger = Arc::make_mut(&mut group.ledger);
            ledger.files.retain(|key, _| !elsewhere(key));
            group.changed = true;
            // Before the ledger without them is in memory; the end of the refresh decides anew.
            locked(&self.held).complete = false;
            self.publish(group);
        }
    }

    /// The transcripts with something new, the newest first over all groups.
    pub(super) fn plan(
        &self,
        groups: &mut [Group],
        listed: Vec<Listed>,
        now_ms: u64,
    ) -> Vec<Planned> {
        let mut planned = Vec::new();
        for (place, (group, listed)) in groups.iter_mut().zip(listed).enumerate() {
            let held = locked(&self.held);
            for (key, file) in listed {
                let seen = (file.size, file.mtime_ms);
                if !is_young(file.mtime_ms, now_ms)
                    || held.waiting.get(&(group.key.clone(), key.clone())) == Some(&seen)
                    || group.ledger.next(&key, file.size, file.mtime_ms) == Next::Skip
                {
                    continue;
                }
                group.left += 1;
                planned.push(Planned { group: place, file });
            }
        }
        planned.sort_by(|a, b| {
            let order = |one: &Planned| (Reverse(one.file.mtime_ms), one.file.key.clone());
            order(a).cmp(&order(b))
        });
        planned
    }
}
