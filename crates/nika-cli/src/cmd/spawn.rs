//! `nika spawn <name> <model> <brief>`: ask the host to start an agent in the project of the
//! current folder. `<brief>` is a file, or `-` for stdin.
//!
//! The brief is read first, so one that cannot be read starts nothing, and no more of it is kept
//! than a brief may hold. No line says anything of its text. The host judges the name, the model
//! and the brief; a refusal is one line that says what to do.
//!
//! `agent.spawn` is sent once. When its answer does not come, the agent may or may not run, and
//! the line says to look.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::PathBuf;

use nika_kernel::client::ClientError;
use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::{AgentId, AgentName, BRIEF_MAX_BYTES, ProjectKey};
use nika_kernel::ops::OpName;
use nika_platform::paths::project_key_for;
use serde_json::{Value, from_value, json};

use crate::cmd::link::{Failure, Link, connect, with_local_link};
use crate::{exit, out};

/// The most bytes a brief may hold.
const BRIEF_MAX: u64 = BRIEF_MAX_BYTES as u64;

/// The line for a brief file that cannot be read.
const NO_FILE: &str = "cannot read the brief: give the path of a text file, or - to read stdin";

/// The line for a brief that is too long.
const TOO_LONG: &str = "the brief is over 64 KiB: make it shorter";

/// The line for an answer that did not come, or cannot be read, after `agent.spawn` was sent.
const UNKNOWN: &str = "no answer the command can read: run `nika status` to see whether the \
                       agent started";

/// What the command line gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Args {
    pub(crate) name: OsString,
    pub(crate) model: OsString,
    /// The path of the brief's file, or `-` for stdin.
    pub(crate) brief: OsString,
}

