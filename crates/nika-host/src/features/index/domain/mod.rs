//! What a session's folder says about its project, and the join of what the host and Claude's
//! files say: pure values and rules.

mod background;
pub(crate) mod facts;
pub(crate) mod folders;
pub(crate) mod groups;
pub(crate) mod removed;
pub(crate) mod rows;
pub(crate) mod sources;

use std::fmt;
use std::path::PathBuf;

/// The report of a spawned agent, as the index listed it: a path never comes from a request
/// (rule 5).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ReportFile {
    /// The agent's name.
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

// By hand, so that the path reaches no log.
impl fmt::Debug for ReportFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReportFile")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}
