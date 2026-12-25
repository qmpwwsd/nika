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
use crate::ids::{AgentId, AgentName, AgentToken, ModelId, ProjectKey};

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

#[cfg(test)]
mod tests {
    use serde_json::{Value, from_str, from_value, json, to_string, to_value};

    use super::*;
    use crate::error::{ConflictReason, ErrorBody, ErrorCode};
    use crate::ids::{AgentId, AgentName, AgentToken, ModelId, ProjectKey};
    use crate::ops::OpName;

    fn ok(id: u32, data: Value) -> String {
        to_string(&Answer::Ok { id, data }).unwrap()
    }

    fn err(id: u32, code: ErrorCode, reason: Option<&str>) -> String {
        let err = ErrorBody {
            code,
            reason: reason.map(str::to_owned),
            detail: None,
        };
        to_string(&Answer::Err { id, err }).unwrap()
    }

    /// The text of the error `text` gives when read as a `T`.
    fn refusal<'a, T: serde::Deserialize<'a>>(text: &'a str) -> String {
        match from_str::<T>(text) {
            Ok(_) => format!("accepted: {text}"),
            Err(e) => e.to_string(),
        }
    }

    fn row() -> AgentRow {
        AgentRow {
            id: AgentId::from_bytes([0x11; 8]),
            project: ProjectKey::parse("2222222222222222").unwrap(),
            name: AgentName::parse("demo").unwrap(),
            model: ModelId::parse("claude-haiku-5-5").unwrap(),
            status: AgentStatus::Working,
            reason: "running".to_owned(),
            since: 1_765_800_000_000,
        }
    }

    const ROW: &str = r#"{"id":"1111111111111111","project":"2222222222222222","name":"demo","model":"claude-haiku-5-5","status":"working","reason":"running","since":1765800000000}"#;

