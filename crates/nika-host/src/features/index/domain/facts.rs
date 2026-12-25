//! What Claude's files and the host's own records say, in the index's own words: a domain may not
//! name `nika_claude`, so Task 8's adapter converts into these.
//!
//! Every `String` here is raw text that an agent can write.

use std::collections::{BTreeMap, BTreeSet};

use nika_kernel::ids::{AgentId, ModelId, SessionId};
use nika_kernel::view::{SubagentRow, TurnView};

use crate::features::sessions::OwnedSession;

/// A registry entry whose process lives.
///
/// The order is only used to keep one of two entries of a session, whatever order they came in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Live {
    pub(crate) session: SessionId,
    pub(crate) cwd: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) status: Option<String>,
    pub(crate) job: Option<String>,
    pub(crate) parked_job: Option<String>,
    pub(crate) version: Option<String>,
    pub(crate) bridge: Option<String>,
    pub(crate) name_by_user: bool,
    pub(crate) background: bool,
    pub(crate) unverified: bool,
    pub(crate) started_at: Option<u64>,
    pub(crate) updated_at: Option<u64>,
}

/// A transcript.
#[derive(Debug, Clone)]
pub(crate) struct Seen {
    pub(crate) session: SessionId,
    pub(crate) mtime_ms: u64,
    pub(crate) facts: SeenFacts,
}

/// What a transcript says, as `nika_claude::transcript::Facts` holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SeenFacts {
    pub(crate) cwd: Option<String>,
    pub(crate) git_branch: Option<String>,
    pub(crate) version: Option<String>,
    pub(crate) ai_title: Option<String>,
    pub(crate) custom_title: Option<String>,
    pub(crate) last_prompt: Option<String>,
    pub(crate) bridge: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) started_at: Option<u64>,
    pub(crate) last_at: Option<u64>,
    pub(crate) has_conversation: bool,
    pub(crate) context: Option<SeenContext>,
    pub(crate) last_turn: Option<TurnView>,
}

/// How full a context is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SeenContext {
    pub(crate) tokens: u64,
    pub(crate) model: Option<ModelId>,
}

/// A subagent and whether its loop stopped. The `state` of `row` is not read.
#[derive(Debug, Clone)]
pub(crate) struct Sub {
    pub(crate) row: SubagentRow,
    pub(crate) finished: bool,
}

/// The report files of a spawned agent.
#[derive(Debug, Clone)]
pub(crate) struct Reported {
    pub(crate) name: String,
    pub(crate) status: Option<String>,
    pub(crate) rc: Option<i32>,
    pub(crate) has_file: bool,
}

/// Everything that `merge` joins.
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    pub(crate) live: Vec<Live>,
    pub(crate) seen: Vec<Seen>,
    pub(crate) subs: BTreeMap<SessionId, Vec<Sub>>,
    pub(crate) reports: BTreeMap<SessionId, Reported>,
    pub(crate) owned: Vec<OwnedSession>,
    /// The agents that had ended or failed before the read of Claude's files began, so what that
    /// read says of their sessions is newer than their end.
    pub(crate) ended_before_read: BTreeSet<AgentId>,
    /// The sessions nika started as General.
    pub(crate) general: BTreeSet<SessionId>,
}

/// Values that set only what a test names.
#[cfg(test)]
pub(crate) mod builders {
    use nika_kernel::ids::{AgentId, AgentName, ModelId, ProjectKey, SessionId};
    use nika_kernel::proto::{AgentRow, AgentStatus};

    use std::path::PathBuf;

    use super::{Live, Seen, SeenFacts};
    use crate::features::index::domain::folders::Place;
    use crate::features::sessions::OwnedSession;

    /// A key that differs for each of the few folders used in tests.
    pub(crate) fn key(text: &str) -> ProjectKey {
        let digest = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
            (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        ProjectKey::from_digest(digest.to_be_bytes())
    }

    /// The place of a folder: below `/w/demo/` it is the repository `/w/demo`, else the folder
    /// itself. No folder is unknown.
    pub(crate) fn place(cwd: Option<&str>) -> Place {
        let root = cwd.map(|cwd| {
            if cwd.starts_with("/w/demo/") {
                "/w/demo"
            } else {
                cwd
            }
        });
        Place {
            key: key(root.unwrap_or("")),
            label: root
                .and_then(|root| root.rsplit('/').next())
                .unwrap_or("(unknown)")
                .to_owned(),
            root: root.map(PathBuf::from),
            worktree: None,
        }
    }

    pub(crate) const S1: &str = "11111111-1111-4111-8111-111111111111";
    pub(crate) const S2: &str = "22222222-2222-4222-8222-222222222222";
    pub(crate) const S3: &str = "33333333-3333-4333-8333-333333333333";
    pub(crate) const NOW: u64 = 1_800_000_000_000;

    pub(crate) fn id(text: &str) -> SessionId {
        SessionId::parse(text).unwrap()
    }

    pub(crate) fn live(session: &str) -> Live {
        Live {
            session: id(session),
            cwd: None,
            name: None,
            status: Some("idle".to_owned()),
            job: None,
            parked_job: None,
            version: None,
            bridge: None,
            name_by_user: false,
            background: false,
            unverified: false,
            started_at: None,
            updated_at: None,
        }
    }

    /// A transcript with a conversation, written at [`NOW`].
    pub(crate) fn seen(session: &str) -> Seen {
        Seen {
            session: id(session),
            mtime_ms: NOW,
            facts: SeenFacts {
                has_conversation: true,
                ..SeenFacts::default()
            },
        }
    }

    /// A working agent `demo` of the project `2222222222222222`.
    pub(crate) fn owned(session: &str) -> OwnedSession {
        OwnedSession {
            row: AgentRow {
                id: AgentId::from_bytes([0x11; 8]),
                project: ProjectKey::parse("2222222222222222").unwrap(),
                name: AgentName::parse("demo").unwrap(),
                model: ModelId::parse("claude-haiku-5-5").unwrap(),
                status: AgentStatus::Working,
                reason: "running".to_owned(),
                since: NOW,
            },
            session: id(session),
            needs_you: false,
            terminals: 0,
        }
    }
}
