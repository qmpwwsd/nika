//! `nika status`: ask the host which agents there are, starting one when none answers.
//!
//! The host that answers is checked before anything is sent: it must run for this user and be
//! this very program (`SiblingExeCheck`, the check the host itself uses).

use std::fmt::Write as _;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::time::Duration;

use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::frame::FrameError;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{
    AgentRow, AgentStatus, ClientKind, HelloArgs, HelloReply, PROTO, StatusData, check_major,
};
#[cfg(windows)]
use nika_platform::channel::resolve_pipe_name;
use nika_platform::channel::{
    Conn, ConnectError, Endpoint, ServerCheck, ServerCheckError, SiblingExeCheck, connect_or_start,
};
use nika_platform::paths::Paths;
use nika_platform::process::{HOST_ENV_KEEP, spawn_detached};
use nika_platform::procinfo::own_exe_realpath;
use nika_platform::user::{Owner, current_owner};
use serde_json::{from_value, json, to_value};

use crate::cmd::host::endpoint_for;
use crate::{exit, out};

/// How long a host that was just started has to answer.
const START_WAIT: Duration = Duration::from_secs(5);

/// How long one answer of the host may take.
const REPLY_WAIT: Duration = Duration::from_secs(5);

/// What is added when another program may be holding the host's place.
const OTHER_INSTALL: &str =
    "if another nika install or version runs a host, it exits after 60 s idle";

/// How to reach the host: where it listens, who may answer there and how one is started.
struct Link<'a> {
    /// Where the host listens when nothing else holds that name.
    base: &'a Endpoint,
    /// Where the host listens now; asked again for every try.
    resolve: &'a dyn Fn() -> Endpoint,
    me: &'a Owner,
    check: &'a dyn ServerCheck,
    start: &'a dyn Fn() -> io::Result<()>,
    /// How long a started host has to answer.
    start_wait: Duration,
    /// How long one answer of a host may take.
    reply_wait: Duration,
}

/// Why there is nothing to print.
#[derive(Debug)]
enum Failure {
    /// Something this process needs cannot be read: fixed words and an error kind.
    Setup(String),
    /// No connection to the host.
    Connect(ConnectError),
    /// The host did not answer as asked.
    Call(ClientError),
    /// The host speaks another major protocol; how many agents a restart would end, if known.
    Restart(Option<u32>),
}

impl Failure {
    /// The exit code for this failure: what the host answered decides it, and every other failure
    /// is a runtime one.
    fn exit_code(&self) -> u8 {
        match self {
            Self::Call(ClientError::Remote(body)) => exit::for_code(body.code),
            Self::Setup(_) | Self::Connect(_) | Self::Call(_) | Self::Restart(_) => exit::RUNTIME,
        }
    }

    /// Says on stderr why there is nothing to print.
    fn report(&self) {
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
        }
    }
}

/// Runs `nika status` and returns the exit code.
pub(crate) fn run(json: bool) -> u8 {
    match local_status() {
        Ok(data) if json => print_as_json(&data),
        Ok(data) => {
            let text = render(&data.agents);
            out::stdout(|w| w.write_all(text.as_bytes()))
        }
        Err(failure) => {
            failure.report();
            failure.exit_code()
        }
    }
}

