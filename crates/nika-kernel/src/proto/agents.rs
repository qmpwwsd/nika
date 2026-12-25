//! The agents in the `data` of `status`.

use serde::{Deserialize, Serialize};

use crate::ids::{AgentId, AgentName, ModelId, ProjectKey};

/// How an agent is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentStatus {
    /// It is running a turn.
    Working,
    /// It waits for the user or another agent.
    Waiting,
    /// Its session ended.
    Ended,
    /// It stopped with a failure.
    Failed,
}

/// One agent in the `data` of `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRow {
    /// The id the host gave the agent.
    pub id: AgentId,
    /// The project the agent belongs to.
    pub project: ProjectKey,
    /// The agent's name.
    pub name: AgentName,
    /// The model the agent runs.
    pub model: ModelId,
    /// How the agent is doing.
    pub status: AgentStatus,
    /// Why it is in that status, in words for the user.
    pub reason: String,
    /// When it entered that status, in Unix milliseconds.
    pub since: u64,
}

/// The `data` of the answer to `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusData {
    /// The agents the host knows.
    pub agents: Vec<AgentRow>,
}
