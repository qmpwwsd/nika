//! H2: `hook.deliver` over the local channel, in a running host whose clients are told apart by a
//! fake identity (the facts the accept would read), so the same test runs on every OS. The agent
//! table, the tokens, the router, the parker and the connection counts are the host's own.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::error::ErrorCode;
use nika_kernel::ids::AgentToken;
use nika_kernel::ops::OpName;
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::{AgentStatus, ClientKind, HelloArgs, PROTO};
use nika_platform::channel::{Conn, Endpoint};
use nika_platform::procinfo::own_exe_realpath;
use nika_platform::testing::TempDir;
use serde_json::{Value, json};

use super::hooks::tests::{agent, record, token};
use super::tests::{log_events, no_other_host, temp_config};
use super::*;
use crate::features::sessions::{Caller, FakePeerIdentity, Identity, OsPeerIdentity, PeerFacts};

/// How long a test waits for something that must happen before it fails instead of hanging.
const WAIT: Duration = Duration::from_secs(10);

/// What the host reads of a connection from the tree of agent `n`.
fn of_agent(n: u8) -> PeerFacts {
    facts(ChainResult::Agent(agent(n)), None)
}

/// What the host reads of a connection outside every agent's tree that runs `exe`.
fn facts(chain: ChainResult, exe: Option<PathBuf>) -> PeerFacts {
    PeerFacts {
        pid: 4242,
        alive: true,
        start: Some(ProcStart(10)),
        accepted_at: ProcStart(20),
        chain,
        outside_claude: false,
        exe,
    }
}

/// A running host with the agents 1 and 2 in its table, whose connections read as `clients`, one
/// each, in the order they are made.
struct Host {
    temp: TempDir,
    endpoint: Endpoint,
    sessions: Arc<Sessions>,
    running: thread::JoinHandle<Result<RunOutcome, HostError>>,
}

impl Host {
    fn start(clients: Vec<PeerFacts>) -> Self {
        let temp = TempDir::new().unwrap();
        let mut config = temp_config(&temp);
        config.idle_exit = Duration::from_secs(60);
        config.app_exe = Some(own_exe_realpath().unwrap());
        let endpoint = config.endpoint.clone();
        let sessions = Arc::new(Sessions::new());
        sessions.insert(record(1, 0)).unwrap();
        sessions.insert(record(2, 0)).unwrap();
        let peers = Arc::new(FakePeerIdentity::sequence(clients));
        let table = Arc::clone(&sessions);
        let running = thread::spawn(move || {
            let make = move |_: &Arc<OsPeerIdentity>,
                             sessions: &Arc<Sessions>,
                             app_exe: Option<PathBuf>| {
                Identity::new(
                    Arc::clone(&peers) as _,
                    Arc::clone(sessions) as _,
                    Arc::new(Vec::new),
                    app_exe,
                )
            };
            claim_and_serve_over(
                &config,
                &no_other_host(),
                "test-policy",
                &table,
                &H1Listener::bind,
                &make,
            )
        });
        Self {
            temp,
            endpoint,
            sessions,
            running,
        }
    }

    /// A connection that has said nothing yet.
    fn connect(&self) -> HostClient<Conn> {
        let deadline = Instant::now() + WAIT;
        let conn = loop {
            match Conn::connect(&self.endpoint) {
                Ok(conn) => break conn,
                Err(error) => {
                    assert!(Instant::now() < deadline, "never connected: {error}");
                    thread::sleep(Duration::from_millis(5));
                }
            }
        };
        conn.set_read_timeout(Some(WAIT)).unwrap();
        HostClient::new(conn)
    }

    /// A connection that has said hello as `client`, with the agent token of agent `n`.
    fn hello(&self, client: ClientKind, n: u8) -> Result<HostClient<Conn>, ClientError> {
        let mut conn = self.connect();
        conn.hello(&HelloArgs {
            proto: PROTO,
            client,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            agent_token: (client != ClientKind::App).then(|| AgentToken::from_bytes([n; 32])),
        })?;
        Ok(conn)
    }

