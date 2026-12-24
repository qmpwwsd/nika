//! The read ops on the wire. A request is judged in one order: ids, then `limit` and `before`,
//! and only then is anything looked up.

use std::sync::Arc;

use nika_kernel::base64::encode;
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{ImageRef, SessionId, SubagentId};
use nika_kernel::ops::OpName;
use nika_kernel::view::{
    ImagePiece, LIMIT_DEFAULT, LIMIT_MAX, PIECE_MAX, PageRequest, UsageGroup, UsagePeriod,
};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, from_value, json, to_value};

use crate::features::read::app::ReadService;
use crate::features::read::app::usage::UsageService;
use crate::features::read::domain::{PictureError, ReadError};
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageArgs {
    session: Value,
    #[serde(default, deserialize_with = "given")]
    agent: Option<Value>,
    r#ref: Value,
    #[serde(default, deserialize_with = "given")]
    offset: Option<Value>,
}

/// A missing argument is `null`, so that both are refused by their field.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UsageArgs {
    #[serde(default)]
    period: Value,
    #[serde(default)]
    group: Value,
}

/// The piece of a picture that is asked for.
struct PieceOf {
    session: SessionId,
    agent: Option<SubagentId>,
    image: ImageRef,
    offset: u64,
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

fn image_args(args: &Value) -> Result<PieceOf, ErrorBody> {
    let args: ImageArgs = parsed(args)?;
    let session = id(&args.session, SessionId::parse)?;
    let agent = args.agent.map(|agent| id(&agent, SubagentId::parse));
    let agent = agent.transpose()?;
    let image = id(&args.r#ref, ImageRef::parse)?;
    let offset = args.offset.map_or(Ok(0), |offset| {
        offset
            .as_u64()
            .ok_or_else(|| invalid_field("offset", "must be a byte offset"))
    })?;
    Ok(PieceOf {
        session,
        agent,
        image,
        offset,
    })
}

fn refused_picture(error: PictureError) -> ErrorBody {
    let unsupported = |reason: &str| ErrorBody {
        reason: Some(reason.to_owned()),
        ..refusal(ErrorCode::Unsupported)
    };
    match error {
        PictureError::NotThere => refusal(ErrorCode::NotFound),
        PictureError::NotImage => unsupported("not-image"),
        PictureError::TooLarge => unsupported("too-large"),
    }
}

/// At most [`PIECE_MAX`] bytes of the picture, from `offset`.
fn piece(service: &ReadService, of: &PieceOf) -> Result<Value, ErrorBody> {
    let picture = service
        .picture(&of.session, of.agent.as_ref(), &of.image)
        .map_err(refused_picture)?;
    let size = picture.bytes.len();
    let start = usize::try_from(of.offset)
        .ok()
        .filter(|&start| start < size);
    let start = start.ok_or_else(|| invalid_field("offset", "is past the end of the picture"))?;
    let end = size.min(start.saturating_add(PIECE_MAX));
    let piece = ImagePiece {
        r#type: picture.kind,
        size: size as u64,
        offset: of.offset,
        data: encode(picture.bytes.get(start..end).unwrap_or_default()),
    };
    to_value(piece).map_err(|_| refusal(ErrorCode::Internal))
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

fn usage_args(args: &Value) -> Result<(UsagePeriod, UsageGroup), ErrorBody> {
    let args: UsageArgs = parsed(args)?;
    let period =
        from_value(args.period).map_err(|_| invalid_field("period", "must be 24h, 7d or 30d"))?;
    let group = from_value(args.group)
        .map_err(|_| invalid_field("group", "must be project, model or kind"))?;
    Ok((period, group))
}

/// Adds `usage.summary` to `table`.
pub(crate) fn register_usage(table: OpTable, service: &Arc<UsageService>) -> OpTable {
    let service = Arc::clone(service);
    table.with(
        OpName::UsageSummary,
        |args| usage_args(args).map(drop),
        Box::new(move |ctx| {
            let (period, group) = usage_args(args(ctx)?)?;
            let summary = service.summary(period, group);
            to_value(summary).map_err(|_| refusal(ErrorCode::Internal))
        }),
    )
}

/// Adds `history.page`, `subagent.page`, `report.get` and `image.get` to `table`.
pub(crate) fn register(table: OpTable, service: &Arc<ReadService>) -> OpTable {
    let for_history = Arc::clone(service);
    let for_subagent = Arc::clone(service);
    let for_report = Arc::clone(service);
    let for_image = Arc::clone(service);
    table
        .with(
            OpName::ImageGet,
            |args| image_args(args).map(drop),
            Box::new(move |ctx| piece(&for_image, &image_args(args(ctx)?)?)),
        )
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
