//! The size budget of a snapshot: what is left out until the list fits one frame.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use nika_kernel::ids::SessionId;
use nika_kernel::view::{GroupKind, SessionRow, Snapshot};

use super::SNAPSHOT_MAX;

/// Makes `snapshot` encode to at most [`SNAPSHOT_MAX`] bytes, taking in this order until it
/// does: the rows of sessions not in `live`; the subagents of the rows left, each counted in its
/// row's `subagents_more`; the rows no agent owns; the rows left, which are live rows of agents.
/// Within each step the least recently active goes first. Each row left out counts in `more`.
pub(super) fn fit(snapshot: &mut Snapshot, live: &BTreeSet<SessionId>) {
    // Most snapshots fit, and the ticker asks once a second: one encoding, not one per step.
    if size(snapshot) <= SNAPSHOT_MAX {
        return;
    }
    drop_rows(snapshot, |row| !live.contains(&row.session));
    empty_subagents(snapshot);
    drop_rows(snapshot, |row| row.agent.is_none());
    // A frame over the limit would cut the app off altogether.
    drop_rows(snapshot, |_| true);
}

/// The bytes of `value` as the app gets it.
fn size<T: serde::Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(0, |bytes| bytes.len())
}

/// The order rows are taken in: the least recently active first.
fn older(a: &SessionRow, b: &SessionRow) -> Ordering {
    (a.last_activity, &b.session).cmp(&(b.last_activity, &a.session))
}

/// Empties the subagents of rows, the oldest first, while `snapshot` is too big.
fn empty_subagents(snapshot: &mut Snapshot) {
    loop {
        let excess = size(snapshot).saturating_sub(SNAPSHOT_MAX);
        let groups = snapshot.groups.iter_mut();
        let mut rows: Vec<&mut SessionRow> = groups
            .flat_map(|group| &mut group.sessions)
            .filter(|row| !row.subagents.is_empty())
            .collect();
        if excess == 0 || rows.is_empty() {
            return;
        }
        rows.sort_by(|a, b| older(a, b));
        let mut freed = 0;
        for row in rows {
            if freed >= excess {
                break;
            }
            // Less the brackets that stay.
            freed += size(&row.subagents).saturating_sub(2);
            let count = u32::try_from(row.subagents.len()).unwrap_or(u32::MAX);
            row.subagents_more = row.subagents_more.saturating_add(count);
            row.subagents.clear();
        }
    }
}

/// Leaves out rows that `may` go, the oldest first, while `snapshot` is too big, and then the
/// groups that are no project and have no row left.
fn drop_rows(snapshot: &mut Snapshot, may: impl Fn(&SessionRow) -> bool) {
    loop {
        let excess = size(snapshot).saturating_sub(SNAPSHOT_MAX);
        if excess == 0 {
            return;
        }
        let rows = snapshot.groups.iter().flat_map(|group| &group.sessions);
        let mut candidates: Vec<_> = rows.filter(|row| may(row)).collect();
        candidates.sort_by(|a, b| older(a, b));
        let mut freed = 0;
        let dropped: BTreeSet<SessionId> = candidates
            .into_iter()
            .take_while(|row| {
                let needed = freed < excess;
                // The row and its comma.
                freed += size(row) + 1;
                needed
            })
            .map(|row| row.session.clone())
            .collect();
        if dropped.is_empty() {
            return;
        }
        for group in &mut snapshot.groups {
            group.sessions.retain(|row| !dropped.contains(&row.session));
        }
        snapshot
            .groups
            .retain(|group| group.kind == GroupKind::Project || !group.sessions.is_empty());
        let count = u32::try_from(dropped.len()).unwrap_or(u32::MAX);
        snapshot.more = snapshot.more.saturating_add(count);
    }
}

#[cfg(test)]
mod tests;