/// Why no agent was started, or none is known to be.
enum Stop {
    /// What was asked is refused: exit 3.
    Refused(&'static str),
    /// It could not be done: exit 1.
    Failed(&'static str),
    /// The host refused `agent.spawn`.
    Host(ErrorBody),
    /// No host that would take the request.
    Link(Failure),
}

impl Stop {
    /// Says why on stderr, in one line, and returns the exit code.
    fn report(&self) -> u8 {
        match self {
            Self::Refused(line) => {
                out::error(format_args!("{line}"));
                exit::REFUSED
            }
            Self::Failed(line) => {
                out::error(format_args!("{line}"));
                exit::RUNTIME
            }
            Self::Host(body) => {
                if let Some(line) = host_line(body) {
                    out::error(format_args!("{line}"));
                } else {
                    let said = ClientError::Remote(body.clone()).to_string();
                    out::error(format_args!("{}", out::host_text(&said)));
                }
                exit::for_code(body.code)
            }
            Self::Link(failure) => {
                failure.report();
                failure.exit_code()
            }
        }
    }
}

/// What to say for the refusals that `agent.spawn` can answer with; `None` for any other.
fn host_line(body: &ErrorBody) -> Option<&'static str> {
    let name_taken = body.reason.as_deref() == Some(ConflictReason::NameTaken.as_str());
    match body.code {
        ErrorCode::Invalid => Some(
            "the host refused the agent: check the name, the model, and that the brief is more \
             than one word",
        ),
        ErrorCode::NotFound => {
            Some("project not found: run nika spawn in the folder of a project that nika knows")
        }
        ErrorCode::Conflict if name_taken => {
            Some("an agent of this name already runs in this project: pick another name")
        }
        ErrorCode::Forbidden => Some("the host refused: spawn the agent from your own terminal"),
        ErrorCode::Unavailable => Some(
            "the host cannot start claude: claude or its terminal could not be started; check \
             that claude is installed",
        ),
        ErrorCode::Conflict
        | ErrorCode::RateLimited
        | ErrorCode::Unsupported
        | ErrorCode::Internal => None,
    }
}

/// Runs `nika spawn` and returns the exit code.
pub(crate) fn run(args: &Args) -> u8 {
    match spawn(args) {
        Ok(line) => out::stdout(|w| writeln!(w, "{line}")),
        Err(stop) => stop.report(),
    }
}

/// Reads what the request needs, sends it and gives the line to print.
fn spawn(args: &Args) -> Result<String, Stop> {
    let name = text(
        &args.name,
        "the name is not text: use lowercase letters, digits and `-`",
    )?;
    let model = text(
        &args.model,
        "the model is not text: give the id of a claude model",
    )?;
    let brief = read_brief(&args.brief, io::stdin().lock())?;
    let project = project_here()?;
    let request = json!({"project": project, "name": name, "model": model, "brief": brief});
    with_local_link(|link| Ok(ask(link, request)))
        .map_err(Stop::Link)
        .flatten()
}

fn text<'a>(given: &'a OsStr, refusal: &'static str) -> Result<&'a str, Stop> {
    given.to_str().ok_or(Stop::Refused(refusal))
}

/// The key of the project of the current folder.
fn project_here() -> Result<ProjectKey, Stop> {
    std::env::current_dir()
        .and_then(fs::canonicalize)
        .ok()
        .and_then(|folder| project_key_for(&folder).ok())
        .ok_or(Stop::Failed(
            "cannot tell which folder this is: run nika spawn in a folder you can open",
        ))
}

/// The brief that `source` names: the file at that path, or `input` for `-`. It must be a
/// regular file of UTF-8 text, of at most [`BRIEF_MAX`] bytes.
fn read_brief(source: &OsStr, input: impl Read) -> Result<String, Stop> {
    if source == "-" {
        return read_capped(input);
    }
    let path = PathBuf::from(source);
    // Looked at before it is opened: opening a pipe waits for a writer.
    let looks = fs::metadata(&path).map_err(|_| Stop::Refused(NO_FILE))?;
    if !looks.is_file() {
        return Err(Stop::Refused(NO_FILE));
    }
    if looks.len() > BRIEF_MAX {
        return Err(Stop::Refused(TOO_LONG));
    }
    let file = File::open(&path).map_err(|_| Stop::Refused(NO_FILE))?;
    // And again on what was opened, which the path may no longer name.
    if !file.metadata().is_ok_and(|opened| opened.is_file()) {
        return Err(Stop::Refused(NO_FILE));
    }
    read_capped(file)
}

/// The text of `input`: one byte more than a brief may hold is read, and no further.
fn read_capped(input: impl Read) -> Result<String, Stop> {
    let mut bytes = Vec::new();
    input
        .take(BRIEF_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Stop::Refused(NO_FILE))?;
    if bytes.len() > BRIEF_MAX_BYTES {
        return Err(Stop::Refused(TOO_LONG));
    }
    String::from_utf8(bytes)
        .map_err(|_| Stop::Refused("the brief is not UTF-8 text: save it as UTF-8"))
}

/// Sends `agent.spawn` with `request`, once, and gives the line to print.
fn ask(link: &Link<'_>, request: Value) -> Result<String, Stop> {
    let mut client = connect(link).map_err(Stop::Link)?;
    let reply = client
        .call(OpName::AgentSpawn, request)
        .map_err(|error| match error {
            ClientError::Remote(body) => Stop::Host(body),
            _ => Stop::Failed(UNKNOWN),
        })?;
    spawned_line(&reply).ok_or(Stop::Failed(UNKNOWN))
}

/// `spawned <name> <id>`, when `reply` holds both in the shape they have: nothing else of it is
/// printed.
fn spawned_line(reply: &Value) -> Option<String> {
    let name: AgentName = from_value(reply.get("name")?.clone()).ok()?;
    let id: AgentId = from_value(reply.get("id")?.clone()).ok()?;
    Some(format!("spawned {} {}", name.as_str(), id.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(result: &Result<String, Stop>) -> &'static str {
        match result {
            Err(Stop::Refused(line)) => line,
            Err(_) => "another kind of stop",
            Ok(_) => "no refusal",
        }
    }

    #[test]
    fn pos_a_brief_of_64_kib_is_read_whole() {
        let brief = "a".repeat(65_536);

        let read = read_brief(OsStr::new("-"), brief.as_bytes());

        assert_eq!(read.ok(), Some(brief));
    }

    #[test]
    fn neg_one_byte_more_is_refused_and_no_more_is_read() {
        let mut input = io::repeat(b'a').take(1_000_000);

        let read = read_brief(OsStr::new("-"), &mut input);

        assert_eq!(refusal(&read), TOO_LONG);
        assert_eq!(input.limit(), 1_000_000 - 65_537);
    }

    #[test]
    fn pos_the_line_of_a_spawn_holds_the_name_and_the_id() {
        let reply = json!({"id": "1111111111111111", "name": "demo", "session": "s"});

        assert_eq!(
            spawned_line(&reply),
            Some("spawned demo 1111111111111111".to_owned())
        );
    }

    #[test]
    fn neg_unavailable_names_both_claude_and_its_terminal() {
        let body = ErrorBody {
            code: ErrorCode::Unavailable,
            reason: None,
            detail: None,
        };

        assert_eq!(
            host_line(&body),
            Some(
                "the host cannot start claude: claude or its terminal could not be started; \
                 check that claude is installed"
            )
        );
    }

    #[test]
    fn neg_a_reply_of_another_shape_prints_nothing_of_it() {
        for reply in [
            json!({"id": "1111111111111111"}),
            json!({"name": "demo"}),
            json!({"id": "\u{1b}[31m", "name": "demo"}),
            json!({"id": "1111111111111111", "name": "De\nmo"}),
        ] {
            assert_eq!(spawned_line(&reply), None, "{reply}");
        }
    }
}
