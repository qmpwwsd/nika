//! The stages that need no feature: `decode`, `version`, `alive` and `args`. The stages that need
//! to know who the caller is, `identity`, `caps` and `rate`, belong to the `sessions` feature.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{PROTO_REASON, Proto, REQUEST_VERSION, Request, check_major};
use serde_json::{Value, from_slice, from_value, json};

use crate::shared::caller::PeerFacts;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{RequestCtx, Stage, StageResult, refusal};

/// Reads the frame as a request and finds its op.
///
/// A frame that is not JSON, is not an object or holds no readable `id` cannot be matched to a
/// request: it is answered with id 0 and the connection ends. An object with an `id` that is not
/// a request of the fixed shape is `invalid` with that `id`, and an op the host does not serve is
/// `unsupported`; both leave the connection open.
pub(crate) struct Decode {
    ops: Vec<OpName>,
}

impl Decode {
    /// A stage that lets through the ops in `ops` and refuses any other name.
    pub(crate) const fn new(ops: Vec<OpName>) -> Self {
        Self { ops }
    }
}

impl Stage for Decode {
    fn name(&self) -> &'static str {
        "decode"
    }

    fn run(&self, ctx: &mut RequestCtx) -> StageResult {
        let Ok(Value::Object(mut fields)) = from_slice::<Value>(&ctx.frame) else {
            return StageResult::RejectAndClose(refusal(ErrorCode::Invalid));
        };
        let id = fields
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|id| u32::try_from(id).ok());
        let Some(id) = id else {
            return StageResult::RejectAndClose(refusal(ErrorCode::Invalid));
        };
        ctx.id = id;
        let version = fields
            .get("v")
            .and_then(Value::as_u64)
            .and_then(|v| u8::try_from(v).ok());
        let op = fields.get("op").and_then(Value::as_str).map(str::to_owned);
        let args = fields.remove("args");
        // Exactly `v`, `id`, `op` and `args`, as the kernel's `Request` has them; `args` is gone,
        // so three fields are left.
        let (Some(v), Some(op), Some(args), 3) = (version, op, args, fields.len()) else {
            return StageResult::Reject(refusal(ErrorCode::Invalid));
        };
        let Some(known) = OpName::parse(&op).filter(|known| self.ops.contains(known)) else {
            return StageResult::Reject(refusal(ErrorCode::Unsupported));
        };
        ctx.op = Some(known);
        ctx.req = Some(Request { v, id, op, args });
        StageResult::Continue
    }
}

/// Checks the shape version of the request and, for `hello`, the major version of the protocol.
///
/// A request of another shape version is `invalid`. A `hello` of another protocol major is
/// `unsupported` with reason `proto` and the host's protocol and its agent count, so the client can
/// tell the user what a restart of the host would end; the connection then ends.
pub(crate) struct Version {
    proto: Proto,
    agents: Box<dyn Fn() -> u32 + Send + Sync>,
}

impl Version {
    /// A stage for a host that speaks `proto` and counts its agents with `agents`.
    pub(crate) fn new(proto: Proto, agents: Box<dyn Fn() -> u32 + Send + Sync>) -> Self {
        Self { proto, agents }
    }
}

impl Stage for Version {
    fn name(&self) -> &'static str {
        "version"
    }

    fn run(&self, ctx: &mut RequestCtx) -> StageResult {
        let Some(req) = ctx.req.as_ref() else {
            return StageResult::Reject(refusal(ErrorCode::Internal));
        };
        if req.v != REQUEST_VERSION {
            return StageResult::Reject(refusal(ErrorCode::Invalid));
        }
        if ctx.op != Some(OpName::Hello) {
            return StageResult::Continue;
        }
        // The arguments of a hello are an object, or the frame is not worth another read.
        let Value::Object(args) = &req.args else {
            return StageResult::RejectAndClose(refusal(ErrorCode::Invalid));
        };
        // Only the protocol is read here, loosely: a client of another major may send fields this
        // host does not know. A `proto` that cannot be read is left to the argument check.
        let client = args
            .get("proto")
            .and_then(|proto| from_value::<Proto>(proto.clone()).ok());
        match client {
            Some(client) if !check_major(client, self.proto) => {
                StageResult::RejectAndClose(ErrorBody {
                    code: ErrorCode::Unsupported,
                    reason: Some(PROTO_REASON.to_owned()),
                    detail: Some(json!({"proto": self.proto, "agents": (self.agents)()})),
                })
            }
            _ => StageResult::Continue,
        }
    }
}

