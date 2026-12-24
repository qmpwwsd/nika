//! The request pipeline: a fixed chain of stages, then the handler of the op.
//!
//! Every request of a connection passes the same stages in the same order. A stage lets the
//! request go on, refuses it, or refuses it and ends the connection; the first refusal is the
//! answer, and no later stage and no handler runs. The frame size is checked before the pipeline,
//! by `read_frame`.

use std::cell::Cell;
use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::{AgentName, ProjectKey};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{Answer, Request};
use nika_platform::procinfo::PinnedPeer;
use serde_json::{Value, json};

use crate::shared::caller::{Caller, PeerFacts};
use crate::shared::events::Mailbox;
use crate::shared::limiter::CallerKey;
use crate::shared::optable::OpTable;
use crate::shared::takeover::{Duplex, STREAMS_MAX, StreamPlace, Streams, Takeover};

/// What the pipeline knows about the connection a request came in on.
pub(crate) struct ConnInfo {
    /// What the host read about the client's process at the accept. `hello` decides who the
    /// connection is with these, and nothing is read again.
    pub(crate) facts: PeerFacts,
    /// The client's process, pinned at the accept and held for as long as the connection is
    /// (while it is, Windows gives the client's id to no other process). `None` only in a test.
    pub(crate) _pin: Option<PinnedPeer>,
}

#[cfg(test)]
impl ConnInfo {
    /// A connection of the test's own process, accepted now, with nothing read of it.
    pub(crate) fn test() -> Self {
        let at = nika_platform::procinfo::clock_now();
        Self {
            facts: PeerFacts::unread(std::process::id(), at),
            _pin: None,
        }
    }
}

/// One connection's state, and the request being run through the pipeline.
///
/// It lives as long as the connection: who `hello` made it stays to the end, and
/// [`begin`](Self::begin) clears the rest for each new frame.
pub(crate) struct RequestCtx {
    /// The connection.
    pub(crate) conn: ConnInfo,
    /// Who the connection is, once `hello` has been accepted.
    pub(crate) caller: Option<Caller>,
    /// The project and the name of the agent the caller is, or is the hook of; `None` for any
    /// other caller.
    pub(crate) label: Option<(ProjectKey, AgentName)>,
    /// Whom the limits count this connection for, once its `hello` has reached the `rate` stage.
    /// The server reads it after an accepted `hello`.
    pub(crate) key: Option<CallerKey>,
    /// The bytes of the frame being run.
    pub(crate) frame: Vec<u8>,
    /// The `id` of the request, or 0 until `decode` has read one. The answer carries it.
    pub(crate) id: u32,
    /// The request, once `decode` has read one.
    pub(crate) req: Option<Request>,
    /// The op of the request, once `decode` has found it among the ops the host serves.
    pub(crate) op: Option<OpName>,
    /// Set by a handler that answers later: its returned value is then not sent.
    pub(crate) deferred: Cell<Option<Deferred>>,
    /// Where the connection's events wait; `None` in a server without a bus.
    pub(crate) mailbox: Option<Arc<Mailbox>>,
    /// The count of the host's streams; the server gives every connection the same one.
    pub(crate) streams: Streams,
    /// Set by [`take_over`](Self::take_over): runs only if the request's answer is OK.
    pub(crate) takeover: Cell<Option<Takeover>>,
}

/// Writes the one answer of a deferred request on its connection, and then ends the connection.
pub(crate) type AnswerWriter = Box<dyn FnOnce(Result<Value, ErrorBody>) + Send>;

/// A request whose answer comes later. The connection leaves its thread and gives back its slots,
/// and whoever holds the [`AnswerWriter`] it is handed writes the answer.
pub(crate) struct Deferred(Box<dyn FnOnce(AnswerWriter) + Send>);

impl Deferred {
    /// `take` gets the writer once the connection has left its thread.
    pub(crate) fn new(take: impl FnOnce(AnswerWriter) + Send + 'static) -> Self {
        Self(Box::new(take))
    }

