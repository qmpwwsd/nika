//! What the app is shown: the wire shapes of the host's views (Decision D-12).
//!
//! Over 400 lines: the snapshot's shapes and their one wire test.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::{ProjectKey, SessionId, SubagentId};
use crate::proto::AgentRow;

mod extensions;
mod hidden;
mod history;
mod usage;

pub use extensions::*;
pub use hidden::*;
pub use history::*;
pub use usage::*;

/// The wire word of [`GroupKey::General`].
const GENERAL: &str = "general";

/// The group a session is listed under. On the wire it is the project's 16 characters or
/// `general`. The groups of projects come first, by key, and `General` last.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GroupKey {
    /// A registered project or a detected folder.
    Project(ProjectKey),
    /// The sessions that belong to no project.
    General,
}

impl Serialize for GroupKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::Project(key) => key.as_str(),
            Self::General => GENERAL,
        })
    }
}

impl<'de> Deserialize<'de> for GroupKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text == GENERAL {
            return Ok(Self::General);
        }
        ProjectKey::parse(&text)
            .map(Self::Project)
            .map_err(serde::de::Error::custom)
    }
}

/// The sessions the app is shown, by group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The groups, in the order they are shown.
    pub groups: Vec<Group>,
    /// The rows the user removed from the list.
    pub hidden: u32,
    /// The registry files that gave no session.
    pub skipped: u32,
    /// The rows left out to fit the answer's size.
    pub more: u32,
    /// Claude's session registry could be read.
    pub sessions_readable: bool,
    /// Claude's transcripts could be read.
    pub transcripts_readable: bool,
}

/// What a group is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupKind {
    /// A project the user added.
    Project,
    /// A folder or repository that sessions ran in.
    Folder,
    /// The sessions that belong to no project.
    General,
}

/// One group and its sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    /// The group's key.
    pub key: GroupKey,
    /// What it is.
    pub kind: GroupKind,
    /// Its name.
    pub name: String,
    /// Its folder, with `~` for the home folder.
    pub dir: Option<String>,
    /// The rows the user removed from this group.
    pub hidden: u32,
    /// Its sessions.
    pub sessions: Vec<SessionRow>,
}

/// What a session is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowState {
    /// It runs a turn.
    Working,
    /// It waits for input.
    Waiting,
    /// It runs and needs the user.
    Attention,
    /// It runs no more.
    Ended,
    /// The host started it and no file of Claude's shows it yet.
    Unseen,
}

/// One session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRow {
    /// Claude's session id.
    pub session: SessionId,
    /// The agent, when the host started it.
    pub agent: Option<AgentRow>,
    /// What it is doing.
    pub state: RowState,
    /// Why it needs the user.
    pub attention: Option<String>,
    /// nika could not check that its process is the recorded one.
    pub unverified: bool,
    /// The row's name.
    pub name: String,
    /// The title of the conversation.
    pub title: Option<String>,
    /// The model of the last reply.
    pub model: Option<ModelView>,
    /// How full the context is.
    pub context: Option<ContextView>,
    /// The folder it runs in, with `~` for the home folder.
    pub cwd: Option<String>,
    /// The worktree it runs in.
    pub worktree: Option<String>,
    /// The git branch.
    pub branch: Option<String>,
    /// Claude's version.
    pub version: Option<String>,
    /// When it started, Unix milliseconds.
    pub started_at: Option<u64>,
    /// When it last did something, Unix milliseconds.
    pub last_activity: Option<u64>,
    /// The last prompt.
    pub last_prompt: Option<String>,
    /// Who spoke last.
    pub last_turn: Option<TurnView>,
    /// The session's page on claude.ai.
    pub bridge_url: Option<String>,
    /// The report of a spawned agent.
    pub report: Option<ReportView>,
    /// The subagents shown.
    pub subagents: Vec<SubagentRow>,
    /// The subagents left out.
    pub subagents_more: u32,
    /// The terminals of the user's attached to the agent now.
    #[serde(default)]
    pub terminals: u32,
}

/// A model as a row shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelView {
    /// The model id.
    pub id: String,
    /// Its name for the user.
    pub label: String,
}

/// How full the context of a session is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextView {
    /// The tokens in it.
    pub tokens: u64,
    /// The tokens it can hold; `None` when the model is not known.
    pub window: Option<u64>,
    /// `tokens` of `window` in per cent, one decimal, not cut at 100.
    pub pct: Option<f64>,
    /// The tokens at which it compacts, when nika set that.
    pub compact_at: Option<u64>,
    /// What nika's compaction setting does for this session.
    pub compaction: CompactionState,
}

/// What nika's compaction setting does for a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompactionState {
    /// The setting is off.
    Off,
    /// The agent was started with it.
    On,
    /// nika did not start the session.
    None,
}

/// Who spoke last, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TurnView {
    /// Who.
    pub by: Speaker,
    /// When, Unix milliseconds.
    pub at: u64,
}

/// What the files of a spawned agent's report say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportView {
    /// The agent's name.
    pub name: String,
    /// The report's status line.
    pub status: Option<String>,
    /// The exit code.
    pub rc: Option<i32>,
    /// There is a report to read.
    pub has_file: bool,
}

/// One subagent of a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentRow {
    /// Its id.
    pub id: SubagentId,
    /// What kind of subagent it is.
    pub label: String,
    /// What it was asked to do.
    pub description: Option<String>,
    /// Its model.
    pub model: Option<String>,
    /// Whether it runs.
    pub state: SubagentState,
    /// When it last did something, Unix milliseconds.
    pub last_activity: Option<u64>,
}

