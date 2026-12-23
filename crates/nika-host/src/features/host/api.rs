//! The host's own ops on the wire: `hello`, `ping`, `status` and `shutdown`. It checks each op's
//! arguments and maps the op to the use case that answers it.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{HelloArgs, Topic};
use serde::{Deserialize, Serialize};
use serde_json::{Value, from_value, json, to_value};

use crate::features::host::app::{HostService, ViewService};
use crate::features::host::domain::{self, ShutdownArgs};
use crate::features::sessions::Caller;
use crate::shared::events::Mailbox;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{RequestCtx, invalid_field, refusal};

/// The most topics one `subscribe` names.
const TOPICS_MAX: usize = 8;

/// Adds the host's ops to `table`.
pub(crate) fn register(table: OpTable, service: &Arc<HostService>) -> OpTable {
    let for_hello = Arc::clone(service);
    let for_status = Arc::clone(service);
    let for_shutdown = Arc::clone(service);
    table
        .with(
            OpName::Hello,
            check_hello,
            Box::new(move |ctx| hello(&for_hello, ctx)),
        )
        .with(
            OpName::Ping,
            check_no_args,
            Box::new(|_| Ok(domain::ping_reply())),
        )
        .with(
            OpName::Status,
            check_no_args,
            Box::new(move |ctx| status(&for_status, ctx)),
        )
        .with(
            OpName::Shutdown,
            check_shutdown,
            Box::new(move |ctx| shutdown(&for_shutdown, ctx)),
        )
}

/// Adds the ops that show the app what the host knows.
pub(crate) fn register_views(table: OpTable, views: &Arc<ViewService>) -> OpTable {
    let for_snapshot = Arc::clone(views);
    table
        .with(
            OpName::SnapshotGet,
            check_no_args,
            Box::new(move |_| encode(&for_snapshot.snapshot())),
        )
        .with(OpName::Subscribe, check_subscribe, Box::new(subscribe))
        .with(OpName::Unsubscribe, check_no_args, Box::new(unsubscribe))
}

/// `subscribe` takes `{"topics": […]}`: 1 to 8 names of [`Topic`], each once.
fn check_subscribe(args: &Value) -> Result<(), ErrorBody> {
    topics(args).map(drop)
}

fn topics(args: &Value) -> Result<Vec<Topic>, ErrorBody> {
    let object = args.as_object().filter(|o| o.keys().all(|k| k == "topics"));
    let object = object.ok_or_else(|| refusal(ErrorCode::Invalid))?;
    let bad = |why| invalid_field("topics", why);
    let list = object.get("topics").and_then(Value::as_array);
    let list = list.ok_or_else(|| bad("must be a list of topic names"))?;
    if !(1..=TOPICS_MAX).contains(&list.len()) {
        return Err(bad("must name 1 to 8 topics"));
    }
    let mut topics = Vec::new();
    for name in list {
        let topic = Topic::deserialize(name).map_err(|_| bad("has a name that is no topic"))?;
        if topics.contains(&topic) {
            return Err(bad("names a topic twice"));
        }
        topics.push(topic);
    }
    Ok(topics)
}

/// Makes the named topics what the connection is sent, in place of any it asked for before. The
/// events follow the answer. An event that was already on its way, from an earlier subscription of
/// the connection, may come before the answer to a second `subscribe` (Ruling T9-b).
fn subscribe(ctx: &RequestCtx) -> Result<Value, ErrorBody> {
    let topics = topics(args(ctx)?)?;
    mailbox(ctx)?.subscribe(&topics);
    Ok(json!({ "topics": topics }))
}

/// Ends the connection's events. One that was already on its way may follow the answer
/// (Ruling T9-b).
fn unsubscribe(ctx: &RequestCtx) -> Result<Value, ErrorBody> {
    mailbox(ctx)?.unsubscribe();
    Ok(json!({}))
}

/// The connection's mailbox. A server that pushes no events gives none, which is the host's fault.
fn mailbox(ctx: &RequestCtx) -> Result<&Mailbox, ErrorBody> {
    ctx.mailbox
        .as_deref()
        .ok_or_else(|| refusal(ErrorCode::Internal))
}

/// The arguments of the request.
fn args(ctx: &RequestCtx) -> Result<&Value, ErrorBody> {
    let req = ctx.req.as_ref();
    req.map(|req| &req.args)
        .ok_or_else(|| refusal(ErrorCode::Internal))
}

/// `hello` takes the arguments of a client's introduction.
fn check_hello(args: &Value) -> Result<(), ErrorBody> {
    from_value::<HelloArgs>(args.clone())
        .map(drop)
        .map_err(|_| refusal(ErrorCode::Invalid))
}

/// `ping` and `status` take an empty object.
fn check_no_args(args: &Value) -> Result<(), ErrorBody> {
    if args.as_object().is_some_and(serde_json::Map::is_empty) {
        Ok(())
    } else {
        Err(refusal(ErrorCode::Invalid))
    }
}