    /// Gives the connection's `write` to the one that answers.
    pub(crate) fn hand_over(self, write: AnswerWriter) {
        (self.0)(write);
    }
}

impl RequestCtx {
    /// The state of a connection that has said nothing yet.
    pub(crate) fn new(conn: ConnInfo) -> Self {
        Self {
            conn,
            caller: None,
            label: None,
            key: None,
            frame: Vec::new(),
            id: 0,
            req: None,
            op: None,
            deferred: Cell::new(None),
            mailbox: None,
            streams: Streams::default(),
            takeover: Cell::new(None),
        }
    }

    /// One of the host's stream places, for [`take_over`](Self::take_over). An op asks for it
    /// before it opens a view.
    ///
    /// # Errors
    ///
    /// `unsupported` on a connection that is subscribed to events; `conflict` `limit` when all
    /// the places are taken.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.2 T10 streams a view over it")
    )]
    pub(crate) fn stream_place(&self) -> Result<StreamPlace, ErrorBody> {
        if self.mailbox.as_ref().is_some_and(|held| held.is_wanted()) {
            return Err(refusal(ErrorCode::Unsupported));
        }
        self.streams.claim().ok_or_else(|| {
            let detail = json!({"scope": "streams", "max": STREAMS_MAX});
            conflict(ConflictReason::Limit, Some(detail))
        })
    }

    /// Makes `run` take the connection over once the request's OK answer is sent. An error
    /// answer drops it, and `place` with it.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.2 T10 streams a view over it")
    )]
    pub(crate) fn take_over(&self, place: StreamPlace, run: impl FnOnce(Duplex) + Send + 'static) {
        self.takeover.set(Some(Takeover::new(place, run)));
    }

    /// Starts a new request: keeps what the connection is and drops what the last frame left.
    pub(crate) fn begin(&mut self, frame: Vec<u8>) {
        self.frame = frame;
        self.id = 0;
        self.req = None;
        self.op = None;
        self.deferred.set(None);
        self.takeover.set(None);
    }
}

/// An error body with just a code.
pub(crate) const fn refusal(code: ErrorCode) -> ErrorBody {
    ErrorBody {
        code,
        reason: None,
        detail: None,
    }
}

/// An `invalid` error that names a field of the request and why it was refused. Both are
/// constants, or a path put together from constants, so no text of the request is echoed
/// (rule 9).
pub(crate) fn invalid_field(field: &str, why: &'static str) -> ErrorBody {
    ErrorBody {
        detail: Some(json!({"field": field, "why": why})),
        ..refusal(ErrorCode::Invalid)
    }
}

/// A `conflict` error with its reason, and the facts of it when there are any.
pub(crate) fn conflict(reason: ConflictReason, detail: Option<Value>) -> ErrorBody {
    ErrorBody {
        reason: Some(reason.as_str().to_owned()),
        detail,
        ..refusal(ErrorCode::Conflict)
    }
}

/// What a stage decides about a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StageResult {
    /// The next stage may look at it.
    Continue,
    /// Answer with this error; the connection goes on.
    Reject(ErrorBody),
    /// Answer with this error and end the connection.
    RejectAndClose(ErrorBody),
}

/// One step of the pipeline.
pub(crate) trait Stage: Send + Sync {
    /// The stage's name, as the fixed order lists it.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "only the test that pins the stage order reads the names"
        )
    )]
    fn name(&self) -> &'static str;

    /// Looks at the request in `ctx`, and may add to what `ctx` holds for the later stages.
    fn run(&self, ctx: &mut RequestCtx) -> StageResult;
}

/// What the connection does with the result of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PipelineOutcome {
    /// Send this answer and read the next frame.
    Answer(Answer),
    /// Send this answer and end the connection.
    AnswerAndClose(Answer),
}

impl PipelineOutcome {
    /// The answer, whether or not the connection ends after it.
    const fn answer(&self) -> &Answer {
        match self {
            Self::Answer(answer) | Self::AnswerAndClose(answer) => answer,
        }
    }
}

/// The stages in their fixed order.
pub(crate) struct Pipeline {
    stages: Vec<Box<dyn Stage>>,
}

