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
        from_str(r#"{"proto":[1,0],"client":"hook","version":"1","agent_token":null}"#).unwrap();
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
