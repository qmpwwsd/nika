//! `nika status`: ask the host which agents there are, starting one when none answers
//! (see [`crate::cmd::link`]).

use std::fmt::Write as _;

use nika_kernel::client::ClientError;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{AgentRow, AgentStatus, StatusData};
use serde_json::{from_value, json, to_value};

use crate::cmd::link::{Failure, Link, connect, with_local_link};
use crate::{exit, out};

/// Runs `nika status` and returns the exit code.
pub(crate) fn run(json: bool) -> u8 {
    match with_local_link(ask) {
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

/// Connects, says hello and asks for the agents.
fn ask(link: &Link<'_>) -> Result<StatusData, Failure> {
    let data = connect(link)?
        .call(OpName::Status, json!({}))
        .map_err(Failure::Call)?;
    from_value(data)
        .map_err(|_| Failure::Call(ClientError::Protocol("status reply of an unknown shape")))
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
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use nika_kernel::error::{ErrorBody, ErrorCode};
    use nika_kernel::frame::{read_frame, write_frame};
    use nika_kernel::ids::{AgentId, AgentName, ModelId, ProjectKey};
    use nika_kernel::proto::{AgentStatus, Answer};
    use nika_platform::channel::{Endpoint, FakeServerCheck, Listener};
    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;
    use serde_json::{Value, json, to_value, to_vec};

    use super::*;
    use crate::cmd::link::closed_by_host;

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
                start: Some(&|| Err(io::Error::other("no host is started here"))),
                start_wait: Duration::from_secs(5),
                reply_wait,
                agent_token: None,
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
