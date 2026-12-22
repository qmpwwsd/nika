//! The one road from a command to the host: where it listens, who may answer there, how one is
//! started, the `hello`, and what to say when there is no answer.
//!
//! The host that answers is checked before anything is sent: it must run for this user and be
//! this very program (`SiblingExeCheck`, the check the host itself uses).
//!
//! A command that runs inside an agent's process tree (its environment holds `NIKA_AGENT_TOKEN`)
//! never starts a host: it only connects to one that runs, and it says the token in its `hello`,
//! so the host can hold it against the agent its process tree names. A value that is no token ends
//! the command before it connects.

use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::time::Duration;

use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::error::ErrorCode;
use nika_kernel::frame::FrameError;
use nika_kernel::ids::AgentToken;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{ClientKind, HelloArgs, HelloReply, PROTO, check_major};
#[cfg(windows)]
use nika_platform::channel::resolve_pipe_name;
use nika_platform::channel::{
    Conn, ConnectError, Endpoint, ServerCheck, ServerCheckError, SiblingExeCheck, connect_checked,
    connect_or_start,
};
use nika_platform::paths::Paths;
use nika_platform::process::{HOST_ENV_KEEP, spawn_detached};
use nika_platform::procinfo::own_exe_realpath;
use nika_platform::user::{Owner, current_owner};
use serde_json::json;

use crate::cmd::host::endpoint_for;
use crate::{exit, out};

/// How long a host that was just started has to answer.
const START_WAIT: Duration = Duration::from_secs(5);

/// How long one answer of the host may take.
const REPLY_WAIT: Duration = Duration::from_secs(5);

/// The name of the variable that holds the agent's token: a command that has it runs inside an
/// agent.
pub(crate) const AGENT_TOKEN_VAR: &str = "NIKA_AGENT_TOKEN";

/// What is added when another program may be holding the host's place.
const OTHER_INSTALL: &str =
    "if another nika install or version runs a host, it exits after 60 s idle";

/// How to reach the host: where it listens, who may answer there and how one is started.
pub(crate) struct Link<'a> {
    /// Where the host listens when nothing else holds that name.
    pub(crate) base: &'a Endpoint,
    /// Where the host listens now; asked again for every try.
    pub(crate) resolve: &'a dyn Fn() -> Endpoint,
    pub(crate) me: &'a Owner,
    pub(crate) check: &'a dyn ServerCheck,
    /// How a host is started when none answers; `None` when this command may not start one.
    pub(crate) start: Option<&'a dyn Fn() -> io::Result<()>>,
    /// How long a started host has to answer.
    pub(crate) start_wait: Duration,
    /// How long one answer of a host may take.
    pub(crate) reply_wait: Duration,
    /// The token of the agent this command runs in, to be said in the `hello`.
    pub(crate) agent_token: Option<&'a AgentToken>,
}

/// Why there is nothing to print.
#[derive(Debug)]
pub(crate) enum Failure {
    /// Something this process needs cannot be read: fixed words and an error kind.
    Setup(String),
    /// No connection to the host.
    Connect(ConnectError),
    /// The host did not answer as asked.
    Call(ClientError),
    /// The host speaks another major protocol; how many agents a restart would end, if known.
    Restart(Option<u32>),
    /// `NIKA_AGENT_TOKEN` is set and holds no agent token.
    BadToken,
    /// The host refused the `hello` that carried the agent token.
    TokenRefused,
}

impl Failure {
    /// The exit code for this failure: what the host answered decides it, and every other failure
    /// is a runtime one.
    pub(crate) fn exit_code(&self) -> u8 {
        match self {
            Self::Call(ClientError::Remote(body)) => exit::for_code(body.code),
            Self::TokenRefused => exit::for_code(ErrorCode::Forbidden),
            Self::Setup(_)
            | Self::Connect(_)
            | Self::Call(_)
            | Self::Restart(_)
            | Self::BadToken => exit::RUNTIME,
        }
    }