    #[test]
    fn pos_request_parses() {
        let request: Request = from_str(r#"{"v":1,"id":7,"op":"ping","args":{}}"#).unwrap();
        assert_eq!(
            request,
            Request {
                v: 1,
                id: 7,
                op: "ping".to_owned(),
                args: json!({})
            }
        );
        assert_eq!(request, Request::new(7, "ping", json!({})));
    }

    #[test]
    fn pos_request_writes_its_fields_in_wire_order() {
        let request = Request::new(7, "agent.spawn", json!({"name": "demo"}));
        assert_eq!(
            to_string(&request).unwrap(),
            r#"{"v":1,"id":7,"op":"agent.spawn","args":{"name":"demo"}}"#
        );
    }

    #[test]
    fn pos_request_takes_the_whole_range_of_ids_and_any_args() {
        for id in [0_u32, 1, u32::MAX] {
            let text = format!(r#"{{"v":1,"id":{id},"op":"x","args":null}}"#);
            let request: Request = from_str(&text).unwrap();
            assert_eq!(request.id, id);
            assert_eq!(request.args, Value::Null);
        }
    }

    #[test]
    fn neg_request_shapes() {
        for text in [
            r#"{"v":2,"id":7,"op":"ping","args":{}}"#,
            r#"{"v":0,"id":7,"op":"ping","args":{}}"#,
            r#"{"v":"1","id":7,"op":"ping","args":{}}"#,
            r#"{"v":1.0,"id":7,"op":"ping","args":{}}"#,
            r#"{"v":1,"id":-1,"op":"ping","args":{}}"#,
            r#"{"v":1,"id":4294967296,"op":"ping","args":{}}"#,
            r#"{"v":1,"id":1.5,"op":"ping","args":{}}"#,
            r#"{"v":1,"id":"7","op":"ping","args":{}}"#,
            r#"{"v":1,"id":7,"op":5,"args":{}}"#,
            r#"{"v":1,"id":7,"op":null,"args":{}}"#,
            r#"{"v":1,"id":7,"op":"ping"}"#,
            r#"{"v":1,"id":7,"op":"ping","args":{},"extra":1}"#,
            r#"{"id":7,"op":"ping","args":{}}"#,
            r#"{"v":1,"op":"ping","args":{}}"#,
            r#"{"v":1,"id":7,"args":{}}"#,
            "null",
            "",
        ] {
            assert!(from_str::<Request>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn neg_request_refusals_say_which_field() {
        let text = refusal::<Request>(r#"{"v":2,"id":7,"op":"ping","args":{}}"#);
        assert!(text.contains("version 1"), "{text}");
        let text = refusal::<Request>(r#"{"v":1,"id":7,"op":"ping"}"#);
        assert!(text.contains("missing field `args`"), "{text}");
        let text = refusal::<Request>(r#"{"v":1,"id":7,"op":"ping","args":{},"extra":1}"#);
        assert!(text.contains("unknown field `extra`"), "{text}");
    }

    #[test]
    fn pos_answer_wire_form() {
        assert_eq!(ok(7, json!({})), r#"{"id":7,"ok":true,"data":{}}"#);
        assert_eq!(
            err(7, ErrorCode::Conflict, Some("not-idle")),
            r#"{"id":7,"ok":false,"err":{"code":"conflict","reason":"not-idle"}}"#
        );
    }

    #[test]
    fn pos_answer_reads_back_what_it_wrote() {
        let answers = [
            Answer::Ok {
                id: 7,
                data: json!({"agents": []}),
            },
            Answer::Ok {
                id: 0,
                data: Value::Null,
            },
            Answer::Err {
                id: u32::MAX,
                err: ErrorBody {
                    code: ErrorCode::Conflict,
                    reason: Some(ConflictReason::Limit.as_str().to_owned()),
                    detail: Some(json!({"scope": "parent", "running": 5, "max": 5})),
                },
            },
        ];
        for answer in answers {
            let text = to_string(&answer).unwrap();
            assert_eq!(from_str::<Answer>(&text).unwrap(), answer, "{text}");
        }
    }

    #[test]
    fn pos_answer_with_null_data_is_not_a_missing_one() {
        let answer: Answer = from_str(r#"{"id":3,"ok":true,"data":null}"#).unwrap();
        assert_eq!(
            answer,
            Answer::Ok {
                id: 3,
                data: Value::Null
            }
        );
    }

    #[test]
    fn pos_answer_ignores_fields_a_newer_minor_may_add() {
        let answer: Answer = from_str(r#"{"id":3,"ok":true,"data":{},"note":"x"}"#).unwrap();
        assert_eq!(
            answer,
            Answer::Ok {
                id: 3,
                data: json!({})
            }
        );
    }

    #[test]
    fn neg_answer_shapes() {
        for text in [
            r#"{"id":7,"ok":true}"#,
            r#"{"id":7,"ok":false}"#,
            r#"{"id":7,"ok":true,"err":{"code":"internal"}}"#,
            r#"{"id":7,"ok":false,"data":{}}"#,
            r#"{"id":7,"ok":true,"data":{},"err":{"code":"internal"}}"#,
            r#"{"id":7,"ok":false,"data":{},"err":{"code":"internal"}}"#,
            r#"{"id":7,"ok":false,"err":{"code":"teapot"}}"#,
            r#"{"id":7,"ok":false,"err":null}"#,
            r#"{"id":7,"ok":"true","data":{}}"#,
            r#"{"id":7,"data":{}}"#,
            r#"{"ok":true,"data":{}}"#,
            r#"{"id":-1,"ok":true,"data":{}}"#,
            r#"{"id":4294967296,"ok":true,"data":{}}"#,
            "[]",
        ] {
            assert!(from_str::<Answer>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn pos_event_wire_form() {
        let event = Event {
            ev: "agent.status".to_owned(),
            seq: 5,
            data: json!({"status": "waiting"}),
        };
        let text = to_string(&event).unwrap();
        assert_eq!(
            text,
            r#"{"ev":"agent.status","seq":5,"data":{"status":"waiting"}}"#
        );
        assert_eq!(from_str::<Event>(&text).unwrap(), event);
        let last: Event = from_str(r#"{"ev":"x","seq":18446744073709551615,"data":null}"#).unwrap();
        assert_eq!(last.seq, u64::MAX);
    }

    #[test]
    fn pos_topic_wire_name_is_its_name() {
        for topic in Topic::ALL {
            let wire = format!("\"{}\"", topic.name());
            assert_eq!(to_string(&topic).unwrap(), wire);
            assert_eq!(from_str::<Topic>(&wire).unwrap(), topic);
        }
        assert_eq!(Topic::Agents.name(), "agents");
    }

    #[test]
    fn neg_topic_takes_no_other_name() {
        for text in [r#""Agents""#, r#""screen""#, r#""""#, "0"] {
            assert!(from_str::<Topic>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn neg_event_shapes() {
        for text in [
            r#"{"ev":"x","seq":-1,"data":{}}"#,
            r#"{"ev":"x","seq":1.5,"data":{}}"#,
            r#"{"ev":"x","seq":"1","data":{}}"#,
            r#"{"ev":7,"seq":1,"data":{}}"#,
            r#"{"seq":1,"data":{}}"#,
            r#"{"ev":"x","data":{}}"#,
            r#"{"ev":"x","seq":1}"#,
        ] {
            assert!(from_str::<Event>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn pos_hello_wire_form() {
        let text = r#"{"proto":[1,0],"client":"cli","version":"1.0.0-dev.1"}"#;
        let args: HelloArgs = from_str(text).unwrap();
        assert_eq!(args.proto, PROTO);
        assert_eq!(args.client, ClientKind::Cli);
        assert_eq!(args.version, "1.0.0-dev.1");
        assert!(args.agent_token.is_none());
        assert_eq!(to_string(&args).unwrap(), text, "no agent_token when none");

        let reply = HelloReply {
            proto: PROTO,
            host: HostInfo {
                version: "1.0.0-dev.1".to_owned(),
                pid: 4242,
            },
            caller: CallerView {
                kind: CallerKind::SubOrchestrator,
                project: Some(ProjectKey::parse("2222222222222222").unwrap()),
                name: Some(AgentName::parse("demo").unwrap()),
            },
        };
        let text = to_string(&reply).unwrap();
        assert_eq!(
            text,
            r#"{"proto":[1,0],"host":{"version":"1.0.0-dev.1","pid":4242},"caller":{"kind":"sub-orchestrator","project":"2222222222222222","name":"demo"}}"#
        );
        assert_eq!(from_str::<HelloReply>(&text).unwrap(), reply);
    }

    #[test]
    fn pos_hello_args_carry_an_agent_token() {
        let token = "ab".repeat(32);
        let text = format!(
            r#"{{"proto":[1,0],"client":"hook","version":"1.0.0-dev.1","agent_token":"{token}"}}"#
        );
        let args: HelloArgs = from_str(&text).unwrap();
        assert_eq!(args.client, ClientKind::Hook);
        assert!(args.agent_token.as_ref().is_some_and(|t| t.ct_eq(&token)));
        assert_eq!(to_string(&args).unwrap(), text);
        let null: HelloArgs =
            from_str(r#"{"proto":[1,0],"client":"hook","version":"1","agent_token":null}"#)
                .unwrap();
        assert!(null.agent_token.is_none());
        assert!(
            !format!("{args:?}").contains("abab"),
            "the token stays out of Debug"
        );
    }

    #[test]
    fn pos_hello_is_an_ordinary_request_and_its_answer_holds_a_hello_reply() {
        let args = HelloArgs {
            proto: PROTO,
            client: ClientKind::App,
            version: "1.0.0-dev.1".to_owned(),
            agent_token: Some(AgentToken::from_bytes([0x11; 32])),
        };
        let request = Request::new(1, OpName::Hello.as_str(), to_value(&args).unwrap());
        let request: Request = from_str(&to_string(&request).unwrap()).unwrap();
        assert_eq!(OpName::parse(&request.op), Some(OpName::Hello));
        let args: HelloArgs = from_value(request.args).unwrap();
        assert_eq!(args.client, ClientKind::App);

        let reply = HelloReply {
            proto: PROTO,
            host: HostInfo {
                version: "1.0.0-dev.1".to_owned(),
                pid: 1,
            },
            caller: CallerView {
                kind: CallerKind::User,
                project: None,
                name: None,
            },
        };
        let answer = Answer::Ok {
            id: request.id,
            data: to_value(&reply).unwrap(),
        };
        let Answer::Ok { id: 1, data } = from_str(&to_string(&answer).unwrap()).unwrap() else {
            panic!("an ok answer to request 1");
        };
        assert_eq!(from_value::<HelloReply>(data).unwrap(), reply);
    }

    #[test]
    fn pos_wire_names_of_clients_and_callers() {
        for (kind, name) in [
            (ClientKind::App, "app"),
            (ClientKind::Cli, "cli"),
            (ClientKind::Hook, "hook"),
            (ClientKind::Remote, "remote"),
        ] {
            assert_eq!(to_value(kind).unwrap(), json!(name));
            assert_eq!(from_value::<ClientKind>(json!(name)).unwrap(), kind);
        }
        for (kind, name) in [
            (CallerKind::User, "user"),
            (CallerKind::Orchestrator, "orchestrator"),
            (CallerKind::SubOrchestrator, "sub-orchestrator"),
            (CallerKind::Agent, "agent"),
            (CallerKind::OutsideAgent, "outside-agent"),
        ] {
            assert_eq!(to_value(kind).unwrap(), json!(name));
            assert_eq!(from_value::<CallerKind>(json!(name)).unwrap(), kind);
        }
    }

    #[test]
    fn pos_caller_without_project_or_name_is_short_and_reads_either_form() {
        let user = CallerView {
            kind: CallerKind::User,
            project: None,
            name: None,
        };
        assert_eq!(to_string(&user).unwrap(), r#"{"kind":"user"}"#);
        let nulls: CallerView = from_str(r#"{"kind":"user","project":null,"name":null}"#).unwrap();
        assert_eq!(nulls, user);
    }

    #[test]
    fn neg_hello_args() {
        let token = "1".repeat(63);
        let bad_token =
            format!(r#"{{"proto":[1,0],"client":"cli","version":"v","agent_token":"{token}"}}"#);
        for text in [
            r#"{"proto":[1,0],"client":"browser","version":"v"}"#,
            r#"{"proto":[1,0],"client":"CLI","version":"v"}"#,
            r#"{"proto":[1],"client":"cli","version":"v"}"#,
            r#"{"proto":[1,0,0],"client":"cli","version":"v"}"#,
            r#"{"proto":"1.0","client":"cli","version":"v"}"#,
            r#"{"proto":[65536,0],"client":"cli","version":"v"}"#,
            r#"{"proto":[-1,0],"client":"cli","version":"v"}"#,
            r#"{"proto":[1,0],"client":"cli"}"#,
            r#"{"proto":[1,0],"version":"v"}"#,
            r#"{"client":"cli","version":"v"}"#,
            r#"{"proto":[1,0],"client":"cli","version":7}"#,
            r#"{"proto":[1,0],"client":"cli","version":"v","extra":1}"#,
            r#"{"proto":[1,0],"client":"cli","version":"v","agent_token":7}"#,
            bad_token.as_str(),
        ] {
            assert!(from_str::<HelloArgs>(text).is_err(), "{text}");
        }
        let text = refusal::<HelloArgs>(&bad_token);
        assert!(text.contains("agent token"), "{text}");
        assert!(
            !text.contains(&token),
            "the refused token is not echoed: {text}"
        );
    }

    #[test]
    fn pos_major_check() {
        assert!(check_major(Proto(1, 4), PROTO));
        assert!(!check_major(Proto(2, 0), PROTO));
    }

    #[test]
    fn neg_major_check_is_about_the_major_only_and_both_ways() {
        assert!(check_major(PROTO, Proto(1, 9)));
        assert!(check_major(Proto(1, 0), Proto(1, 0)));
        assert!(!check_major(PROTO, Proto(2, 0)));
        assert!(!check_major(Proto(0, 9), PROTO));
        assert!(!check_major(Proto(0, 0), Proto(1, 0)));
        assert_eq!(PROTO, Proto(1, 0));
    }

    #[test]
    fn pos_proto_is_a_two_element_array() {
        assert_eq!(to_string(&Proto(1, 4)).unwrap(), "[1,4]");
        assert_eq!(from_str::<Proto>("[2,0]").unwrap(), Proto(2, 0));
        for text in [
            "[1]",
            "[1,0,0]",
            "[]",
            r#"["1","0"]"#,
            "1",
            "null",
            "[65536,0]",
        ] {
            assert!(from_str::<Proto>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn pos_status_row_wire_form() {
        assert_eq!(to_string(&row()).unwrap(), ROW);
        assert_eq!(from_str::<AgentRow>(ROW).unwrap(), row());
        let data = StatusData {
            agents: vec![row()],
        };
        let text = to_string(&data).unwrap();
        assert_eq!(text, format!(r#"{{"agents":[{ROW}]}}"#));
        assert_eq!(from_str::<StatusData>(&text).unwrap(), data);
        assert_eq!(
            to_string(&StatusData { agents: vec![] }).unwrap(),
            r#"{"agents":[]}"#
        );
    }

    #[test]
    fn pos_status_wire_names() {
        for (status, name) in [
            (AgentStatus::Working, "working"),
            (AgentStatus::Waiting, "waiting"),
            (AgentStatus::Ended, "ended"),
            (AgentStatus::Failed, "failed"),
        ] {
            assert_eq!(to_value(status).unwrap(), json!(name));
            assert_eq!(from_value::<AgentStatus>(json!(name)).unwrap(), status);
        }
    }

    #[test]
    fn neg_status_row_shapes() {
        let with = |field: &str, value: &str| {
            let mut row: Value = from_str(ROW).unwrap();
            row[field] = from_str(value).unwrap();
            row.to_string()
        };
        for text in [
            with("status", r#""paused""#),
            with("status", r#""Working""#),
            with("since", "-1"),
            with("since", "1.5"),
            with("since", r#""1""#),
            with("id", r#""111111111111111""#),
            with("project", r#""ABCDEFGHIJKLMNOP""#),
            with("name", r#""-demo""#),
            with("model", r#""gpt-4""#),
            with("reason", "7"),
        ] {
            assert!(from_str::<AgentRow>(&text).is_err(), "{text}");
        }
        let mut missing: Value = from_str(ROW).unwrap();
        missing.as_object_mut().unwrap().remove("reason");
        assert!(from_value::<AgentRow>(missing).is_err());
    }
}
