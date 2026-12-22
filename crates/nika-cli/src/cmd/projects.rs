//! `nika projects`: list the projects nika knows, add the folder of one, or take one off the list.
//!
//! The command only makes `<dir>` absolute, which reads no disk. The host resolves and judges the
//! folder; a refusal is one line that says what to do, and no line holds the text that was given.
//!
//! `projects.add` and `projects.remove` are sent once. When the answer does not come, the list may
//! or may not have changed, and the line says to look.

use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::path;

use nika_kernel::client::ClientError;
use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::ProjectKey;
use nika_kernel::ops::OpName;
use serde_json::{Value, from_value, json};

use crate::cmd::link::{Failure, Link, connect, with_local_link};
use crate::{exit, out};

/// The line for a folder whose path cannot be sent.
const NOT_TEXT: &str = "the path of the folder is not UTF-8 text: nika cannot add it";

/// The line for an empty `<dir>`.
const NO_DIR: &str = "give the path of a folder";

/// The line for a relative `<dir>` when the current folder cannot be read.
const NO_HERE: &str = "cannot tell which folder this is: give the full path of the folder";

/// What `nika projects` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProjectsCmd {
    /// List the projects, as JSON when `json` is set.
    List { json: bool },
    /// Add the folder `dir`.
    Add { dir: OsString },
    /// Take the project of `key` off the list.
    Remove { key: String },
}

/// The request that is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    List,
    Add,
    Remove,
}

impl Op {
    const fn name(self) -> OpName {
        match self {
            Self::List => OpName::ProjectsList,
            Self::Add => OpName::ProjectsAdd,
            Self::Remove => OpName::ProjectsRemove,
        }
    }

    /// The line for an answer that did not come, or cannot be read.
    const fn unknown(self) -> &'static str {
        match self {
            Self::List => "no answer the command can read: run `nika projects list` again",
            Self::Add => {
                "no answer the command can read: run `nika projects list` to see whether the \
                 project was added"
            }
            Self::Remove => {
                "no answer the command can read: run `nika projects list` to see whether the \
                 project was removed"
            }
        }
    }
}

/// What a command that did its work prints.
enum Printed {
    Text(String),
    Json(Value),
}