/// `shutdown` takes `{"end_agents": bool}`.
fn check_shutdown(args: &Value) -> Result<(), ErrorBody> {
    shutdown_args(args).map(drop)
}

fn shutdown_args(args: &Value) -> Result<ShutdownArgs, ErrorBody> {
    ShutdownArgs::parse(args).ok_or_else(|| refusal(ErrorCode::Invalid))
}

/// The JSON of a reply. The replies of this feature always encode, so a failure is the host's.
fn encode<T: Serialize>(reply: &T) -> Result<Value, ErrorBody> {
    to_value(reply).map_err(|_| refusal(ErrorCode::Internal))
}

/// The caller of the connection. The `identity` stage makes one before any handler runs.
fn caller(ctx: &RequestCtx) -> Result<&Caller, ErrorBody> {
    ctx.caller
        .as_ref()
        .ok_or_else(|| refusal(ErrorCode::Forbidden))
}

fn hello(service: &HostService, ctx: &RequestCtx) -> Result<Value, ErrorBody> {
    encode(&service.hello(caller(ctx)?, ctx.label.clone()))
}

fn status(service: &HostService, ctx: &RequestCtx) -> Result<Value, ErrorBody> {
    encode(&service.status(caller(ctx)?))
}

fn shutdown(service: &HostService, ctx: &RequestCtx) -> Result<Value, ErrorBody> {
    service.shutdown(shutdown_args(args(ctx)?)?)
}

#[cfg(test)]
mod tests {
    use nika_kernel::proto::{CallerKind, HelloReply, PROTO, Request, Topic};
    use serde_json::json;

    use super::*;
    use crate::features::host::app::tests::views;
    use crate::features::sessions::Sessions;
    use crate::shared::pipeline::ConnInfo;

    fn table() -> OpTable {
        let info = nika_kernel::proto::HostInfo {
            version: "1.0.0-dev.1".to_owned(),
            pid: 4242,
        };
        let service = Arc::new(HostService::new(info, Arc::new(Sessions::new()), PROTO));
        register(OpTable::new(), &service)
    }

    fn ctx(op: OpName, args: Value, caller: Option<Caller>) -> RequestCtx {
        let mut ctx = RequestCtx::new(ConnInfo::test());
        ctx.begin(Vec::new());
        ctx.op = Some(op);
        ctx.req = Some(Request::new(1, op.as_str(), args));
        ctx.caller = caller;
        ctx
    }

    fn run(op: OpName, args: Value, caller: Option<Caller>) -> Result<Value, ErrorBody> {
        let table = table();
        let entry = table.get(op).unwrap();
        (entry.run)(&ctx(op, args, caller))
    }

    fn check(op: OpName, args: &Value) -> Result<(), ErrorBody> {
        (table().get(op).unwrap().check)(args)
    }

    fn invalid() -> Result<(), ErrorBody> {
        Err(refusal(ErrorCode::Invalid))
    }

    #[test]
    fn pos_the_host_serves_hello_ping_status_and_shutdown() {
        assert_eq!(
            table().ops(),
            [
                OpName::Hello,
                OpName::Ping,
                OpName::Status,
                OpName::Shutdown
            ]
        );
    }

    #[test]
    fn pos_hello_replies_with_the_caller_of_the_connection() {
        let data = run(OpName::Hello, json!({}), Some(Caller::User)).unwrap();
        let reply: HelloReply = from_value(data).unwrap();
        assert_eq!(reply.proto, PROTO);
        assert_eq!(reply.host.pid, 4242);
        assert_eq!(reply.caller.kind, CallerKind::User);
    }

    #[test]
    fn neg_hello_without_a_caller_is_forbidden() {
        assert_eq!(
            run(OpName::Hello, json!({}), None),
            Err(refusal(ErrorCode::Forbidden))
        );
        assert_eq!(
            run(OpName::Status, json!({}), None),
            Err(refusal(ErrorCode::Forbidden))
        );
    }

    #[test]
    fn pos_ping_replies_an_empty_object() {
        assert_eq!(run(OpName::Ping, json!({}), None), Ok(json!({})));
    }

    #[test]
    fn pos_status_replies_the_agents_the_caller_may_see() {
        let data = run(OpName::Status, json!({}), Some(Caller::User));
        assert_eq!(data, Ok(json!({"agents": []})));
    }

    #[test]
    fn pos_shutdown_replies_empty_for_a_host_with_no_agents() {
        for end_agents in [false, true] {
            let data = run(OpName::Shutdown, json!({"end_agents": end_agents}), None);
            assert_eq!(data, Ok(json!({})), "{end_agents}");
        }
    }

