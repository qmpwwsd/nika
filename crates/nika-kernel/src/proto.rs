//! The wire types of the host channel.
//!
//! Every frame (see [`crate::frame`]) holds one JSON message. A client sends a [`Request`] and the
//! host answers it with an [`Answer`] of the same `id`; the host may also push an [`Event`]. The
//! first request of a connection is `hello`: an ordinary [`Request`] with `op` `hello` and
//! [`HelloArgs`] as its `args`, answered with a [`HelloReply`] as the `data` of an [`Answer::Ok`].
//!
//! What a client sends is strict: an object with a field that [`Request`] or [`HelloArgs`] does
//! not know is refused. Their derived readers also take a JSON array of the fields in order, so
//! the host checks the shape itself and refuses a frame, or the `args` of a `hello`, that is not
//! an object. What the host sends is read loosely: a newer minor version of the protocol may add
//! a field, and [`check_major`] lets an older client talk to it, so the readers of an [`Answer`],
//! an [`Event`] and the types inside them skip a field they do not know. A value that has a type
//! of this crate (an id, a token, a model) is checked when it is read, as in [`crate::ids`].

use serde::de::Error as _;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::error::ErrorBody;
use crate::ids::{AgentId, AgentName, AgentToken, ProjectKey};

mod agents;

pub use agents::{AgentRow, AgentStatus, StatusData};

/// The version of the shape of a [`Request`] (its `v`). Only this one is spoken.
pub const REQUEST_VERSION: u8 = 1;

/// The `reason` of the error that answers a `hello` of another major protocol; a client tells
/// that refusal from any other by it.
pub const PROTO_REASON: &str = "proto";

/// The version of the protocol: major, then minor. A change that older clients cannot ignore
/// raises the major; an added field or op raises the minor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Proto(pub u16, pub u16);

/// The protocol this build speaks.
pub const PROTO: Proto = Proto(1, 0);

/// Whether a client of protocol `client` can talk to a host of protocol `host`: their majors
/// are the same. Minors may differ, because a minor only adds.
#[must_use]
pub const fn check_major(client: Proto, host: Proto) -> bool {
    client.0 == host.0
}

/// Reads a [`Request::v`] and accepts only [`REQUEST_VERSION`].
fn request_version<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    let version = u8::deserialize(deserializer)?;
    if version == REQUEST_VERSION {
        Ok(version)
    } else {
        Err(D::Error::custom(format_args!(
            "unsupported request version (only version {REQUEST_VERSION} is spoken)"
        )))
    }
}

/// What a client asks of the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// The shape version of the request: always 1.
    #[serde(deserialize_with = "request_version")]
    pub v: u8,
    /// The number the answer carries back, chosen by the client.
    pub id: u32,
    /// The name of the operation, for example `ping`. The host maps it with
    /// [`OpName::parse`](crate::ops::OpName::parse); a name it does not know is its to refuse.
    pub op: String,
    /// What the operation needs; its shape belongs to the op.
    pub args: Value,
}

impl Request {
    /// A request of the current shape version.
    #[must_use]
    pub fn new(id: u32, op: impl Into<String>, args: Value) -> Self {
        Self {
            v: REQUEST_VERSION,
            id,
            op: op.into(),
            args,
        }
    }
}

/// The host's reply to one [`Request`]: `data` when it worked, `err` when it did not.
///
/// On the wire the two read `{"id":7,"ok":true,"data":…}` and `{"id":7,"ok":false,"err":…}`. An
/// answer with both fields, or with the one that does not match `ok`, is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The request worked.
    Ok {
        /// The `id` of the request.
        id: u32,
        /// The result; its shape belongs to the op, and it may be `null`.
        data: Value,
    },
    /// The request failed.
    Err {
        /// The `id` of the request.
        id: u32,
        /// What went wrong.
        err: ErrorBody,
    },
}

impl Serialize for Answer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut answer = serializer.serialize_struct("Answer", 3)?;
        match self {
            Self::Ok { id, data } => {
                answer.serialize_field("id", id)?;
                answer.serialize_field("ok", &true)?;
                answer.serialize_field("data", data)?;
            }
            Self::Err { id, err } => {
                answer.serialize_field("id", id)?;
                answer.serialize_field("ok", &false)?;
                answer.serialize_field("err", err)?;
            }
        }
        answer.end()
    }
}

