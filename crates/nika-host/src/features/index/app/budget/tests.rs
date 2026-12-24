use std::collections::BTreeSet;

use nika_kernel::ids::SessionId;
use nika_kernel::view::{GroupKey, SessionRow, Snapshot};

use super::super::SNAPSHOT_MAX;
use super::{fit, size};
use crate::features::index::domain::facts::Facts;
use crate::features::index::domain::facts::builders::{NOW, S1, id, key, owned, place};
use crate::features::index::domain::groups::new_group;
use crate::features::index::domain::rows::merge;
use crate::features::settings::Compaction;

fn numbered(number: u32) -> SessionId {
    id(&format!("{number:08x}-1111-4111-8111-111111111111"))
}

/// The row of an agent with a title that makes it about 1 KB.
fn owned_row() -> SessionRow {
    let facts = Facts {
        owned: vec![owned(S1)],
        ..Facts::default()
    };
    let mut row = merge(&facts, NOW, &Compaction::default(), None, &place)
        .remove(0)
        .wire;
    row.title = Some("t".repeat(600));
    row
}

#[test]
fn neg_owned_live_rows_over_the_budget_leave_last_and_are_counted() {
    let row = owned_row();
    assert!((900..1_500).contains(&size(&row)), "{}", size(&row));
    let group = GroupKey::Project(key("/w/demo"));
    let mut group = new_group(group, &place(Some("/w/demo")), None);
    // The higher the number, the longer ago: the last activity decides, not the id.
    group.sessions = (0..1_500_u32)
        .map(|n| SessionRow {
            session: numbered(n),
            last_activity: Some(NOW - u64::from(n)),
            ..row.clone()
        })
        .collect();
    let live: BTreeSet<SessionId> = (0..1_500).map(numbered).collect();
    let mut snapshot = Snapshot {
        groups: vec![group],
        hidden: 0,
        skipped: 0,
        more: 0,
        sessions_readable: true,
        transcripts_readable: true,
    };

    fit(&mut snapshot, &live);

    assert!(size(&snapshot) <= SNAPSHOT_MAX);
    assert!(snapshot.more > 0);
    let kept: Vec<_> = snapshot.groups[0]
        .sessions
        .iter()
        .map(|row| row.session.clone())
        .collect();
    assert_eq!(kept.len() + usize::try_from(snapshot.more).unwrap(), 1_500);
    // What is kept is the most recently active.
    let count = u32::try_from(kept.len()).unwrap();
    assert_eq!(kept, (0..count).map(numbered).collect::<Vec<_>>());
}
