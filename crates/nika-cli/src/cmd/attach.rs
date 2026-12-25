//! `nika attach <name>`: show the running agent of that name in this terminal and type to it,
//! until `Ctrl-]` or its end.
//!
//! The order is: the terminal is checked, the agent is found (`status`), the host is asked
//! (`session.attach`), and only then the terminal goes into raw mode. A refusal therefore never
//! touches it. After the pump (see [`pump`]) the terminal is put back first, raw mode ends, and
//! one line on stderr says why. The process is never ended with `process::exit` here: no drop
//! would run and the terminal would stay raw.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read, Write};

use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::{AgentId, AgentName, ProjectKey};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{AgentRow, AgentStatus, StatusData};
use nika_platform::channel::Conn;
use nika_platform::console::{ConsoleInput, RawMode, is_interactive, size};
use nika_platform::paths::project_key_for;
use serde_json::{Value, from_value, json};

use self::pump::{Ends, Finish, clamp};
use crate::cmd::link::{Failure, Link, connect, limit_holds, with_local_link};
use crate::{exit, out};

mod alt;
mod pump;

/// The line for a stdin or a stdout that is no terminal.
const NO_TERMINAL: &str = "nika attach needs a terminal";

/// The line for an attach that the host does not allow.
const HOST_REFUSED: &str =
    "the host refused: attach from your own terminal, not from inside an agent";

/// What the command line gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Args {
    pub(crate) name: OsString,
}

/// The user's terminal. `G` holds the raw mode until it is dropped.
struct Console<I, O, G> {
    /// Whether stdin and stdout are both a terminal.
    interactive: bool,
    size: Box<dyn FnMut() -> Option<(u16, u16)> + Send>,
    raw: Box<dyn FnOnce() -> io::Result<G>>,
    input: I,
    output: O,
}

/// The console input as a `Read`.
struct Input(ConsoleInput);

impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

/// Why there was no attach.
enum Stop {
    /// stdin or stdout is no terminal.
    NoTerminal,
    /// One line and its exit code.
    Said(String, u8),
    /// No host, or an answer that is reported as it is.
    Link(Failure),
}

impl Stop {
    fn code(&self) -> u8 {
        match self {
            Self::NoTerminal => exit::REFUSED,
            Self::Said(_, code) => *code,
            Self::Link(failure) => failure.exit_code(),
        }
    }

    /// Says why on stderr and returns the exit code.
    fn report(self) -> u8 {
        match &self {
            Self::NoTerminal => out::error_line(format_args!("{NO_TERMINAL}")),
            Self::Said(line, _) => out::error(format_args!("{line}")),
            Self::Link(failure) => failure.report(),
        }
        self.code()
    }
}

/// Runs `nika attach` and returns the exit code.
pub(crate) fn run(args: &Args) -> u8 {
    // The terminal comes first: with none, nothing else is read.
    let interactive = is_interactive();
    if !interactive {
        return Stop::NoTerminal.report();
    }
    let console = Console {
        interactive,
        size: Box::new(size),
        raw: Box::new(RawMode::enter),
        input: Input(ConsoleInput::new()),
        output: io::stdout(),
    };
    let outcome = project_here().and_then(|project| {
        with_local_link(|link| Ok(attach(link, &args.name, &project, console)))
            .map_err(Stop::Link)
            .flatten()
    });
    match outcome {
        Ok((finish, name)) => {
            let (line, code) = said(finish, &name);
            out::error(format_args!("{line}"));
            code
        }
        Err(stop) => stop.report(),
    }
}

/// The line and the exit code of an attach to `name` that ended with `finish`.
fn said(finish: Finish, name: &AgentName) -> (String, u8) {
    let name = name.as_str();
    match finish {
        Finish::Detached => (format!("detached from {name}"), exit::OK),
        Finish::Exited => (format!("{name} has ended"), exit::OK),
        Finish::Unavailable => (
            format!("the host can no longer show the screen of {name}; the agent goes on"),
            exit::RUNTIME,
        ),
        Finish::InputBlocked => (
            format!("{name} does not read its input; detached, the agent goes on"),
            exit::RUNTIME,
        ),
        Finish::Lost => (
            "the connection to the nika host is gone".to_owned(),
            exit::RUNTIME,
        ),
    }
}

/// The key of the project of the current folder.
fn project_here() -> Result<ProjectKey, Stop> {
    std::env::current_dir()
        .and_then(fs::canonicalize)
        .ok()
        .and_then(|folder| project_key_for(&folder).ok())
        .ok_or_else(|| {
            let line = "cannot tell which folder this is: run nika attach in a folder you can open";
            Stop::Said(line.to_owned(), exit::RUNTIME)
        })
}

/// Attaches `console` to the agent `name` of `project`, and gives how that ended.
fn attach<I, O, G>(
    link: &Link<'_>,
    name: &OsStr,
    project: &ProjectKey,
    mut console: Console<I, O, G>,
) -> Result<(Finish, AgentName), Stop>
where
    I: Read + Send + 'static,
    O: Write,
{
    if !console.interactive {
        return Err(Stop::NoTerminal);
    }
    let name = name
        .to_str()
        .and_then(|text| AgentName::parse(text).ok())
        .ok_or_else(|| {
            let refusal = "that is no agent name: use lowercase letters, digits and `-`";
            Stop::Said(refusal.to_owned(), exit::REFUSED)
        })?;
    let mut client = connect(link).map_err(Stop::Link)?;
    // The host shows an agent only itself: inside one, a name it does not see is not a missing
    // agent, and `session.attach` would be refused.
    let agent = find(&mut client, project, &name)?.ok_or_else(|| match link.agent_token {
        Some(_) => Stop::Said(
            HOST_REFUSED.to_owned(),
            exit::for_code(ErrorCode::Forbidden),
        ),
        None => no_agent(&name),
    })?;
    let asked = clamp((console.size)());
    let conn = open(client, &agent, asked, &name)?;
    let finish = stream(conn, asked, console)?;
    Ok((finish, name))
}