/// Whether the client of these facts still runs, as the process it was when it connected.
pub(crate) type StillThere = Arc<dyn Fn(&PeerFacts) -> bool + Send + Sync>;

/// For an op whose rule asks for it, reads the client's process again, rather than take it as it
/// was at `hello`; a client that has gone or changed is `forbidden`.
pub(crate) struct Alive {
    table: Arc<OpTable>,
    still_there: StillThere,
}

impl Alive {
    /// A stage that asks `still_there` about the ops of `table` whose rule wants it.
    pub(crate) const fn new(table: Arc<OpTable>, still_there: StillThere) -> Self {
        Self { table, still_there }
    }
}

impl Stage for Alive {
    fn name(&self) -> &'static str {
        "alive"
    }

    fn run(&self, ctx: &mut RequestCtx) -> StageResult {
        let Some(entry) = ctx.op.and_then(|op| self.table.get(op)) else {
            return StageResult::Reject(refusal(ErrorCode::Unsupported));
        };
        if entry.rule.recheck_peer && !(self.still_there)(&ctx.conn.facts) {
            return StageResult::Reject(refusal(ErrorCode::Forbidden));
        }
        StageResult::Continue
    }
}

/// Runs the argument check of the op, which comes with the op in the table.
pub(crate) struct Args {
    table: Arc<OpTable>,
}

impl Args {
    /// A stage that checks arguments with the entries of `table`.
    pub(crate) const fn new(table: Arc<OpTable>) -> Self {
        Self { table }
    }
}