/// Why nothing was done, or nothing is known to be.
enum Stop {
    /// The command line holds what cannot be sent: exit 2.
    Usage(&'static str),
    /// It could not be done: exit 1.
    Failed(&'static str),
    /// The host refused the request.
    Host(Op, ErrorBody),
    /// No host that would take the request.
    Link(Failure),
}

impl Stop {
    /// Says why on stderr, in one line, and returns the exit code.
    fn report(&self) -> u8 {
        match self {
            Self::Usage(line) => {
                out::error(format_args!("{line}"));
                exit::USAGE
            }
            Self::Failed(line) => {
                out::error(format_args!("{line}"));
                exit::RUNTIME
            }
            Self::Host(op, body) => {
                let line = host_line(*op, body).unwrap_or_else(|| {
                    out::host_text(&ClientError::Remote(body.clone()).to_string())
                });
                out::error(format_args!("{line}"));
                exit::for_code(body.code)
            }
            Self::Link(failure) => {
                failure.report();
                failure.exit_code()
            }
        }
    }
}

/// What to say for the refusals that `op` can answer with; `None` for any other.
fn host_line(op: Op, body: &ErrorBody) -> Option<String> {
    let reason = |wanted: ConflictReason| body.reason.as_deref() == Some(wanted.as_str());
    let line = match (op, body.code) {
        (Op::Add, ErrorCode::Invalid) => {
            let why = body.detail.as_ref()?.get("why")?.as_str()?;
            return Some(format!(
                "the host refused the folder: {}",
                out::host_text(why)
            ));
        }
        (Op::Add, ErrorCode::NotFound) => "folder not found: give the path of a folder that exists",
        (Op::Add, ErrorCode::Conflict) if reason(ConflictReason::Limit) => {
            "nika keeps at most 100 projects: remove one with `nika projects remove <key>`"
        }
        (Op::Remove, ErrorCode::NotFound | ErrorCode::Invalid) => {
            "no project has this key: run `nika projects list` to see the keys"
        }
        // The host gives `detail` only when the new file would be too large; a file that is too
        // large already cannot be saved at all, not even with a project less.
        (_, ErrorCode::Conflict) if reason(ConflictReason::ConfigFull) => {
            if op == Op::Remove || body.detail.is_none() {
                "config.json is too large: make it smaller by hand, then run the command again"
            } else {
                "config.json would grow too large: take a project off the list first"
            }
        }
        (_, ErrorCode::Forbidden) => "the host refused: run this from your own terminal",
        (Op::Add | Op::Remove, ErrorCode::Unavailable) => {
            "the host cannot save config.json: check that the file and its folder can be read \
             and written"
        }
        _ => return None,
    };
    Some(line.to_owned())
}

/// Runs `nika projects` and returns the exit code.
pub(crate) fn run(cmd: &ProjectsCmd) -> u8 {
    let done = match cmd {
        ProjectsCmd::List { json } => list(*json),
        ProjectsCmd::Add { dir } => add(dir),
        ProjectsCmd::Remove { key } => remove(key),
    };
    match done {
        Ok(Printed::Text(text)) => out::stdout(|w| w.write_all(text.as_bytes())),
        Ok(Printed::Json(reply)) => out::stdout(|w| out::print_json(w, &reply)),
        Err(stop) => stop.report(),
    }
}

fn list(as_json: bool) -> Result<Printed, Stop> {
    let reply = send(Op::List, json!({}))?;
    if as_json {
        return Ok(Printed::Json(reply));
    }
    for line in said_of_the_file(&reply) {
        out::error(format_args!("{line}"));
    }
    list_text(&reply)
        .map(Printed::Text)
        .ok_or(Stop::Failed(Op::List.unknown()))
}

fn add(dir: &OsStr) -> Result<Printed, Stop> {
    let path = absolute(dir)?;
    let reply = send(Op::Add, json!({"path": path}))?;
    added_line(&reply)
        .map(Printed::Text)
        .ok_or(Stop::Failed(Op::Add.unknown()))
}

fn remove(key: &str) -> Result<Printed, Stop> {
    send(Op::Remove, json!({"key": key}))?;
    // The host took it, so it has the shape of a key.
    Ok(Printed::Text(format!("removed {}\n", out::host_text(key))))
}

/// `dir` as an absolute path. No link is followed and nothing is looked up: that is the host's.
fn absolute(dir: &OsStr) -> Result<String, Stop> {
    let path = path::absolute(dir).map_err(|error| {
        if error.kind() == ErrorKind::InvalidInput {
            Stop::Usage(NO_DIR)
        } else {
            Stop::Failed(NO_HERE)
        }
    })?;
    path.into_os_string()
        .into_string()
        .map_err(|_| Stop::Usage(NOT_TEXT))
}

/// Sends `op` with `args` to the host, once, and gives its answer.
fn send(op: Op, args: Value) -> Result<Value, Stop> {
    with_local_link(|link| Ok(ask(link, op, args)))
        .map_err(Stop::Link)
        .flatten()
}

fn ask(link: &Link<'_>, op: Op, args: Value) -> Result<Value, Stop> {
    let mut client = connect(link).map_err(Stop::Link)?;
    client.call(op.name(), args).map_err(|error| match error {
        ClientError::Remote(body) => Stop::Host(op, body),
        _ => Stop::Failed(op.unknown()),
    })
}

/// The key and the name of a project of an answer, safe to print.
fn key_and_name(project: &Value) -> Option<(ProjectKey, String)> {
    let key = from_value(project.get("key")?.clone()).ok()?;
    let name = out::host_text(project.get("name")?.as_str()?);
    Some((key, name))
}

/// `added <key> <name>`, or `already added <key> <name>`.
fn added_line(reply: &Value) -> Option<String> {
    let (key, name) = key_and_name(reply.get("project")?)?;
    let done = if reply.get("added")?.as_bool()? {
        "added"
    } else {
        "already added"
    };
    Some(format!("{done} {} {name}\n", key.as_str()))
}

/// The warnings, then the notices, of an answer of `projects.list`, safe to print. An answer
/// without both lists, or with an entry that is no string, says nothing.
fn said_of_the_file(reply: &Value) -> Vec<String> {
    let lines = |field: &str| -> Option<Vec<String>> {
        let entries = reply.get(field)?.as_array()?.iter();
        entries
            .map(|line| line.as_str().map(out::host_text))
            .collect()
    };
    match (lines("warnings"), lines("notices")) {
        (Some(warnings), Some(notices)) => [warnings, notices].concat(),
        _ => Vec::new(),
    }
}

/// One line `<key>  <name>  <dir>` for each project.
fn list_text(reply: &Value) -> Option<String> {
    let mut text = String::new();
    for project in reply.get("projects")?.as_array()? {
        let (key, name) = key_and_name(project)?;
        let dir = out::host_text(project.get("dir")?.as_str()?);
        text.extend([key.as_str(), "  ", &name, "  ", &dir, "\n"]);
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "1111111111111111";

    fn body(code: ErrorCode) -> ErrorBody {
        ErrorBody {
            code,
            reason: None,
            detail: None,
        }
    }

    #[test]
    fn pos_the_lines_of_an_add_and_of_a_list() {
        let project = json!({"key": KEY, "name": "demo", "dir": "~/demo"});

        for (added, word) in [(true, "added"), (false, "already added")] {
            let reply = json!({"project": project, "added": added});
            assert_eq!(added_line(&reply), Some(format!("{word} {KEY} demo\n")));
        }
        assert_eq!(
            list_text(&json!({"projects": [project]})),
            Some(format!("{KEY}  demo  ~/demo\n"))
        );
        assert_eq!(list_text(&json!({"projects": []})), Some(String::new()));
    }

    #[test]
    fn neg_an_answer_of_another_shape_prints_nothing_of_it() {
        for reply in [
            json!({}),
            json!({"project": {"key": "\u{1b}[31m", "name": "demo"}, "added": true}),
            json!({"project": {"key": KEY}, "added": true}),
            json!({"project": {"key": KEY, "name": "demo"}}),
        ] {
            assert_eq!(added_line(&reply), None, "{reply}");
        }
        for reply in [
            json!({}),
            json!({"projects": {}}),
            json!({"projects": [{"key": KEY, "name": "demo"}]}),
        ] {
            assert_eq!(list_text(&reply), None, "{reply}");
        }
    }

    #[test]
    fn neg_a_control_character_of_a_name_or_a_dir_is_escaped() {
        let reply = json!({"projects": [{"key": KEY, "name": "a\u{1b}", "dir": "/b\n"}]});

        assert_eq!(
            list_text(&reply),
            Some(format!("{KEY}  a\\u{{1b}}  /b\\n\n"))
        );
    }

    #[test]
    fn pos_the_warnings_of_a_list_come_before_the_notices() {
        let reply = json!({"projects": [], "warnings": ["w1", "w2"], "notices": ["n1"]});

        assert_eq!(said_of_the_file(&reply), ["w1", "w2", "n1"]);
    }

    #[test]
    fn neg_a_control_character_of_a_warning_is_escaped() {
        let reply = json!({"warnings": ["a\u{1b}\n"], "notices": []});

        assert_eq!(said_of_the_file(&reply), ["a\\u{1b}\\n"]);
    }

    #[test]
    fn neg_an_answer_without_the_lists_or_with_a_number_says_nothing_of_the_file() {
        for reply in [
            json!({}),
            json!({"projects": []}),
            json!({"warnings": ["w"]}),
            json!({"notices": ["n"]}),
            json!({"warnings": "w", "notices": []}),
            json!({"warnings": ["w", 3], "notices": ["n"]}),
            json!({"warnings": ["w"], "notices": [3]}),
        ] {
            assert_eq!(said_of_the_file(&reply), Vec::<String>::new(), "{reply}");
        }
    }

    #[test]
    fn neg_each_refusal_says_what_to_do() {
        let full = ErrorBody {
            reason: Some(ConflictReason::ConfigFull.as_str().to_owned()),
            ..body(ErrorCode::Conflict)
        };
        let limit = ErrorBody {
            reason: Some(ConflictReason::Limit.as_str().to_owned()),
            ..body(ErrorCode::Conflict)
        };
        // The host gives `detail` only when the new file would be too large.
        let would_be_full = ErrorBody {
            detail: Some(json!({"max": 262_144})),
            ..full.clone()
        };
        let smaller = "config.json is too large: make it smaller by hand, then run the command \
                       again";
        for (op, refusal, part) in [
            (Op::Add, &limit, "at most 100 projects"),
            (
                Op::Add,
                &would_be_full,
                "would grow too large: take a project off the list first",
            ),
            (Op::Add, &full, smaller),
            (Op::Remove, &full, smaller),
            (Op::Remove, &would_be_full, smaller),
            (Op::Add, &body(ErrorCode::Unavailable), "config.json"),
            (Op::Remove, &body(ErrorCode::Unavailable), "config.json"),
            (Op::Add, &body(ErrorCode::Forbidden), "own terminal"),
            (Op::Remove, &body(ErrorCode::NotFound), "nika projects list"),
        ] {
            let line = host_line(op, refusal);
            assert!(line.as_ref().is_some_and(|l| l.contains(part)), "{line:?}");
        }
        assert_eq!(host_line(Op::List, &body(ErrorCode::Internal)), None);
    }

    #[test]
    fn neg_a_lost_answer_names_the_list() {
        for op in [Op::List, Op::Add, Op::Remove] {
            assert!(op.unknown().contains("nika projects list"), "{op:?}");
        }
    }

    #[test]
    fn neg_an_empty_dir_is_a_usage_error() {
        assert!(matches!(absolute(OsStr::new("")), Err(Stop::Usage(NO_DIR))));
    }
}