/// An answer as it is on the wire, before the check that `ok` matches the field it carries.
#[derive(Deserialize)]
struct RawAnswer {
    id: u32,
    ok: bool,
    #[serde(default, deserialize_with = "present")]
    data: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    err: Option<ErrorBody>,
}

/// Reads a field that is there as `Some`, so that `null` is a value (`Some(Value::Null)`) and not
/// the same as no field at all. A missing field takes `#[serde(default)]`, which is `None`.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

impl<'de> Deserialize<'de> for Answer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let RawAnswer { id, ok, data, err } = RawAnswer::deserialize(deserializer)?;
        match (ok, data, err) {
            (true, Some(data), None) => Ok(Self::Ok { id, data }),
            (false, None, Some(err)) => Ok(Self::Err { id, err }),
            _ => Err(D::Error::custom(
                "an answer holds `data` when ok and `err` when not, and never both",
            )),
        }
    }
}

/// Something the host tells a client on its own, not in answer to a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// The name of the event.
    pub ev: String,
    /// The number of the event, rising with each one the host sends on the connection.
    pub seq: u64,
    /// What the event carries; its shape belongs to the event.
    pub data: Value,
}

/// What a client can subscribe to. Its name on the wire is the `ev` of the events it brings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Topic {
    /// The list of agents and sessions.
    Agents,
    /// The terminals that came and went, as an [`ActivityWindow`].
    Activity,
}

impl Topic {
    /// Every topic, in the order they are declared.
    pub const ALL: [Self; 2] = [Self::Agents, Self::Activity];

    /// The wire name, for example `agents`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Agents => "agents",
            Self::Activity => "activity",
        }
    }
}

/// The most items an [`ActivityWindow`] holds.
pub const ACTIVITY_WINDOW: usize = 50;

/// The latest activity items, oldest first, at most [`ACTIVITY_WINDOW`]. It is the data of an
/// `activity` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityWindow {
    /// The items.
    pub items: Vec<ActivityItem>,
}

/// One thing that happened to an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityItem {
    /// Its number: each item is one more than the one before it.
    pub seq: u64,
    /// When, Unix milliseconds.
    pub at: u64,
    /// What happened.
    pub kind: ActivityKind,
    /// The agent.
    pub agent: AgentId,
    /// The agent's project.
    pub project: ProjectKey,
    /// The agent's name.
    pub name: AgentName,
}

/// What happened to an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    /// A terminal of the user's attached.
    Attached,
    /// An attached terminal is gone.
    Detached,
}

/// What kind of program a client is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    /// The desktop app.
    App,
    /// The `nika` command line.
    Cli,
    /// A Claude Code hook.
    Hook,
    /// A remote control client.
    Remote,
}

/// Who the host takes the caller to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CallerKind {
    /// The user, at a terminal or in the app.
    User,
    /// A project's main orchestrator.
    Orchestrator,
    /// A sub-orchestrator.
    SubOrchestrator,
    /// An agent the host started.
    Agent,
    /// An agent the host did not start.
    OutsideAgent,
}

/// The arguments of the `hello` request: how a client introduces itself.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelloArgs {
    /// The protocol the client speaks.
    pub proto: Proto,
    /// What kind of program the client is.
    pub client: ClientKind,
    /// The version of the client's build, for the host's log and for the user.
    pub version: String,
    /// The secret of an agent calling the host; left out by any other client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_token: Option<AgentToken>,
}

/// What the host says about itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInfo {
    /// The version of the host's build.
    pub version: String,
    /// The host's process id.
    pub pid: u32,
}

/// Who the host decided the caller is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallerView {
    /// The kind of caller.
    pub kind: CallerKind,
    /// The caller's project, for an orchestrator or an agent; left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectKey>,
    /// The caller's name, for a sub-orchestrator or an agent; left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<AgentName>,
}

/// The `data` of the answer to `hello`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloReply {
    /// The protocol the host speaks.
    pub proto: Proto,
    /// The host.
    pub host: HostInfo,
    /// The caller, as the host identified it from the token (or its absence).
    pub caller: CallerView,
}

#[cfg(test)]
mod tests;
