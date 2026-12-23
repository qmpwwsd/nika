//! The read ops on the wire. A request is judged in one order: ids, then `limit` and `before`,
//! and only then is anything looked up.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{SessionId, SubagentId};
use nika_kernel::ops::OpName;
use nika_kernel::view::{LIMIT_DEFAULT, LIMIT_MAX, PageRequest};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json, to_value};

use crate::features::read::app::ReadService;
use crate::features::read::domain::ReadError;
use crate::shared::fields::integer;
use crate::shared::op_args::{args, parsed};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{invalid_field, refusal};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryArgs {
    session: Value,
    #[serde(default, deserialize_with = "given")]
    before: Option<Value>,
    #[serde(default, deserialize_with = "given")]
    limit: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubagentArgs {
    session: Value,
    agent: Value,
    #[serde(default, deserialize_with = "given")]
    before: Option<Value>,
    #[serde(default, deserialize_with = "given")]
    limit: Option<Value>,
}

/// An argument that is there, `null` included: only a missing one takes its default.
fn given<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportArgs {
    session: Value,
}

/// What a page is asked of.
struct PageOf {
    session: SessionId,
    agent: Option<SubagentId>,
    request: PageRequest,
}

/// `value` as an id; anything else names nothing.
fn id<T, E>(value: &Value, parse: impl Fn(&str) -> Result<T, E>) -> Result<T, ErrorBody> {
    let id = value.as_str().and_then(|text| parse(text).ok());
    id.ok_or_else(|| refusal(ErrorCode::NotFound))
}

fn page_request(limit: Option<Value>, before: Option<Value>) -> Result<PageRequest, ErrorBody> {
    let limit = match limit {
        None => LIMIT_DEFAULT,
        Some(value) => integer(&value, 1, u64::from(LIMIT_MAX))
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| invalid_field("limit", "must be an integer from 1 to 200"))?,
    };
    let before = before
        .map(|value| {
            value
                .as_u64()
                .ok_or_else(|| invalid_field("before", "must be a byte offset"))
        })
        .transpose()?;
    Ok(PageRequest { before, limit })
}

fn history_args(args: &Value) -> Result<PageOf, ErrorBody> {
    let args: HistoryArgs = parsed(args)?;
    Ok(PageOf {
        session: id(&args.session, SessionId::parse)?,
        agent: None,
        request: page_request(args.limit, args.before)?,
    })
}

fn subagent_args(args: &Value) -> Result<PageOf, ErrorBody> {
    let args: SubagentArgs = parsed(args)?;
    Ok(PageOf {
        session: id(&args.session, SessionId::parse)?,
        agent: Some(id(&args.agent, SubagentId::parse)?),
        request: page_request(args.limit, args.before)?,
    })
}

fn report_args(args: &Value) -> Result<SessionId, ErrorBody> {
    let args: ReportArgs = parsed(args)?;
    id(&args.session, SessionId::parse)
}

fn refused(error: ReadError) -> ErrorBody {
    match error {
        ReadError::BeforePastEnd => invalid_field("before", "is past the end of the transcript"),
        ReadError::NoSubagent | ReadError::Unreadable => refusal(ErrorCode::NotFound),
    }
}

fn page(service: &ReadService, of: &PageOf) -> Result<Value, ErrorBody> {
    let page = service.page(&of.session, of.agent.as_ref(), &of.request);
    to_value(page.map_err(refused)?).map_err(|_| refusal(ErrorCode::Internal))
}

/// Adds `history.page`, `subagent.page` and `report.get` to `table`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 15 of E3.2 builds the host's table with it")
)]
pub(crate) fn register(table: OpTable, service: &Arc<ReadService>) -> OpTable {
    let for_history = Arc::clone(service);
    let for_subagent = Arc::clone(service);
    let for_report = Arc::clone(service);
    table
        .with(
            OpName::HistoryPage,
            |args| history_args(args).map(drop),
            Box::new(move |ctx| page(&for_history, &history_args(args(ctx)?)?)),
        )
        .with(
            OpName::SubagentPage,
            |args| subagent_args(args).map(drop),
            Box::new(move |ctx| page(&for_subagent, &subagent_args(args(ctx)?)?)),
        )
        .with(
            OpName::ReportGet,
            |args| report_args(args).map(drop),
            Box::new(move |ctx| {
                let session = report_args(args(ctx)?)?;
                let report = for_report.report(&session).map_err(refused)?;
                Ok(json!({
                    "name": report.name,
                    "text": report.text,
                    "truncated": report.truncated,
                }))
            }),
        )
}
