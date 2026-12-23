//! What the user removed from the list, and which rows that leaves out of it. A removal is a view
//! filter only: nothing that decides what a session is or what may be done with it reads it.

use std::collections::BTreeMap;

use nika_kernel::ids::{ProjectKey, SessionId};

use crate::features::index::domain::rows::Row;

/// The sessions and folders the user removed, each with the time of the removal in ms.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Removed {
    pub(crate) sessions: BTreeMap<SessionId, u64>,
    pub(crate) groups: BTreeMap<ProjectKey, u64>,
}

impl Row {
    /// Whether the list shows the row whatever was removed: it runs and has an agent of nika's.
    pub(crate) fn always_shown(&self) -> bool {
        self.live && self.wire.agent.is_some()
    }
}

impl Removed {
    /// Whether `row` is left out. `folder` is the key of its group when that group is a folder.
    /// A running agent of nika's is never left out. A folder's removal covers the sessions that
    /// had started by then, or, without a start, were last active by then.
    pub(crate) fn leaves_out(&self, row: &Row, folder: Option<&ProjectKey>) -> bool {
        if row.always_shown() {
            return false;
        }
        if self.sessions.contains_key(&row.wire.session)
            || (row.host_id.as_ref()).is_some_and(|host| self.sessions.contains_key(host))
        {
            return true;
        }
        let began = row.wire.started_at.or(row.wire.last_activity).unwrap_or(0);
        folder
            .and_then(|key| self.groups.get(key))
            .is_some_and(|&at| at >= began)
    }
}