    #[test]
    fn neg_shutdown_with_arguments_of_the_wrong_shape_is_invalid() {
        let err = Err(refusal(ErrorCode::Invalid));
        assert_eq!(run(OpName::Shutdown, json!({}), None), err);
        assert_eq!(run(OpName::Shutdown, json!({"end_agents": 1}), None), err);
    }

    #[test]
    fn pos_arguments_that_fit_pass_their_check() {
        let hello = json!({"proto": [1, 0], "client": "cli", "version": "1"});
        assert_eq!(check(OpName::Hello, &hello), Ok(()));
        assert_eq!(check(OpName::Ping, &json!({})), Ok(()));
        assert_eq!(check(OpName::Status, &json!({})), Ok(()));
        let shutdown = json!({"end_agents": false});
        assert_eq!(check(OpName::Shutdown, &shutdown), Ok(()));
    }

    #[test]
    fn neg_hello_arguments_of_the_wrong_shape_fail_their_check() {
        for args in [
            json!({}),
            json!({"proto": [1, 0], "client": "cli"}),
            json!({"proto": [1, 0], "client": "cli", "version": "1", "extra": 1}),
            json!({"proto": [1, 0], "client": "browser", "version": "1"}),
            json!([1, 0]),
            Value::Null,
        ] {
            assert_eq!(check(OpName::Hello, &args), invalid(), "{args}");
        }
    }

    #[test]
    fn neg_ping_and_status_take_no_arguments() {
        for op in [OpName::Ping, OpName::Status] {
            for args in [json!({"x": 1}), json!([]), json!(""), json!(0), Value::Null] {
                assert_eq!(check(op, &args), invalid(), "{op:?} {args}");
            }
        }
    }

    fn view_table() -> OpTable {
        register_views(OpTable::new(), &views().service)
    }

    #[test]
    fn pos_the_views_are_snapshot_get_subscribe_and_unsubscribe() {
        assert_eq!(
            view_table().ops(),
            [OpName::SnapshotGet, OpName::Subscribe, OpName::Unsubscribe]
        );
    }

    #[test]
    fn pos_subscribe_answers_the_topics_and_moves_the_mailbox() {
        let views = views();
        let table = register_views(OpTable::new(), &views.service);
        let mut ctx = ctx(OpName::Subscribe, json!({"topics": ["agents"]}), None);
        ctx.mailbox = Some(views.bus.mailbox());

        let subscribed = (table.get(OpName::Subscribe).unwrap().run)(&ctx);
        assert_eq!(subscribed, Ok(json!({"topics": ["agents"]})));
        assert!(views.bus.wanted(Topic::Agents));

        let unsubscribed = (table.get(OpName::Unsubscribe).unwrap().run)(&ctx);
        assert_eq!(unsubscribed, Ok(json!({})));
        assert!(!views.bus.wanted(Topic::Agents));
    }

    #[test]
    fn neg_subscribe_on_a_server_without_events_is_an_internal_error() {
        let table = view_table();
        for (op, args) in [
            (OpName::Subscribe, json!({"topics": ["agents"]})),
            (OpName::Unsubscribe, json!({})),
        ] {
            let answer = (table.get(op).unwrap().run)(&ctx(op, args, None));
            assert_eq!(answer, Err(refusal(ErrorCode::Internal)), "{op:?}");
        }
    }

    #[test]
    fn neg_subscribe_arguments() {
        let table = view_table();
        let check = &table.get(OpName::Subscribe).unwrap().check;
        for bad in [
            json!({}),
            json!({"topics": []}),
            json!({"topics": ["screen"]}),
            json!({"topics": ["agents", "agents"]}),
            json!({"topics": "agents"}),
        ] {
            let err = check(&bad).unwrap_err();
            assert_eq!(err.code, ErrorCode::Invalid, "{bad}");
            assert_eq!(err.detail.unwrap()["field"], "topics", "{bad}");
        }
        for bad in [
            json!({"topics": ["agents"], "x": 1}),
            json!(["agents"]),
            Value::Null,
        ] {
            assert_eq!(check(&bad), invalid(), "{bad}");
        }
    }

    #[test]
    fn neg_snapshot_and_unsubscribe_take_no_arguments() {
        let table = view_table();
        for op in [OpName::SnapshotGet, OpName::Unsubscribe] {
            let check = &table.get(op).unwrap().check;
            assert_eq!(check(&json!({})), Ok(()));
            for args in [json!({"x": 1}), json!([]), json!("agents"), Value::Null] {
                assert_eq!(check(&args), invalid(), "{op:?} {args}");
            }
        }
    }

    #[test]
    fn neg_shutdown_arguments_of_the_wrong_shape_fail_their_check() {
        for args in [
            json!({}),
            json!({"end_agents": "false"}),
            json!({"end_agents": false, "extra": 1}),
            json!([false]),
            Value::Null,
        ] {
            assert_eq!(check(OpName::Shutdown, &args), invalid(), "{args}");
        }
    }
}
