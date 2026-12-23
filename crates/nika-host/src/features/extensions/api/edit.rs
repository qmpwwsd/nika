//! `skills.preview` and `skills.apply` on the wire. No error of theirs holds a path or a word of
//! the text.

use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::{ProjectKey, SkillName};
use nika_kernel::ops::OpName;
use nika_kernel::view::{DiffHunk, DiffLine, PAGE_MAX, SkillPreview};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, to_value, to_vec};

use crate::features::extensions::app::{EditError, ExtensionsService};
use crate::features::extensions::domain::edit::TextProblem;
use crate::features::extensions::domain::{FileRefusal, ReadProblem};
use crate::shared::op_args::{args, parsed};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{conflict, invalid_field, refusal};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewArgs {
    project: ProjectKey,
    name: Value,
    text: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyArgs {
    project: ProjectKey,
    name: Value,
    text: Value,
    hash: Value,
}

/// The skill and the text a request names.
struct Edit {
    project: ProjectKey,
    name: SkillName,
    text: String,
}

/// Adds the ops of a skill's text to `table`.
pub(super) fn register(table: OpTable, extensions: &Arc<ExtensionsService>) -> OpTable {
    let for_preview = Arc::clone(extensions);
    let for_apply = Arc::clone(extensions);
    table
        .with(
            OpName::SkillsPreview,
            |args| preview_args(args).map(drop),
            Box::new(move |ctx| {
                let Edit {
                    project,
                    name,
                    text,
                } = preview_args(args(ctx)?)?;
                let preview = for_preview.preview(&project, &name, &text).map_err(error)?;
                to_value(cut(preview)?).map_err(|_| refusal(ErrorCode::Internal))
            }),
        )
        .with(
            OpName::SkillsApply,
            |args| apply_args(args).map(drop),
            Box::new(move |ctx| {
                let (edit, hash) = apply_args(args(ctx)?)?;
                let applied = for_apply
                    .apply(&edit.project, &edit.name, &edit.text, &hash)
                    .map_err(error)?;
                to_value(applied).map_err(|_| refusal(ErrorCode::Internal))
            }),
        )
}

/// `{"project": key, "name": folder, "text": text}`.
fn preview_args(args: &Value) -> Result<Edit, ErrorBody> {
    let PreviewArgs {
        project,
        name,
        text,
    } = parsed(args)?;
    edit(project, &name, text)
}

/// The arguments of a preview and its `hash`.
fn apply_args(args: &Value) -> Result<(Edit, String), ErrorBody> {
    let ApplyArgs {
        project,
        name,
        text,
        hash,
    } = parsed(args)?;
    let edit = edit(project, &name, text)?;
    let Value::String(hash) = hash else {
        return Err(invalid_field("hash", "must be the hash of a preview"));
    };
    Ok((edit, hash))
}

fn edit(project: ProjectKey, name: &Value, text: Value) -> Result<Edit, ErrorBody> {
    let name = name
        .as_str()
        .and_then(|name| SkillName::parse(name).ok())
        .ok_or_else(|| invalid_field("name", "must be a skill name"))?;
    let Value::String(text) = text else {
        return Err(invalid_field("text", "must be a text"));
    };
    Ok(Edit {
        project,
        name,
        text,
    })
}

fn error(error: EditError) -> ErrorBody {
    let refused = |why: &str| conflict(ConflictReason::FileRefused, Some(json!({"why": why})));
    match error {
        EditError::Text(problem) => invalid_field(
            "text",
            match problem {
                TextProblem::ControlCharacter => "holds a control character",
                TextProblem::TooLarge => "must be at most 65536 bytes",
                TextProblem::NoDescription => {
                    "must start with a closed --- header that has a description"
                }
            },
        ),
        EditError::NoProject => refusal(ErrorCode::NotFound),
        EditError::NoSkill | EditError::File(ReadProblem::Missing) => {
            conflict(ConflictReason::SkillMissing, None)
        }
        EditError::Unkept(reason) => to_value(reason)
            .ok()
            .as_ref()
            .and_then(Value::as_str)
            .map_or_else(|| refusal(ErrorCode::Internal), refused),
        EditError::Changed => conflict(ConflictReason::Changed, None),
        EditError::File(ReadProblem::Refused(why)) => refused(word(why)),
        EditError::File(ReadProblem::Unavailable) => refusal(ErrorCode::Unavailable),
    }
}

const fn word(why: FileRefusal) -> &'static str {
    match why {
        FileRefusal::Link => "link",
        FileRefusal::NotRegular => "not-regular",
        FileRefusal::NotAFolder => "not-a-folder",
        FileRefusal::ForeignOwner => "foreign-owner",
        FileRefusal::LooseMode => "loose-mode",
        FileRefusal::TooLarge => "too-large",
        FileRefusal::Escaped => "escaped",
        FileRefusal::BadName => "bad-name",
    }
}

fn size(value: &impl Serialize) -> Result<usize, ErrorBody> {
    let bytes = to_vec(value).map_err(|_| refusal(ErrorCode::Internal))?;
    Ok(bytes.len())
}

/// `preview` with its diff cut at a line, so that the encoded answer is at most [`PAGE_MAX`];
/// `more` counts the lines left out.
fn cut(mut preview: SkillPreview) -> Result<SkillPreview, ErrorBody> {
    let hunks = std::mem::take(&mut preview.diff);
    let total: usize = hunks.iter().map(|hunk| hunk.lines.len()).sum();
    // The answer with no hunk and the longest count.
    preview.more = u32::MAX;
    let mut used = size(&preview)?;
    let mut shown = 0;
    'hunks: for mut hunk in hunks {
        let lines = std::mem::take(&mut hunk.lines);
        // With a comma, for the hunk as for each line.
        used += size(&hunk)? + 1;
        let mut kept = Vec::new();
        for line in lines {
            used += size(&line)? + 1;
            if used > PAGE_MAX {
                push(&mut preview.diff, hunk, kept);
                break 'hunks;
            }
            kept.push(line);
            shown += 1;
        }
        push(&mut preview.diff, hunk, kept);
    }
    preview.more = u32::try_from(total - shown).unwrap_or(u32::MAX);
    Ok(preview)
}

/// Adds `hunk` with `lines` to `hunks`, unless none of its lines fits.
fn push(hunks: &mut Vec<DiffHunk>, mut hunk: DiffHunk, lines: Vec<DiffLine>) {
    if !lines.is_empty() {
        hunk.lines = lines;
        hunks.push(hunk);
    }
}