/// The id of the running agent `name` of `project`, of those this caller may see.
fn find(
    client: &mut HostClient<Conn>,
    project: &ProjectKey,
    name: &AgentName,
) -> Result<Option<AgentId>, Stop> {
    let unreadable = || {
        let error = ClientError::Protocol("status reply of an unknown shape");
        Stop::Link(Failure::Call(error))
    };
    let data = client
        .call(OpName::Status, json!({}))
        .map_err(|error| Stop::Link(Failure::Call(error)))?;
    let status: StatusData = from_value(data).map_err(|_| unreadable())?;
    Ok(live(&status.agents, project, name))
}

/// The row of `rows` that runs under `name` in `project`.
fn live(rows: &[AgentRow], project: &ProjectKey, name: &AgentName) -> Option<AgentId> {
    rows.iter()
        .find(|row| {
            row.project == *project
                && row.name == *name
                && matches!(row.status, AgentStatus::Working | AgentStatus::Waiting)
        })
        .map(|row| row.id.clone())
}

fn no_agent(name: &AgentName) -> Stop {
    let line = format!(
        "no running agent {} in this project: run nika status",
        name.as_str()
    );
    Stop::Said(line, exit::REFUSED)
}

/// Sends `session.attach` and gives the connection, which now carries the stream and waits for
/// as long as that takes.
fn open(
    mut client: HostClient<Conn>,
    agent: &AgentId,
    (cols, rows): (u16, u16),
    name: &AgentName,
) -> Result<Conn, Stop> {
    let args = json!({"agent": agent, "cols": cols, "rows": rows});
    client
        .call(OpName::SessionAttach, args)
        .map_err(|error| refused(error, name))?;
    let conn = client.into_stream();
    // An agent may say nothing for hours.
    if !limit_holds(conn.set_read_timeout(None)) {
        return Err(no_wait());
    }
    Ok(conn)
}

fn no_wait() -> Stop {
    let line = "cannot set how long to wait for the host";
    Stop::Link(Failure::Setup(line.to_owned()))
}

/// What to say when `session.attach` did not work.
fn refused(error: ClientError, name: &AgentName) -> Stop {
    if let ClientError::Remote(body) = &error
        && let Some(stop) = refusal_of(body, name)
    {
        return stop;
    }
    Stop::Link(Failure::Call(error))
}

/// The line for a refusal that has its own; `None` for any other. Nothing of the host's text is
/// in it.
fn refusal_of(body: &ErrorBody, name: &AgentName) -> Option<Stop> {
    let line = match body.code {
        ErrorCode::NotFound => return Some(no_agent(name)),
        ErrorCode::Forbidden => HOST_REFUSED.to_owned(),
        ErrorCode::Unavailable => format!(
            "the host cannot show the screen of {}; the agent goes on",
            name.as_str()
        ),
        ErrorCode::Conflict => match body.reason.as_deref()? {
            reason if reason == ConflictReason::Ended.as_str() => return Some(no_agent(name)),
            reason if reason == ConflictReason::Limit.as_str() => {
                limit_line(body.detail.as_ref()?, name)?
            }
            _ => return None,
        },
        ErrorCode::Invalid
        | ErrorCode::RateLimited
        | ErrorCode::Unsupported
        | ErrorCode::Internal => return None,
    };
    Some(Stop::Said(line, exit::for_code(body.code)))
}

/// The line for a limit of the `detail` `{scope, max}`.
fn limit_line(detail: &Value, name: &AgentName) -> Option<String> {
    let max = detail.get("max")?.as_u64()?;
    match detail.get("scope")?.as_str()? {
        "viewers" => Some(format!("{} already has {max} open views", name.as_str())),
        "streams" => Some(format!(
            "the host already shows {max} terminals: close one first"
        )),
        _ => None,
    }
}

/// Puts the terminal into raw mode and runs the pump over `conn`. Raw mode ends before this
/// returns, after the pump has put the screen back.
fn stream<I, O, G>(conn: Conn, asked: (u16, u16), console: Console<I, O, G>) -> Result<Finish, Stop>
where
    I: Read + Send + 'static,
    O: Write,
{
    let unusable = |e: io::Error| {
        let line = format!("cannot use the connection to the host: {}", e.kind());
        Stop::Link(Failure::Setup(line))
    };
    let down = conn.try_clone().map_err(unusable)?;
    let closer = conn.try_clone().map_err(unusable)?;
    let Console {
        mut size,
        raw,
        input,
        output,
        ..
    } = console;
    // Nothing may be written to stdout before this line: on Windows Rust's stdout picks its write
    // mode at the first write, and raw mode sets the code page it must see.
    let raw = raw().map_err(|e| {
        let line = format!("cannot put the terminal into raw mode: {}", e.kind());
        Stop::Said(line, exit::RUNTIME)
    })?;
    // The pump sends a change from its first answer: that is the size the host was asked for.
    let mut first = Some(asked);
    let ends = Ends {
        input,
        output,
        size: Box::new(move || first.take().or_else(&mut size)),
    };
    let finish = pump::run(conn, down, ends);
    drop(raw);
    // Ends the reads and writes that still wait; the process ends right after in any case.
    let _ = closer.shutdown();
    Ok(finish)
}

#[cfg(test)]
mod tests;