/// Whether a subagent runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubagentState {
    /// It runs.
    Running,
    /// Its loop stopped.
    Finished,
    /// Its session ended before it did.
    Stopped,
}

/// Who spoke last in a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speaker {
    /// The person, or whatever wrote as the user.
    User,
    /// Claude.
    Assistant,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{AgentId, AgentName, ModelId};
    use crate::proto::AgentStatus;

    const KEY: &str = "2222222222222222";

    fn row() -> SessionRow {
        let session = SessionId::parse("11111111-1111-4111-8111-111111111111").unwrap();
        SessionRow {
            session,
            agent: Some(AgentRow {
                id: AgentId::from_bytes([0x11; 8]),
                project: ProjectKey::parse(KEY).unwrap(),
                name: AgentName::parse("demo").unwrap(),
                model: ModelId::parse("claude-haiku-5-5").unwrap(),
                status: AgentStatus::Working,
                reason: "running".to_owned(),
                since: 1,
            }),
            state: RowState::Working,
            attention: None,
            unverified: false,
            name: "demo".to_owned(),
            title: None,
            model: Some(ModelView {
                id: "claude-haiku-5-5".to_owned(),
                label: "Haiku 5.5".to_owned(),
            }),
            context: Some(ContextView {
                tokens: 160_000,
                window: Some(200_000),
                pct: Some(80.0),
                compact_at: None,
                compaction: CompactionState::None,
            }),
            cwd: Some("~/w/demo".to_owned()),
            worktree: None,
            branch: Some("main".to_owned()),
            version: None,
            started_at: Some(2),
            last_activity: Some(3),
            last_prompt: None,
            last_turn: Some(TurnView {
                by: Speaker::Assistant,
                at: 3,
            }),
            bridge_url: None,
            report: Some(ReportView {
                name: "rep".to_owned(),
                status: None,
                rc: Some(0),
                has_file: true,
            }),
            subagents: vec![SubagentRow {
                id: SubagentId::parse("a1").unwrap(),
                label: "scout".to_owned(),
                description: None,
                model: None,
                state: SubagentState::Running,
                last_activity: None,
            }],
            subagents_more: 0,
            terminals: 0,
        }
    }

    #[test]
    fn pos_an_old_row_without_the_field_reads_as_none() {
        let mut old = serde_json::to_value(row()).unwrap();
        assert!(old.as_object_mut().unwrap().remove("terminals").is_some());

        let read: SessionRow = serde_json::from_value(old).unwrap();

        assert_eq!(read.terminals, 0);
    }

    #[test]
    fn pos_a_row_with_an_unknown_field_still_parses() {
        let mut newer = serde_json::to_value(row()).unwrap();
        newer["later"] = 1.into();

        assert!(serde_json::from_value::<SessionRow>(newer).is_ok());
    }

    #[test]
    fn pos_a_snapshot_survives_the_wire() {
        let snapshot = Snapshot {
            groups: vec![Group {
                key: GroupKey::General,
                kind: GroupKind::General,
                name: "general".to_owned(),
                dir: None,
                hidden: 0,
                sessions: vec![row()],
            }],
            hidden: 0,
            skipped: 1,
            more: 2,
            sessions_readable: true,
            transcripts_readable: false,
        };

        let text = serde_json::to_string(&snapshot).unwrap();

        assert_eq!(serde_json::from_str::<Snapshot>(&text).unwrap(), snapshot);
        for part in [
            r#""kind":"general""#,
            r#""state":"working""#,
            r#""state":"running""#,
            r#""compaction":"none""#,
            r#""attention":null"#,
            r#""dir":null"#,
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
    }

    #[test]
    fn pos_group_keys_on_the_wire() {
        for (key, word) in [
            (
                GroupKey::Project(ProjectKey::parse(KEY).unwrap()),
                "\"2222222222222222\"",
            ),
            (GroupKey::General, "\"general\""),
        ] {
            assert_eq!(serde_json::to_string(&key).unwrap(), word);
            assert_eq!(serde_json::from_str::<GroupKey>(word).unwrap(), key);
        }
    }

    #[test]
    fn pos_the_general_group_key_is_ordered_last() {
        let last = GroupKey::Project(ProjectKey::parse("zzzzzzzzzzzzzzzz").unwrap());
        let first = GroupKey::Project(ProjectKey::parse("0000000000000000").unwrap());

        assert!(first < last);
        assert!(last < GroupKey::General);
    }

    #[test]
    fn neg_other_group_keys_do_not_parse() {
        for word in ["\"General\"", "\"\"", "\"222222222222222\"", "null"] {
            assert!(serde_json::from_str::<GroupKey>(word).is_err(), "{word}");
        }
    }

    #[test]
    fn pos_a_speaker_is_one_lower_case_word_on_the_wire() {
        for (speaker, word) in [
            (Speaker::User, "\"user\""),
            (Speaker::Assistant, "\"assistant\""),
        ] {
            assert_eq!(serde_json::to_string(&speaker).unwrap(), word);
            assert_eq!(serde_json::from_str::<Speaker>(word).unwrap(), speaker);
        }
    }

    #[test]
    fn neg_another_word_is_no_speaker() {
        for word in ["\"User\"", "\"system\"", "\"\""] {
            assert!(serde_json::from_str::<Speaker>(word).is_err(), "{word}");
        }
    }
}
