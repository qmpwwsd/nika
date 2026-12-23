//! What `hidden.list` answers: what the user removed from the list, newest first. A text nika
//! cannot tell is `null`. Nothing holds a path: a folder is shown short, with `~` for home.

use serde::{Deserialize, Serialize};

use crate::ids::{ProjectKey, SessionId};

/// The removed sessions and folders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiddenList {
    /// The sessions removed last.
    pub sessions: Vec<HiddenSession>,
    /// The folders removed last.
    pub groups: Vec<HiddenGroup>,
    /// The removed sessions not in `sessions`.
    pub sessions_more: u32,
    /// The removed folders not in `groups`.
    pub groups_more: u32,
}

/// A removed session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiddenSession {
    /// The session.
    pub session: SessionId,
    /// When it was removed, Unix milliseconds.
    pub at: u64,
    /// Its name.
    pub name: Option<String>,
    /// The name of the group it is in.
    pub project: Option<String>,
}

/// A removed folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiddenGroup {
    /// Its key.
    pub group: ProjectKey,
    /// When it was removed, Unix milliseconds.
    pub at: u64,
    /// Its name.
    pub name: Option<String>,
    /// The folder, as it is shown.
    pub dir: Option<String>,
}