    /// Says on stderr why there is nothing to print.
    pub(crate) fn report(&self) {
        match self {
            Self::Setup(what) => out::error(format_args!("{what}")),
            Self::Connect(error) => {
                let (line, hint) = connect_text(error);
                out::error(format_args!("{line}"));
                if let Some(hint) = hint {
                    out::error(format_args!("{hint}"));
                }
            }
            // The host's words may be in it: escaped by its `Display`, and cut here.
            Self::Call(error) => {
                out::error(format_args!("{}", out::host_text(&error.to_string())));
            }
            Self::Restart(agents) => out::error_line(format_args!("{}", restart_line(*agents))),
            // Fixed words: the value is a secret, or may be most of one.
            Self::BadToken => out::error(format_args!(
                "{AGENT_TOKEN_VAR} is set and is not an agent token: unset it"
            )),
            Self::TokenRefused => out::error(format_args!(
                "this shell carries the token of a nika agent: run nika inside that agent or \
                 from a terminal of your own"
            )),
        }
    }
}

/// The host of this environment's folders: where it listens and what says it is the host.
pub(crate) struct HostPlace {
    /// This program, which is what a host here runs.
    own: PathBuf,
    paths: Paths,
    /// The user a host here runs for.
    pub(crate) me: Owner,
    /// Where the host listens when nothing else holds that name.
    base: Endpoint,
    /// The check a host passes before anything is sent to it.
    pub(crate) check: SiblingExeCheck,
}

impl HostPlace {
    /// Reads the folders and the user of this process. Starts and connects to nothing.
    ///
    /// # Errors
    ///
    /// A line of fixed words and an error kind, for what cannot be read.
    pub(crate) fn of_this_environment() -> Result<Self, String> {
        let own = own_exe_realpath()
            .map_err(|e| format!("cannot read the path of this program: {}", e.kind()))?;
        let paths = Paths::from_process_env().map_err(|e| e.to_string())?;
        let me = current_owner().map_err(|e| format!("cannot read who you are: {}", e.kind()))?;
        let base = endpoint_for(&paths).map_err(|e| e.to_string())?;
        let check = SiblingExeCheck::new(own.clone());
        Ok(Self {
            own,
            paths,
            me,
            base,
            check,
        })
    }

    /// Where the host listens now.
    pub(crate) fn endpoint(&self) -> Endpoint {
        recorded(&self.base, &self.paths, &self.me)
    }
}