impl Pipeline {
    /// A pipeline of `stages`, run first to last.
    pub(crate) fn new(stages: Vec<Box<dyn Stage>>) -> Self {
        Self { stages }
    }

    /// The names of the stages, in order.
    #[cfg(test)]
    pub(crate) fn stage_names(&self) -> Vec<&'static str> {
        self.stages.iter().map(|stage| stage.name()).collect()
    }

    /// Runs the request in `ctx` through every stage and then through its handler in `table`.
    ///
    /// A `hello` that is refused leaves the connection without a caller, whichever stage refused
    /// it: only an accepted `hello` makes one. A second `hello` on a connection that has a caller
    /// is refused and leaves that caller as it was.
    pub(crate) fn run(&self, ctx: &mut RequestCtx, table: &OpTable) -> PipelineOutcome {
        let had_caller = ctx.caller.is_some();
        let outcome = self.dispatch(ctx, table);
        let refused = matches!(outcome.answer(), Answer::Err { .. });
        if refused && !had_caller && ctx.op == Some(OpName::Hello) {
            ctx.caller = None;
            ctx.label = None;
            ctx.key = None;
        }
        outcome
    }

    fn dispatch(&self, ctx: &mut RequestCtx, table: &OpTable) -> PipelineOutcome {
        for stage in &self.stages {
            match stage.run(ctx) {
                StageResult::Continue => {}
                StageResult::Reject(err) => {
                    return PipelineOutcome::Answer(Answer::Err { id: ctx.id, err });
                }
                StageResult::RejectAndClose(err) => {
                    return PipelineOutcome::AnswerAndClose(Answer::Err { id: ctx.id, err });
                }
            }
        }
        let id = ctx.id;
        let answer = match ctx.op.and_then(|op| table.get(op)) {
            Some(entry) => match (entry.run)(ctx) {
                Ok(data) => Answer::Ok { id, data },
                Err(err) => Answer::Err { id, err },
            },
            // `decode` lets only the ops of the table through, so this is a stage that was left
            // out: refuse rather than guess.
            None => Answer::Err {
                id,
                err: refusal(ErrorCode::Unsupported),
            },
        };
        PipelineOutcome::Answer(answer)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};

    use super::*;

    type Log = Arc<Mutex<Vec<&'static str>>>;

    /// What a [`Probe`] does when it runs.
    #[derive(Clone)]
    enum Act {
        Pass,
        SetCaller,
        Reject(ErrorCode),
        Close(ErrorCode),
    }

    /// A stage that writes its name to the log and then acts.
    struct Probe {
        name: &'static str,
        act: Act,
        log: Log,
    }

    impl Stage for Probe {
        fn name(&self) -> &'static str {
            self.name
        }

        fn run(&self, ctx: &mut RequestCtx) -> StageResult {
            self.log.lock().unwrap().push(self.name);
            match self.act.clone() {
                Act::Pass => StageResult::Continue,
                Act::SetCaller => {
                    ctx.caller = Some(Caller::User);
                    ctx.label = Some(label());
                    ctx.key = Some(CallerKey::User);
                    StageResult::Continue
                }
                Act::Reject(code) => StageResult::Reject(refusal(code)),
                Act::Close(code) => StageResult::RejectAndClose(refusal(code)),
            }
        }
    }

    fn label() -> (ProjectKey, AgentName) {
        (
            ProjectKey::parse("2222222222222222").unwrap(),
            AgentName::parse("demo").unwrap(),
        )
    }

    fn pipeline(acts: &[(&'static str, Act)]) -> (Pipeline, Log) {
        let log = Log::default();
        let stages = acts
            .iter()
            .map(|(name, act)| {
                Box::new(Probe {
                    name,
                    act: act.clone(),
                    log: Arc::clone(&log),
                }) as Box<dyn Stage>
            })
            .collect();
        (Pipeline::new(stages), log)
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "has the signature of an `ArgCheck`"
    )]
    fn check_all(_: &Value) -> Result<(), ErrorBody> {
        Ok(())
    }

    /// A table whose `ping` answers with the id it was run for, and counts its runs.
    fn table(runs: &Log) -> OpTable {
        let runs = Arc::clone(runs);
        let run = move |ctx: &RequestCtx| {
            runs.lock().unwrap().push("handler");
            Ok(json!({"id": ctx.id}))
        };
        OpTable::new().with(OpName::Ping, check_all, Box::new(run))
    }

    fn ctx(op: Option<OpName>, id: u32) -> RequestCtx {
        let mut ctx = RequestCtx::new(ConnInfo::test());
        ctx.begin(Vec::new());
        ctx.op = op;
        ctx.id = id;
        ctx
    }

    #[test]
    fn pos_invalid_field_names_a_constant_field() {
        assert_eq!(
            serde_json::to_value(invalid_field("path", "must be an absolute path")).unwrap(),
            json!({"code": "invalid", "detail": {"field": "path", "why": "must be an absolute path"}})
        );
    }

    #[test]
    fn pos_conflict_carries_its_reason_and_detail() {
        assert_eq!(
            serde_json::to_value(conflict(
                ConflictReason::ConfigFull,
                Some(json!({"max": 262_144}))
            ))
            .unwrap(),
            json!({"code": "conflict", "reason": "config-full", "detail": {"max": 262_144}})
        );
    }

    #[test]
    fn neg_conflict_without_detail_leaves_it_out() {
        assert_eq!(
            serde_json::to_value(conflict(ConflictReason::Limit, None)).unwrap(),
            json!({"code": "conflict", "reason": "limit"})
        );
    }

    #[test]
    fn pos_stages_run_in_the_order_given_and_then_the_handler() {
        let (pipeline, log) = pipeline(&[("a", Act::Pass), ("b", Act::Pass), ("c", Act::Pass)]);
        assert_eq!(pipeline.stage_names(), ["a", "b", "c"]);
        let table = table(&log);
        let mut ctx = ctx(Some(OpName::Ping), 9);
        let outcome = pipeline.run(&mut ctx, &table);
        assert_eq!(
            outcome,
            PipelineOutcome::Answer(Answer::Ok {
                id: 9,
                data: json!({"id": 9})
            })
        );
        assert_eq!(*log.lock().unwrap(), ["a", "b", "c", "handler"]);
    }

    #[test]
    fn neg_a_reject_is_the_answer_and_no_later_stage_or_handler_runs() {
        let (pipeline, log) = pipeline(&[
            ("a", Act::Pass),
            ("b", Act::Reject(ErrorCode::Forbidden)),
            ("c", Act::Pass),
        ]);
        let table = table(&log);
        let mut ctx = ctx(Some(OpName::Ping), 4);
        assert_eq!(
            pipeline.run(&mut ctx, &table),
            PipelineOutcome::Answer(Answer::Err {
                id: 4,
                err: refusal(ErrorCode::Forbidden)
            })
        );
        assert_eq!(*log.lock().unwrap(), ["a", "b"]);
    }

    #[test]
    fn neg_a_reject_and_close_answers_and_ends_the_connection() {
        let (pipeline, log) = pipeline(&[("a", Act::Close(ErrorCode::Invalid)), ("b", Act::Pass)]);
        let table = table(&log);
        let mut ctx = ctx(Some(OpName::Ping), 0);
        assert_eq!(
            pipeline.run(&mut ctx, &table),
            PipelineOutcome::AnswerAndClose(Answer::Err {
                id: 0,
                err: refusal(ErrorCode::Invalid)
            })
        );
        assert_eq!(*log.lock().unwrap(), ["a"]);
    }

    #[test]
    fn neg_a_handler_error_is_the_answer() {
        let failing = OpTable::new().with(
            OpName::Ping,
            check_all,
            Box::new(|_| Err(refusal(ErrorCode::Internal))),
        );
        let (pipeline, _) = pipeline(&[("a", Act::Pass)]);
        let mut ctx = ctx(Some(OpName::Ping), 2);
        assert_eq!(
            pipeline.run(&mut ctx, &failing),
            PipelineOutcome::Answer(Answer::Err {
                id: 2,
                err: refusal(ErrorCode::Internal)
            })
        );
    }

    #[test]
    fn neg_an_op_the_table_does_not_hold_is_unsupported() {
        let (pipeline, log) = pipeline(&[("a", Act::Pass)]);
        let table = table(&log);
        for op in [None, Some(OpName::Status)] {
            let mut ctx = ctx(op, 3);
            assert_eq!(
                pipeline.run(&mut ctx, &table),
                PipelineOutcome::Answer(Answer::Err {
                    id: 3,
                    err: refusal(ErrorCode::Unsupported)
                }),
                "{op:?}"
            );
        }
        assert!(!log.lock().unwrap().contains(&"handler"));
    }

    #[test]
    fn pos_an_accepted_hello_keeps_its_caller() {
        let (pipeline, log) = pipeline(&[("identity", Act::SetCaller)]);
        let table = OpTable::new().with(OpName::Hello, check_all, Box::new(|_| Ok(json!({}))));
        let mut ctx = ctx(Some(OpName::Hello), 1);
        let outcome = pipeline.run(&mut ctx, &table);
        assert!(matches!(
            outcome,
            PipelineOutcome::Answer(Answer::Ok { .. })
        ));
        assert_eq!(ctx.caller, Some(Caller::User));
        assert_eq!(ctx.key, Some(CallerKey::User));
        assert_eq!(*log.lock().unwrap(), ["identity"]);
    }

    #[test]
    fn neg_a_hello_refused_after_the_caller_was_set_leaves_no_caller() {
        let (pipeline, log) = pipeline(&[
            ("identity", Act::SetCaller),
            ("args", Act::Reject(ErrorCode::Invalid)),
        ]);
        let table = table(&log);
        let mut ctx = ctx(Some(OpName::Hello), 1);
        let outcome = pipeline.run(&mut ctx, &table);
        assert!(matches!(
            outcome,
            PipelineOutcome::Answer(Answer::Err { .. })
        ));
        assert_eq!((ctx.caller, ctx.key), (None, None));
        assert_eq!(ctx.label, None);
    }

    #[test]
    fn neg_a_second_hello_that_is_refused_keeps_the_first_caller() {
        let (pipeline, log) = pipeline(&[("identity", Act::Reject(ErrorCode::Invalid))]);
        let table = table(&log);
        let mut ctx = ctx(Some(OpName::Hello), 2);
        ctx.caller = Some(Caller::User);
        ctx.key = Some(CallerKey::User);
        let outcome = pipeline.run(&mut ctx, &table);
        assert!(matches!(
            outcome,
            PipelineOutcome::Answer(Answer::Err { .. })
        ));
        assert_eq!(ctx.caller, Some(Caller::User));
        assert_eq!(ctx.key, Some(CallerKey::User));
    }

    #[test]
    fn neg_a_refusal_of_another_op_keeps_the_caller() {
        let (pipeline, log) = pipeline(&[("caps", Act::Reject(ErrorCode::Forbidden))]);
        let table = table(&log);
        let mut ctx = ctx(Some(OpName::Ping), 5);
        ctx.caller = Some(Caller::User);
        pipeline.run(&mut ctx, &table);
        assert_eq!(ctx.caller, Some(Caller::User));
    }

    #[test]
    fn pos_begin_drops_the_last_request_and_keeps_the_connection() {
        let mut ctx = ctx(Some(OpName::Ping), 8);
        ctx.caller = Some(Caller::User);
        ctx.label = Some(label());
        ctx.key = Some(CallerKey::User);
        ctx.req = Some(Request::new(8, "ping", json!({})));
        ctx.begin(b"next".to_vec());
        assert_eq!(ctx.frame, b"next");
        assert_eq!((ctx.id, ctx.req, ctx.op), (0, None, None));
        assert_eq!(ctx.caller, Some(Caller::User));
        assert_eq!(ctx.label, Some(label()));
        assert_eq!(ctx.key, Some(CallerKey::User));
    }
}