impl Stage for Args {
    fn name(&self) -> &'static str {
        "args"
    }

    fn run(&self, ctx: &mut RequestCtx) -> StageResult {
        let (Some(op), Some(req)) = (ctx.op, ctx.req.as_ref()) else {
            return StageResult::Reject(refusal(ErrorCode::Internal));
        };
        let Some(entry) = self.table.get(op) else {
            return StageResult::Reject(refusal(ErrorCode::Unsupported));
        };
        match (entry.check)(&req.args) {
            Ok(()) => StageResult::Continue,
            Err(err) => StageResult::Reject(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use nika_kernel::proto::PROTO;

    use super::*;
    use crate::shared::pipeline::ConnInfo;

    fn ctx_of(frame: &str) -> RequestCtx {
        let mut ctx = RequestCtx::new(ConnInfo::test());
        ctx.begin(frame.as_bytes().to_vec());
        ctx
    }

    fn decode(frame: &str) -> (StageResult, RequestCtx) {
        let stage = Decode::new(vec![OpName::Hello, OpName::Ping]);
        let mut ctx = ctx_of(frame);
        (stage.run(&mut ctx), ctx)
    }

    fn invalid() -> ErrorBody {
        refusal(ErrorCode::Invalid)
    }

    #[test]
    fn pos_decode_reads_a_request_and_its_op() {
        let (result, ctx) = decode(r#"{"v":1,"id":7,"op":"ping","args":{}}"#);
        assert_eq!(result, StageResult::Continue);
        assert_eq!(ctx.id, 7);
        assert_eq!(ctx.op, Some(OpName::Ping));
        assert_eq!(ctx.req, Some(Request::new(7, "ping", json!({}))));
    }

    #[test]
    fn pos_decode_takes_the_whole_range_of_ids_and_any_args() {
        for id in [0_u32, 1, u32::MAX] {
            let text = format!(r#"{{"v":1,"id":{id},"op":"ping","args":null}}"#);
            let (result, ctx) = decode(&text);
            assert_eq!(result, StageResult::Continue, "{text}");
            assert_eq!(ctx.id, id);
        }
    }

    #[test]
    fn pos_decode_keeps_a_version_that_is_not_1_for_the_version_stage() {
        let (result, ctx) = decode(r#"{"v":2,"id":7,"op":"ping","args":{}}"#);
        assert_eq!(result, StageResult::Continue);
        assert_eq!(ctx.req.map(|req| req.v), Some(2));
    }

    #[test]
    fn neg_decode_closes_on_what_is_not_an_object_or_has_no_id() {
        for text in [
            "",
            "not json",
            "null",
            "7",
            "\"ping\"",
            r#"[1,7,"ping",{}]"#,
            r#"{"v":1,"op":"ping","args":{}}"#,
            r#"{"v":1,"id":null,"op":"ping","args":{}}"#,
            r#"{"v":1,"id":"7","op":"ping","args":{}}"#,
            r#"{"v":1,"id":7.0,"op":"ping","args":{}}"#,
            r#"{"v":1,"id":-1,"op":"ping","args":{}}"#,
            r#"{"v":1,"id":4294967296,"op":"ping","args":{}}"#,
        ] {
            let (result, ctx) = decode(text);
            assert_eq!(result, StageResult::RejectAndClose(invalid()), "{text}");
            assert_eq!(ctx.id, 0, "{text}");
            assert_eq!(ctx.req, None, "{text}");
        }
    }

    #[test]
    fn neg_decode_refuses_a_request_of_the_wrong_shape_with_its_id() {
        for text in [
            r#"{"id":5,"op":"ping","args":{}}"#,
            r#"{"v":"1","id":5,"op":"ping","args":{}}"#,
            r#"{"v":256,"id":5,"op":"ping","args":{}}"#,
            r#"{"v":-1,"id":5,"op":"ping","args":{}}"#,
            r#"{"v":1,"id":5,"args":{}}"#,
            r#"{"v":1,"id":5,"op":7,"args":{}}"#,
            r#"{"v":1,"id":5,"op":null,"args":{}}"#,
            r#"{"v":1,"id":5,"op":"ping"}"#,
            r#"{"v":1,"id":5,"op":"ping","args":{},"extra":1}"#,
        ] {
            let (result, ctx) = decode(text);
            assert_eq!(result, StageResult::Reject(invalid()), "{text}");
            assert_eq!(ctx.id, 5, "{text}");
            assert_eq!(ctx.req, None, "{text}");
        }
    }

    #[test]
    fn neg_decode_refuses_an_op_the_host_does_not_serve() {
        let unsupported = StageResult::Reject(refusal(ErrorCode::Unsupported));
        // An unknown name, a known name with no handler (`status` is not in this table), and a
        // name that is only almost right.
        for op in ["session.send", "status", "Ping", "ping ", ""] {
            let text = format!(r#"{{"v":1,"id":6,"op":"{op}","args":{{}}}}"#);
            let (result, ctx) = decode(&text);
            assert_eq!(result, unsupported, "{op:?}");
            assert_eq!((ctx.id, ctx.op, ctx.req), (6, None, None), "{op:?}");
        }
    }

    fn version_stage(agents: u32) -> Version {
        Version::new(PROTO, Box::new(move || agents))
    }

    fn version(frame: &str, agents: u32) -> StageResult {
        let (_, mut ctx) = decode(frame);
        version_stage(agents).run(&mut ctx)
    }

    #[test]
    fn pos_version_lets_a_request_of_version_1_and_a_hello_of_major_1_through() {
        let ping = r#"{"v":1,"id":1,"op":"ping","args":{}}"#;
        assert_eq!(version(ping, 0), StageResult::Continue);
        for proto in ["[1,0]", "[1,9]"] {
            let hello = format!(
                r#"{{"v":1,"id":1,"op":"hello","args":{{"proto":{proto},"client":"cli","version":"1"}}}}"#
            );
            assert_eq!(version(&hello, 0), StageResult::Continue, "{proto}");
        }
    }

    #[test]
    fn neg_version_refuses_a_request_of_another_shape_version() {
        for v in [0, 2, 255] {
            let text = format!(r#"{{"v":{v},"id":1,"op":"ping","args":{{}}}}"#);
            assert_eq!(version(&text, 0), StageResult::Reject(invalid()), "{v}");
        }
    }

    #[test]
    fn neg_version_names_the_host_proto_and_agent_count_for_another_major() {
        for proto in ["[2,0]", "[0,9]", "[65535,1]"] {
            let hello = format!(
                r#"{{"v":1,"id":1,"op":"hello","args":{{"proto":{proto},"client":"cli","version":"9","later":true}}}}"#
            );
            assert_eq!(
                version(&hello, 3),
                StageResult::RejectAndClose(ErrorBody {
                    code: ErrorCode::Unsupported,
                    reason: Some("proto".to_owned()),
                    detail: Some(json!({"proto": [1, 0], "agents": 3})),
                }),
                "{proto}"
            );
        }
    }

    #[test]
    fn neg_version_closes_on_hello_arguments_that_are_not_an_object() {
        for args in ["[1,0]", "null", "\"cli\"", "7", "true"] {
            let hello = format!(r#"{{"v":1,"id":1,"op":"hello","args":{args}}}"#);
            assert_eq!(
                version(&hello, 0),
                StageResult::RejectAndClose(invalid()),
                "{args}"
            );
        }
    }

    #[test]
    fn pos_version_leaves_a_proto_it_cannot_read_to_the_argument_check() {
        for args in [
            "{}",
            r#"{"proto":"1.0"}"#,
            r#"{"proto":[1]}"#,
            r#"{"proto":null}"#,
        ] {
            let hello = format!(r#"{{"v":1,"id":1,"op":"hello","args":{args}}}"#);
            assert_eq!(version(&hello, 0), StageResult::Continue, "{args}");
        }
    }

    #[test]
    fn pos_version_does_not_read_the_arguments_of_other_ops() {
        let ping = r#"{"v":1,"id":1,"op":"ping","args":{"proto":[9,9]}}"#;
        assert_eq!(version(ping, 0), StageResult::Continue);
    }

    #[test]
    fn neg_version_and_args_without_a_decoded_request_are_internal_errors() {
        let mut ctx = ctx_of("{}");
        let internal = StageResult::Reject(refusal(ErrorCode::Internal));
        assert_eq!(version_stage(0).run(&mut ctx), internal);
        let args = Args::new(Arc::new(OpTable::new()));
        assert_eq!(args.run(&mut ctx), internal);
    }

    fn only_empty_args(args: &Value) -> Result<(), ErrorBody> {
        if args == &json!({}) {
            Ok(())
        } else {
            Err(invalid())
        }
    }

    fn args_stage() -> Args {
        let table = OpTable::new().with(OpName::Ping, only_empty_args, Box::new(|_| Ok(json!({}))));
        Args::new(Arc::new(table))
    }

    #[test]
    fn pos_args_runs_the_check_of_the_op() {
        let (_, mut ctx) = decode(r#"{"v":1,"id":1,"op":"ping","args":{}}"#);
        assert_eq!(args_stage().run(&mut ctx), StageResult::Continue);
    }

    #[test]
    fn neg_args_refuses_with_the_error_of_the_check() {
        let (_, mut ctx) = decode(r#"{"v":1,"id":1,"op":"ping","args":{"x":1}}"#);
        assert_eq!(args_stage().run(&mut ctx), StageResult::Reject(invalid()));
    }

    /// What the `alive` stage says to a request of `op`, when a look at the client says `there`;
    /// and how often it looked.
    fn alive(op: &str, there: bool) -> (StageResult, usize) {
        let looks = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&looks);
        let table = OpTable::new()
            .with(OpName::Ping, only_empty_args, Box::new(|_| Ok(json!({}))))
            .with_recheck(OpName::Hello, only_empty_args, Box::new(|_| Ok(json!({}))));
        let stage = Alive::new(
            Arc::new(table),
            Arc::new(move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                there
            }),
        );
        let (_, mut ctx) = decode(&format!(r#"{{"v":1,"id":1,"op":"{op}","args":{{}}}}"#));
        (stage.run(&mut ctx), looks.load(Ordering::SeqCst))
    }

    #[test]
    fn pos_an_op_with_the_rule_goes_on_while_its_client_is_there() {
        assert_eq!(alive("hello", true), (StageResult::Continue, 1));
    }

    #[test]
    fn neg_a_client_whose_process_has_gone_or_changed_is_refused() {
        let forbidden = StageResult::Reject(refusal(ErrorCode::Forbidden));
        assert_eq!(alive("hello", false), (forbidden, 1));
    }

    #[test]
    fn neg_an_op_without_the_rule_is_not_asked_about() {
        assert_eq!(alive("ping", false), (StageResult::Continue, 0));
    }

    #[test]
    fn neg_args_of_an_op_with_no_entry_is_unsupported() {
        let (_, mut ctx) = decode(r#"{"v":1,"id":1,"op":"hello","args":{}}"#);
        assert_eq!(
            args_stage().run(&mut ctx),
            StageResult::Reject(refusal(ErrorCode::Unsupported))
        );
    }
}