/// The agent token that `var` holds: `None` when the variable is not set.
///
/// # Errors
///
/// [`Failure::BadToken`] when it is set to anything that is not a token.
pub(crate) fn agent_token(
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Option<AgentToken>, Failure> {
    let Some(value) = var(AGENT_TOKEN_VAR) else {
        return Ok(None);
    };
    value
        .to_str()
        .and_then(|text| AgentToken::parse(text).ok())
        .map(Some)
        .ok_or(Failure::BadToken)
}

/// Runs `ask` over the link to the host of this environment's folders, which starts one from this
/// program when none answers, unless this command runs inside an agent.
pub(crate) fn with_local_link<T>(
    ask: impl FnOnce(&Link<'_>) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let place = HostPlace::of_this_environment().map_err(Failure::Setup)?;
    let resolve = || place.endpoint();
    let start = || spawn_detached(&place.own, &["_host"], HOST_ENV_KEEP);
    // Any value counts, a broken one too.
    let in_agent = std::env::var_os(AGENT_TOKEN_VAR).is_some();
    let token = agent_token(&|name| std::env::var_os(name))?;
    ask(&Link {
        base: &place.base,
        resolve: &resolve,
        me: &place.me,
        check: &place.check,
        start: (!in_agent).then_some(&start as &dyn Fn() -> io::Result<()>),
        start_wait: START_WAIT,
        reply_wait: REPLY_WAIT,
        agent_token: token.as_ref(),
    })
}

/// Where the host listens now: the pipe it recorded, when it had to take another name than
/// `base` (S19).
#[cfg(windows)]
fn recorded(base: &Endpoint, paths: &Paths, me: &Owner) -> Endpoint {
    match base {
        Endpoint::Pipe(name) => Endpoint::Pipe(resolve_pipe_name(name, &paths.run, me)),
        Endpoint::Unix(_) => base.clone(),
    }
}

/// Where the host listens: only a Windows pipe can have another name than `base`.
#[cfg(not(windows))]
fn recorded(base: &Endpoint, _paths: &Paths, _me: &Owner) -> Endpoint {
    base.clone()
}

/// A client that has said hello to a host of this command's major protocol.
pub(crate) fn connect(link: &Link<'_>) -> Result<HostClient<Conn>, Failure> {
    let (mut client, reply) = match greet(link) {
        // A host that reaches its idle limit just as it takes a connection closes it. Ask once
        // more: the next connect starts a new host. Once, so that this can never loop. Only the
        // `hello` is sent twice, never a request that changes something.
        Err(Failure::Call(error)) if closed_by_host(&error) => greet(link),
        greeted => greeted,
    }?;
    if !check_major(PROTO, reply.proto) {
        return Err(Failure::Restart(agent_count(&mut client)));
    }
    Ok(client)
}

/// Connects to the host, starting one when none answers and the link may, and says hello.
fn greet(link: &Link<'_>) -> Result<(HostClient<Conn>, HelloReply), Failure> {
    let conn = match link.start {
        Some(start) => connect_or_start(
            link.base,
            link.resolve,
            link.me,
            link.check,
            start,
            link.start_wait,
        ),
        None => connect_checked(&(link.resolve)(), link.me, link.check),
    }
    .map_err(Failure::Connect)?;
    // A host that stops answering must not hang the command.
    read_limit_set(conn.set_read_timeout(Some(link.reply_wait)))?;
    let mut client = HostClient::new(conn);
    let hello = HelloArgs {
        proto: PROTO,
        client: ClientKind::Cli,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        agent_token: link.agent_token.cloned(),
    };
    match client.hello(&hello) {
        Ok(reply) => Ok((client, reply)),
        Err(ClientError::ProtoMismatch { agents, .. }) => Err(Failure::Restart(Some(agents))),
        // Only the `hello` carries the token: a later `forbidden` is about the request.
        Err(ClientError::Remote(body))
            if body.code == ErrorCode::Forbidden && link.agent_token.is_some() =>
        {
            Err(Failure::TokenRefused)
        }
        Err(error) => Err(Failure::Call(error)),
    }
}

/// Whether the command goes on after it set how long to wait for the host's answer. macOS
/// refuses the limit once the other end has closed, and then a read ends at once anyway; any
/// other failure would leave the answer with no limit, so it ends the command.
fn read_limit_set(set: io::Result<()>) -> Result<(), Failure> {
    match set {
        Err(e) if !(cfg!(target_os = "macos") && e.kind() == ErrorKind::InvalidInput) => Err(
            Failure::Setup("cannot set how long to wait for the host".to_owned()),
        ),
        _ => Ok(()),
    }
}

/// [`read_limit_set`] for a command that says nothing about its failures.
pub(crate) fn limit_holds(set: io::Result<()>) -> bool {
    read_limit_set(set).is_ok()
}

/// How many agents a host of another major says it has: the length of its `status` reply, read
/// as loosely as can be. `None` when it does not say.
fn agent_count(client: &mut HostClient<Conn>) -> Option<u32> {
    let data = client.call(OpName::Status, json!({})).ok()?;
    u32::try_from(data.get("agents")?.as_array()?.len()).ok()
}

/// Whether `error` says that the host closed the connection: the end of the stream or a reset.
pub(crate) fn closed_by_host(error: &ClientError) -> bool {
    match error {
        ClientError::Frame(FrameError::Closed | FrameError::Truncated) => true,
        ClientError::Io(kind) => matches!(
            kind,
            ErrorKind::BrokenPipe
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::NotConnected
        ),
        _ => false,
    }
}

/// What to say for no connection: the line, and what to add to it. Never the path of the program
/// that answered.
fn connect_text(error: &ConnectError) -> (String, Option<&'static str>) {
    const NOT_THIS_NIKA: &str = "the process that answers is not this nika";
    match error {
        ConnectError::NotNika(ServerCheckError::ForeignOwner) => {
            (format!("{NOT_THIS_NIKA}: it belongs to another user"), None)
        }
        ConnectError::NotNika(ServerCheckError::NotNika { .. }) => {
            (NOT_THIS_NIKA.to_owned(), Some(OTHER_INSTALL))
        }
        ConnectError::NotNika(ServerCheckError::Unreadable) => (
            format!("{NOT_THIS_NIKA}: it cannot be read"),
            Some(OTHER_INSTALL),
        ),
        ConnectError::NotRunning | ConnectError::Channel(_) => (error.to_string(), None),
    }
}

/// The line that says the host is of another version, with the agents a restart would end.
fn restart_line(agents: Option<u32>) -> String {
    let ends = match agents {
        Some(agents) => format!("{agents} agents"),
        None => "an unknown number of agents".to_owned(),
    };
    format!("nika was updated: restart the host (ends {ends})")
}

#[cfg(test)]
mod tests {
    use nika_kernel::error::{ErrorBody, ErrorCode};

    use super::*;

    #[test]
    fn pos_the_end_of_the_stream_and_a_reset_are_a_close_by_the_host() {
        for error in [
            ClientError::Frame(FrameError::Closed),
            ClientError::Frame(FrameError::Truncated),
            ClientError::Io(io::ErrorKind::BrokenPipe),
            ClientError::Io(io::ErrorKind::ConnectionReset),
            ClientError::Io(io::ErrorKind::ConnectionAborted),
            ClientError::Io(io::ErrorKind::NotConnected),
        ] {
            assert!(closed_by_host(&error), "{error:?}");
        }
    }

    /// A value that the OS holds and that is not Unicode.
    fn not_unicode() -> OsString {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            OsString::from_vec(vec![b'0', 0xff])
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            OsString::from_wide(&[u16::from(b'0'), 0xd800])
        }
    }

    #[test]
    fn pos_no_variable_is_no_token_and_a_token_is_read() {
        let token = "01".repeat(32);

        assert!(matches!(agent_token(&|_| None), Ok(None)));
        let read = agent_token(&|name| (name == AGENT_TOKEN_VAR).then(|| token.clone().into()));
        assert!(matches!(read, Ok(Some(read)) if read.as_str() == token));
    }

    #[test]
    fn neg_a_value_that_is_no_token_is_a_failure_that_does_not_show_it() {
        for value in [OsString::new(), OsString::from("x"), not_unicode()] {
            let failure = agent_token(&|_| Some(value.clone())).unwrap_err();

            assert!(matches!(failure, Failure::BadToken), "{failure:?}");
            assert_eq!(failure.exit_code(), 1);
        }
    }

    #[test]
    fn neg_other_errors_are_not_a_close_by_the_host() {
        for error in [
            ClientError::Io(io::ErrorKind::TimedOut),
            ClientError::Frame(FrameError::TooLarge(2_000_000)),
            ClientError::Protocol("frame is not JSON"),
            ClientError::Remote(ErrorBody {
                code: ErrorCode::Internal,
                reason: None,
                detail: None,
            }),
        ] {
            assert!(!closed_by_host(&error), "{error:?}");
        }
    }

    #[test]
    fn neg_a_program_that_is_not_nika_is_named_without_its_path() {
        let exe = PathBuf::from("elsewhere").join("impostor");
        for error in [
            ServerCheckError::NotNika { exe: Some(exe) },
            ServerCheckError::Unreadable,
        ] {
            let (line, hint) = connect_text(&ConnectError::NotNika(error));
            assert!(line.contains("is not this nika"), "{line}");
            assert!(!line.contains("impostor"), "{line}");
            assert_eq!(hint, Some(OTHER_INSTALL));
        }
    }

    #[test]
    fn neg_another_users_host_gets_no_hint_about_installs() {
        let (line, hint) = connect_text(&ConnectError::NotNika(ServerCheckError::ForeignOwner));
        assert!(line.contains("is not this nika"), "{line}");
        assert_eq!(hint, None);
    }

    #[test]
    fn neg_no_answer_is_said_in_fixed_words() {
        assert_eq!(
            connect_text(&ConnectError::NotRunning),
            ("no host answers".to_owned(), None)
        );
    }

    #[test]
    fn pos_the_restart_line_counts_the_agents() {
        assert_eq!(
            restart_line(Some(3)),
            "nika was updated: restart the host (ends 3 agents)"
        );
    }

    #[test]
    fn neg_the_restart_line_admits_an_unknown_count() {
        assert_eq!(
            restart_line(None),
            "nika was updated: restart the host (ends an unknown number of agents)"
        );
    }

    #[test]
    fn pos_a_read_limit_that_is_set_goes_on() {
        assert!(read_limit_set(Ok(())).is_ok());
    }

    #[test]
    fn neg_a_read_limit_that_cannot_be_set_ends_the_command() {
        let failed = read_limit_set(Err(ErrorKind::PermissionDenied.into()));
        assert!(
            matches!(
                &failed,
                Err(Failure::Setup(line)) if line == "cannot set how long to wait for the host"
            ),
            "{failed:?}"
        );
        assert_eq!(failed.map_err(|e| e.exit_code()), Err(exit::RUNTIME));
        // Only macOS refuses the limit of a connection whose other end has closed.
        let closed = read_limit_set(Err(ErrorKind::InvalidInput.into()));
        assert_eq!(closed.is_ok(), cfg!(target_os = "macos"), "{closed:?}");
    }
}