    /// A connection of a hook of agent 1.
    fn hook(&self) -> HostClient<Conn> {
        self.hello(ClientKind::Hook, 1).unwrap()
    }

    /// The status and reason of agent `n`.
    fn row_of(&self, n: u8) -> (AgentStatus, String) {
        let rows = self.sessions.rows(&Caller::User);
        let row = rows.into_iter().find(|row| row.id == agent(n)).unwrap();
        (row.status, row.reason)
    }
}

/// The arguments of `hook.deliver` with the hook token of agent `n`.
fn deliver_args(n: u8, event: &str) -> Value {
    json!({
        "token": token(n),
        "event": event,
        "body": {"hook_event_name": event, "session_id": "s"},
    })
}

fn deliver(client: &mut HostClient<Conn>, args: Value) -> Result<Value, ClientError> {
    client.call(OpName::HookDeliver, args)
}

/// The code and reason of the refusal `result` is.
fn refusal_of(result: Result<Value, ClientError>) -> (ErrorCode, Option<String>) {
    match result {
        Err(ClientError::Remote(body)) => (body.code, body.reason),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// Sends a `PermissionRequest` of agent 1 on a connection of its own thread, and gives where its
/// answer comes out.
fn ask_permission(mut client: HostClient<Conn>) -> Receiver<Result<Value, ClientError>> {
    let (answered, answer) = mpsc::channel();
    thread::spawn(move || {
        let _ = answered.send(deliver(&mut client, deliver_args(1, "PermissionRequest")));
    });
    answer
}

#[test]
fn pos_hook_deliver_stop_sets_waiting() {
    let host = Host::start(vec![of_agent(1)]);
    let mut hook = host.hook();
    assert_eq!(host.row_of(1), (AgentStatus::Working, "start".to_owned()));

    let answer = deliver(&mut hook, deliver_args(1, "Stop"));

    assert_eq!(answer, Ok(json!({})));
    assert_eq!(
        host.row_of(1),
        (AgentStatus::Waiting, "hook:Stop".to_owned())
    );
    // The connection goes on: only a held call leaves its thread.
    assert_eq!(deliver(&mut hook, deliver_args(1, "Stop")), Ok(json!({})));
}

#[test]
fn neg_hook_deliver_with_another_agents_token_is_forbidden() {
    let host = Host::start(vec![of_agent(1)]);
    let mut hook = host.hook();

    let other = deliver(&mut hook, deliver_args(2, "Stop"));
    let unknown = deliver(&mut hook, deliver_args(9, "Stop"));

    assert_eq!(refusal_of(other), (ErrorCode::Forbidden, None));
    assert_eq!(refusal_of(unknown), (ErrorCode::Forbidden, None));
    for n in [1, 2] {
        assert_eq!(host.row_of(n), (AgentStatus::Working, "start".to_owned()));
    }
}

#[test]
fn neg_hook_deliver_from_a_user_or_agent_caller_is_forbidden() {
    // The user's terminal (no agent token) and the agent's own command line.
    let host = Host::start(vec![facts(ChainResult::Root, None), of_agent(1)]);
    let mut user = host.connect();
    user.hello(&HelloArgs {
        proto: PROTO,
        client: ClientKind::Cli,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        agent_token: None,
    })
    .unwrap();
    let mut cli_of_agent = host.hello(ClientKind::Cli, 1).unwrap();

    for client in [&mut user, &mut cli_of_agent] {
        let answer = deliver(client, deliver_args(1, "Stop"));

        assert_eq!(refusal_of(answer), (ErrorCode::Forbidden, None));
    }
    assert_eq!(host.row_of(1), (AgentStatus::Working, "start".to_owned()));
}

#[test]
fn neg_hook_deliver_bad_event_or_body_is_invalid() {
    let host = Host::start(vec![of_agent(1)]);
    let mut hook = host.hook();
    let stop = json!({"hook_event_name": "Stop"});
    let bad = [
        // Not one of the eleven events.
        json!({"token": token(1), "event": "SessionStart",
               "body": {"hook_event_name": "SessionStart"}}),
        // Not an object.
        json!({"token": token(1), "event": "Stop", "body": "Stop"}),
        json!({"token": token(1), "event": "Stop", "body": [stop.clone()]}),
        // The body names another event.
        json!({"token": token(1), "event": "PreToolUse", "body": stop.clone()}),
        // A token of another shape, a missing field, a field too many.
        json!({"token": "1", "event": "Stop", "body": stop.clone()}),
        json!({"event": "Stop", "body": stop.clone()}),
        json!({"token": token(1), "event": "Stop", "body": stop, "agent": "x"}),
    ];

    for args in bad {
        let answer = deliver(&mut hook, args.clone());

        assert_eq!(refusal_of(answer), (ErrorCode::Invalid, None), "{args}");
    }
    assert_eq!(host.row_of(1), (AgentStatus::Working, "start".to_owned()));
}

/// Waits until two more connections of agent 1 are served at once, which its limit of two allows
/// only when the held one has given back its place, and gives them.
fn two_more_hooks(host: &Host) -> [HostClient<Conn>; 2] {
    let deadline = Instant::now() + WAIT;
    loop {
        let one = host.hello(ClientKind::Hook, 1);
        let two = host.hello(ClientKind::Hook, 1);
        if let (Ok(one), Ok(two)) = (one, two) {
            return [one, two];
        }
        assert!(Instant::now() < deadline, "the held call kept its slot");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn pos_h2_hold_parks_the_connection_and_frees_its_slot() {
    let host = Host::start(vec![of_agent(1); 1000]);
    let held = ask_permission(host.hook());

    let [mut one, _two] = two_more_hooks(&host);

    // The call is still held: no answer on its connection.
    assert_eq!(
        held.recv_timeout(Duration::from_millis(300)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    assert_eq!(deliver(&mut one, deliver_args(1, "Stop")), Ok(json!({})));
}

#[test]
fn neg_h2_second_hold_is_hook_pending() {
    let host = Host::start(vec![of_agent(1), of_agent(1)]);
    let first = ask_permission(host.hook());
    let second = ask_permission(host.hook());

    // One of the two is held and the other refused; the refused one is the answer that comes.
    let deadline = Instant::now() + WAIT;
    let (refused, held) = loop {
        if let Ok(answer) = first.try_recv() {
            break (answer, second);
        }
        if let Ok(answer) = second.try_recv() {
            break (answer, first);
        }
        assert!(Instant::now() < deadline, "neither call was refused");
        thread::sleep(Duration::from_millis(5));
    };

    assert_eq!(
        refusal_of(refused),
        (ErrorCode::Conflict, Some("hook-pending".to_owned()))
    );
    assert_eq!(
        held.recv_timeout(Duration::from_millis(300)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
}

#[test]
fn pos_h2_host_exit_answers_a_held_call_with_empty_json() {
    let app = facts(ChainResult::Root, Some(own_exe_realpath().unwrap()));
    let host = Host::start(vec![of_agent(1), of_agent(1), app]);
    let first = ask_permission(host.hook());
    let second = ask_permission(host.hook());
    let paths = temp_config(&host.temp).paths;
    let deadline = Instant::now() + WAIT;
    // The refusal of the other call proves that one call is held.
    while !log_events(&paths)
        .iter()
        .any(|line| line.starts_with("hook_refused status=409 reason=second-hold"))
    {
        assert!(Instant::now() < deadline, "no second hold was refused");
        thread::sleep(Duration::from_millis(5));
    }
    let mut app = host.hello(ClientKind::App, 0).unwrap();

    let ended = app.call(OpName::Shutdown, json!({"end_agents": true}));

    assert_eq!(ended.unwrap(), json!({}));
    let answers = [first, second].map(|answer| answer.recv_timeout(WAIT).unwrap());
    let empty = answers.iter().filter(|answer| **answer == Ok(json!({})));
    assert_eq!(empty.count(), 1, "{answers:?}");
    let outcome = host.running.join().unwrap();
    assert!(matches!(outcome, Ok(RunOutcome::Exited)), "{outcome:?}");
}