/// Prints `data` as JSON and returns the exit code.
fn print_as_json(data: &StatusData) -> u8 {
    let Ok(value) = to_value(data) else {
        out::error(format_args!("cannot encode the agents"));
        return exit::RUNTIME;
    };
    out::stdout(|w| out::print_json(w, &value))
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

/// Asks the host of this environment's folders, and starts one from this program when none
/// answers.
fn local_status() -> Result<StatusData, Failure> {
    let place = HostPlace::of_this_environment().map_err(Failure::Setup)?;
    let resolve = || place.endpoint();
    let start = || spawn_detached(&place.own, &["_host"], HOST_ENV_KEEP);
    ask(&Link {
        base: &place.base,
        resolve: &resolve,
        me: &place.me,
        check: &place.check,
        start: &start,
        start_wait: START_WAIT,
        reply_wait: REPLY_WAIT,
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

/// Connects, says hello and asks for the agents.
fn ask(link: &Link<'_>) -> Result<StatusData, Failure> {
    let (mut client, reply) = match greet(link) {
        // A host that reaches its idle limit just as it takes a connection closes it. Ask once
        // more: the next connect starts a new host. Once, so that this can never loop.
        Err(Failure::Call(error)) if closed_by_host(&error) => greet(link),
        greeted => greeted,
    }?;
    if !check_major(PROTO, reply.proto) {
        return Err(Failure::Restart(agent_count(&mut client)));
    }
    let data = client
        .call(OpName::Status, json!({}))
        .map_err(Failure::Call)?;
    from_value(data)
        .map_err(|_| Failure::Call(ClientError::Protocol("status reply of an unknown shape")))
}

/// Connects to the host, starting one when none answers, and says hello.
fn greet(link: &Link<'_>) -> Result<(HostClient<Conn>, HelloReply), Failure> {
    let conn = connect_or_start(
        link.base,
        link.resolve,
        link.me,
        link.check,
        link.start,
        link.start_wait,
    )
    .map_err(Failure::Connect)?;
    // A host that stops answering must not hang the command.
    read_limit_set(conn.set_read_timeout(Some(link.reply_wait)))?;
    let mut client = HostClient::new(conn);
    let hello = HelloArgs {
        proto: PROTO,
        client: ClientKind::Cli,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        agent_token: None,
    };
    match client.hello(&hello) {
        Ok(reply) => Ok((client, reply)),
        Err(ClientError::ProtoMismatch { agents, .. }) => Err(Failure::Restart(Some(agents))),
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
fn closed_by_host(error: &ClientError) -> bool {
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

/// The text form of the agents: one line per project, in the order the host names them, then one
/// line per agent of it.
fn render(agents: &[AgentRow]) -> String {
    if agents.is_empty() {
        return "No agents.\n".to_owned();
    }
    let mut projects = Vec::new();
    for row in agents {
        if !projects.contains(&&row.project) {
            projects.push(&row.project);
        }
    }
    let mut text = String::new();
    for project in projects {
        // Writing to a `String` never fails.
        let _ = writeln!(text, "{}", project.as_str());
        for row in agents.iter().filter(|row| row.project == *project) {
            // No reason, no brackets.
            let reason = match row.reason.as_str() {
                "" => String::new(),
                words => format!(" ({})", out::host_text(words)),
            };
            let _ = writeln!(
                text,
                "  {:<20} {:<8} {}{reason}",
                row.name.as_str(),
                status_word(row.status),
                row.model.as_str(),
            );
        }
    }
    text
}

/// The word `nika status` shows for a status.
fn status_word(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Working => "working",
        AgentStatus::Waiting => "waiting",
        AgentStatus::Ended => "ended",
        AgentStatus::Failed => "failed",
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use nika_kernel::error::{ErrorBody, ErrorCode};
    use nika_kernel::frame::{FrameError, read_frame, write_frame};
    use nika_kernel::ids::{AgentId, AgentName, ModelId, ProjectKey};
    use nika_kernel::proto::{AgentStatus, Answer};
    use nika_platform::channel::{FakeServerCheck, Listener, ServerCheckError};
    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;
    use serde_json::{Value, json, to_value, to_vec};

    use super::*;

    /// What the fake host does with one connection.
    enum Serve {
        /// Reads the `hello` and closes, as a host that reached its idle limit.
        Close,
        /// Reads nothing back and says nothing until the client gives up.
        Silent,
        /// Answers each request with the next of these.
        Answers(Vec<Answer>),
    }

    /// A host in this process that does with its connections what the script says.
    struct FakeHost {
        endpoint: Endpoint,
        connections: Arc<AtomicUsize>,
        _folder: TempDir,
    }

    impl FakeHost {
        fn new(script: Vec<Serve>) -> Self {
            let folder = TempDir::new().unwrap();
            let endpoint = endpoint_in(&folder);
            let listener = Listener::bind(&endpoint).unwrap();
            let connections = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&connections);
            thread::spawn(move || {
                for serve in script {
                    let mut conn = listener.accept().unwrap().conn;
                    count.fetch_add(1, Ordering::SeqCst);
                    match serve {
                        Serve::Close => drop(read_frame(&mut conn).unwrap()),
                        Serve::Silent => while read_frame(&mut conn).is_ok() {},
                        Serve::Answers(answers) => {
                            for answer in answers {
                                read_frame(&mut conn).unwrap();
                                write_frame(&mut conn, &to_vec(&answer).unwrap()).unwrap();
                            }
                            // Stay until the client has read everything and closed.
                            while read_frame(&mut conn).is_ok() {}
                        }
                    }
                }
            });
            Self {
                endpoint,
                connections,
                _folder: folder,
            }
        }

        /// Asks this host, which already runs, so starting one is an error.
        fn ask(&self, reply_wait: Duration) -> Result<StatusData, Failure> {
            let me = current_owner().unwrap();
            let check = FakeServerCheck {
                allowed: vec![std::process::id()],
            };
            ask(&Link {
                base: &self.endpoint,
                resolve: &|| self.endpoint.clone(),
                me: &me,
                check: &check,
                start: &|| Err(io::Error::other("no host is started here")),
                start_wait: Duration::from_secs(5),
                reply_wait,
            })
        }

        fn connections(&self) -> usize {
            self.connections.load(Ordering::SeqCst)
        }
    }

    #[cfg(unix)]
    fn endpoint_in(folder: &TempDir) -> Endpoint {
        Endpoint::Unix(folder.path().join("h.sock"))
    }

    #[cfg(windows)]
    fn endpoint_in(folder: &TempDir) -> Endpoint {
        let name = folder.path().file_name().unwrap().to_string_lossy();
        Endpoint::Pipe(format!(r"\\.\pipe\nika-test-cli-{name}"))
    }

    const WAIT: Duration = Duration::from_secs(5);

    fn ok(id: u32, data: Value) -> Answer {
        Answer::Ok { id, data }
    }

    fn refused(id: u32, code: ErrorCode) -> Answer {
        Answer::Err {
            id,
            err: ErrorBody {
                code,
                reason: None,
                detail: None,
            },
        }
    }

    /// The answer to a `hello`, of a host of protocol `proto`.
    fn hello(major: u16) -> Answer {
        ok(
            1,
            json!({
                "proto": [major, 0],
                "host": {"version": "1.0.0-dev.1", "pid": 4242},
                "caller": {"kind": "user"},
            }),
        )
    }

    fn row(project: &str, name: &str, status: AgentStatus, reason: &str) -> AgentRow {
        AgentRow {
            id: AgentId::from_bytes([0x11; 8]),
            project: ProjectKey::parse(project).unwrap(),
            name: AgentName::parse(name).unwrap(),
            model: ModelId::parse("claude-haiku-5-5").unwrap(),
            status,
            reason: reason.to_owned(),
            since: 1_765_800_000_000,
        }
    }

    const FIRST: &str = "1111111111111111";
    const SECOND: &str = "2222222222222222";

    fn agents(rows: Vec<AgentRow>) -> Value {
        to_value(StatusData { agents: rows }).unwrap()
    }

    #[test]
    fn pos_status_returns_the_rows_of_the_host() {
        let rows = vec![row(FIRST, "demo", AgentStatus::Working, "running")];
        let host = FakeHost::new(vec![Serve::Answers(vec![
            hello(1),
            ok(2, agents(rows.clone())),
        ])]);
        assert_eq!(host.ask(WAIT).unwrap().agents, rows);
    }

    #[test]
    fn pos_status_retries_once_when_the_host_closes_at_its_idle_limit() {
        let host = FakeHost::new(vec![
            Serve::Close,
            Serve::Answers(vec![hello(1), ok(2, agents(Vec::new()))]),
        ]);
        assert_eq!(host.ask(WAIT).unwrap().agents, Vec::<AgentRow>::new());
        assert_eq!(host.connections(), 2);
    }

    #[test]
    fn neg_status_retries_only_once() {
        let host = FakeHost::new(vec![
            Serve::Close,
            Serve::Close,
            Serve::Answers(vec![hello(1), ok(2, agents(Vec::new()))]),
        ]);
        let failure = host.ask(WAIT).unwrap_err();
        assert!(
            matches!(&failure, Failure::Call(error) if closed_by_host(error)),
            "{failure:?}"
        );
        assert_eq!(failure.exit_code(), 1);
        assert_eq!(host.connections(), 2);
    }

    #[test]
    fn neg_status_gives_up_on_a_host_that_never_answers() {
        let host = FakeHost::new(vec![Serve::Silent, Serve::Close]);
        let failure = host.ask(Duration::from_millis(200)).unwrap_err();
        assert!(
            matches!(
                failure,
                Failure::Call(ClientError::Io(io::ErrorKind::TimedOut))
            ),
            "{failure:?}"
        );
        assert_eq!(host.connections(), 1, "a timeout is not retried");
    }

    #[test]
    fn neg_a_hello_refused_for_its_protocol_asks_for_a_restart() {
        let host = FakeHost::new(vec![Serve::Answers(vec![Answer::Err {
            id: 1,
            err: ErrorBody {
                code: ErrorCode::Unsupported,
                reason: Some("proto".to_owned()),
                detail: Some(json!({"proto": [2, 0], "agents": 3})),
            },
        }])]);
        let failure = host.ask(WAIT).unwrap_err();
        assert!(matches!(failure, Failure::Restart(Some(3))), "{failure:?}");
        assert_eq!(failure.exit_code(), 1);
    }

    #[test]
    fn neg_a_host_that_answers_hello_with_another_major_asks_for_a_restart() {
        let rows = vec![
            row(FIRST, "one", AgentStatus::Working, ""),
            row(FIRST, "two", AgentStatus::Waiting, ""),
        ];
        let host = FakeHost::new(vec![Serve::Answers(vec![hello(2), ok(2, agents(rows))])]);
        let failure = host.ask(WAIT).unwrap_err();
        assert!(matches!(failure, Failure::Restart(Some(2))), "{failure:?}");
    }

    #[test]
    fn neg_the_agents_of_another_major_may_be_unknown() {
        for reply in [refused(2, ErrorCode::Unsupported), ok(2, json!({"n": 1}))] {
            let host = FakeHost::new(vec![Serve::Answers(vec![hello(2), reply])]);
            let failure = host.ask(WAIT).unwrap_err();
            assert!(matches!(failure, Failure::Restart(None)), "{failure:?}");
        }
    }

    #[test]
    fn neg_a_refused_status_exits_by_its_code() {
        for (code, exit) in [(ErrorCode::Forbidden, 3), (ErrorCode::Internal, 1)] {
            let host = FakeHost::new(vec![Serve::Answers(vec![hello(1), refused(2, code)])]);
            let failure = host.ask(WAIT).unwrap_err();
            assert!(
                matches!(failure, Failure::Call(ClientError::Remote(_))),
                "{failure:?}"
            );
            assert_eq!(failure.exit_code(), exit, "{code:?}");
        }
    }

    #[test]
    fn neg_a_status_reply_of_an_unknown_shape_is_an_error() {
        let host = FakeHost::new(vec![Serve::Answers(vec![
            hello(1),
            ok(2, json!({"agents": 5})),
        ])]);
        let failure = host.ask(WAIT).unwrap_err();
        assert!(
            matches!(failure, Failure::Call(ClientError::Protocol(_))),
            "{failure:?}"
        );
        assert_eq!(failure.exit_code(), 1);
    }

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
    fn pos_no_agents_says_so() {
        assert_eq!(render(&[]), "No agents.\n");
    }

    #[test]
    fn pos_agents_are_listed_under_their_project_in_the_hosts_order() {
        let rows = [
            row(SECOND, "builder", AgentStatus::Working, "running a tool"),
            row(FIRST, "scout", AgentStatus::Waiting, "asks"),
            row(SECOND, "tester", AgentStatus::Ended, "done"),
            row(
                SECOND,
                "a-name-longer-than-twenty",
                AgentStatus::Failed,
                "exit 1",
            ),
        ];
        assert_eq!(
            render(&rows),
            "2222222222222222\n\
             \x20 builder              working  claude-haiku-5-5 (running a tool)\n\
             \x20 tester               ended    claude-haiku-5-5 (done)\n\
             \x20 a-name-longer-than-twenty failed   claude-haiku-5-5 (exit 1)\n\
             1111111111111111\n\
             \x20 scout                waiting  claude-haiku-5-5 (asks)\n"
        );
    }

    #[test]
    fn neg_a_reason_cannot_drive_a_terminal_and_is_cut() {
        let rows = [
            row(
                FIRST,
                "one",
                AgentStatus::Failed,
                "a\u{1b}[31m\nb\u{85}c\u{9b}\u{202e}",
            ),
            row(FIRST, "two", AgentStatus::Failed, &"x".repeat(500)),
        ];
        let text = render(&rows);
        assert_eq!(text.lines().count(), 3, "{text}");
        for raw in ['\u{1b}', '\u{85}', '\u{9b}', '\u{202e}'] {
            assert!(!text.contains(raw), "{text:?}");
        }
        assert!(
            text.contains(r"(a\u{1b}[31m\nb\u{85}c\u{9b}\u{202e})"),
            "{text}"
        );
        assert!(text.contains(&format!("({}…)", "x".repeat(199))), "{text}");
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

    #[test]
    fn neg_an_empty_reason_prints_no_brackets() {
        let rows = [row(FIRST, "one", AgentStatus::Working, "")];
        let text = render(&rows);
        assert!(!text.contains(['(', ')']), "{text}");
        let line = text.lines().nth(1).unwrap_or_default();
        assert!(line.starts_with("  one"), "{text}");
        assert_eq!(line, line.trim_end(), "{text}");
    }

    #[test]
    fn pos_a_reason_keeps_its_quotes() {
        let rows = [row(
            FIRST,
            "one",
            AgentStatus::Failed,
            r#"can't read "a.txt""#,
        )];
        let text = render(&rows);
        assert!(text.contains(r#"(can't read "a.txt")"#), "{text}");
    }
}
