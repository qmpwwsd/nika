//! H2: `hook.deliver` over the local channel, in a running host whose clients are told apart by a
//! fake identity (the facts the accept would read), so the same test runs on every OS. The agent
//! table, the tokens, the router, the parker and the connection counts are the host's own.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::frame::{read_frame, write_frame};
use nika_kernel::ids::AgentToken;
use nika_kernel::ops::OpName;
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::{AgentStatus, Answer, ClientKind, HelloArgs, PROTO, Request};
use nika_platform::channel::{Conn, Endpoint, Listener};
#[cfg(unix)]
use nika_platform::private_fs::ensure_private_dir;
use nika_platform::procinfo::own_exe_realpath;
#[cfg(windows)]
use nika_platform::rand::random_bytes;
use nika_platform::testing::TempDir;
// Also on Windows: every OS has a current user.
use nika_platform::user::{Owner, current_owner};
use serde::Serialize;
use serde_json::{Value, json};

use super::hooks::tests::{agent, record, token};
use super::tests::{log_events, no_other_host, temp_config};
use super::*;
use crate::features::hooks::{HookCall, HookReply, Parker};
use crate::features::sessions::{Caller, FakePeerIdentity, Identity, OsPeerIdentity, PeerFacts};
use crate::shared::deadline::Until;
use crate::shared::server::WRITE_LIMIT;

fn current_user() -> Owner {
    current_owner().unwrap()
}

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

/// A connection to `endpoint`, which may not be listening yet.
fn dial(endpoint: &Endpoint) -> Conn {
    let deadline = Instant::now() + WAIT;
    let conn = loop {
        match Conn::connect(endpoint) {
            Ok(conn) => break conn,
            Err(error) => {
                assert!(Instant::now() < deadline, "never connected: {error}");
                thread::sleep(Duration::from_millis(5));
            }
        }
    };
    conn.set_read_timeout(Some(WAIT)).unwrap();
    conn
}

/// A connection to `endpoint` that has said hello as `client`, with the token of agent `n`.
fn hello(endpoint: &Endpoint, client: ClientKind, n: u8) -> Result<HostClient<Conn>, ClientError> {
    let mut conn = HostClient::new(dial(endpoint));
    conn.hello(&HelloArgs {
        proto: PROTO,
        client,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        agent_token: (client != ClientKind::App).then(|| AgentToken::from_bytes([n; 32])),
    })?;
    Ok(conn)
}

/// A server with agent 1 in its table and the host's ops, whose router is the test itself: every
/// call of a hook comes out of `calls`, to be answered when the test likes, or never.
struct Bare {
    _temp: TempDir,
    endpoint: Endpoint,
    calls: Receiver<HookCall>,
}

impl Bare {
    fn start() -> Self {
        Self::start_with(vec![of_agent(1); 1000])
    }

    /// [`start`](Self::start) with agent 2 in the table as well, for connections that read as
    /// `clients`, one each, in the order they are made.
    fn start_with(clients: Vec<PeerFacts>) -> Self {
        let temp = TempDir::new().unwrap();
        let endpoint = temp_endpoint(&temp);
        let listener = Listener::bind(&endpoint).unwrap();
        let sessions = Arc::new(Sessions::new());
        sessions.insert(record(1, 0)).unwrap();
        sessions.insert(record(2, 0)).unwrap();
        let identity = Identity::new(
            Arc::new(FakePeerIdentity::sequence(clients)) as _,
            Arc::clone(&sessions) as _,
            Arc::new(Vec::new),
            None,
        );
        let (sink, calls) = mpsc::channel();
        let server = assemble_over(
            &sessions,
            current_user(),
            PROTO,
            identity,
            limiter_over(Arc::new(SystemClock)),
            Extras {
                hooks: Some(HookChannel::new(sink, Parker::start().unwrap())),
                ..Extras::default()
            },
        );
        thread::spawn(move || match server.serve(&listener) {});
        Self {
            _temp: temp,
            endpoint,
            calls,
        }
    }

    /// A hook of agent 1, as soon as the agent has a place for one.
    fn hook(&self) -> HostClient<Conn> {
        let deadline = Instant::now() + WAIT;
        loop {
            match hello(&self.endpoint, ClientKind::Hook, 1) {
                Ok(client) => return client,
                Err(error) => assert!(Instant::now() < deadline, "no place: {error:?}"),
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether one more hook of agent 1 is served now.
    fn has_a_place(&self) -> Result<HostClient<Conn>, ClientError> {
        hello(&self.endpoint, ClientKind::Hook, 1)
    }

    /// The next call the router gets.
    fn call(&self) -> HookCall {
        self.calls.recv_timeout(WAIT).unwrap()
    }
}

/// Longer than a call waits for its answer before it may be parked (50 ms).
const STALL: Duration = Duration::from_millis(300);

#[test]
fn pos_a_slow_stop_keeps_its_slot_and_its_connection() {
    let bare = Bare::start();
    let mut slow = bare.hook();
    let (answered, answers) = mpsc::channel();
    let calling = thread::spawn(move || {
        for _ in 0..2 {
            let _ = answered.send(deliver(&mut slow, deliver_args(1, "Stop")));
        }
    });

    let first = bare.call();
    thread::sleep(STALL);
    // The stalled call keeps one of the agent's two places.
    let _other = bare.has_a_place().unwrap();
    assert!(
        bare.has_a_place().is_err(),
        "the slow call gave back its place"
    );
    first.reply.send(HookReply::Empty).unwrap();
    assert_eq!(answers.recv_timeout(WAIT).unwrap(), Ok(json!({})));

    // The same connection goes on.
    bare.call().reply.send(HookReply::Empty).unwrap();
    assert_eq!(answers.recv_timeout(WAIT).unwrap(), Ok(json!({})));
    calling.join().unwrap();
}

#[test]
fn neg_a_second_permission_request_during_a_stall_is_not_parked() {
    let bare = Bare::start();
    let _first = ask_permission(bare.hook());
    let _second = ask_permission(bare.hook());
    let _stalled = [bare.call(), bare.call()];
    thread::sleep(STALL);

    // One call is parked and has given back its place; the other keeps the second.
    let _third = bare.has_a_place().unwrap();

    assert!(bare.has_a_place().is_err(), "both calls were parked");
}

#[test]
fn pos_an_agent_can_be_held_again_after_its_answer() {
    let bare = Bare::start();
    for round in 0..2 {
        let held = ask_permission(bare.hook());
        let call = bare.call();
        thread::sleep(STALL);
        // Parked: both places of the agent are free.
        let others = [bare.hook(), bare.hook()];
        call.reply.send(HookReply::Empty).unwrap();
        assert_eq!(held.recv_timeout(WAIT).unwrap(), Ok(json!({})), "{round}");
        drop(others);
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
        HostClient::new(self.dial())
    }

    /// The same connection with no client in front of it, for a test that does not read.
    fn dial(&self) -> Conn {
        dial(&self.endpoint)
    }

    /// A connection that has said hello as `client`, with the agent token of agent `n`.
    fn hello(&self, client: ClientKind, n: u8) -> Result<HostClient<Conn>, ClientError> {
        hello(&self.endpoint, client, n)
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
fn ask_permission(client: HostClient<Conn>) -> Receiver<Result<Value, ClientError>> {
    ask_permission_of(client, 1)
}

/// [`ask_permission`] of agent `n`.
fn ask_permission_of(mut client: HostClient<Conn>, n: u8) -> Receiver<Result<Value, ClientError>> {
    let (answered, answer) = mpsc::channel();
    thread::spawn(move || {
        let _ = answered.send(deliver(&mut client, deliver_args(n, "PermissionRequest")));
    });
    answer
}

/// How many of `frames` a connection of this OS takes while its peer reads nothing, each written
/// within [`WRITE_LIMIT`], as the thread of a connection writes its answers.
fn taken(frames: Vec<Vec<u8>>) -> usize {
    let temp = TempDir::new().unwrap();
    let endpoint = temp_endpoint(&temp);
    let listener = Listener::bind(&endpoint).unwrap();
    let client = Conn::connect(&endpoint).unwrap();
    let mut server = listener.accept().unwrap().conn;
    let (wrote, count) = mpsc::channel();
    thread::spawn(move || {
        for frame in frames {
            let mut limited = Until {
                conn: &mut server,
                deadline: Instant::now() + WRITE_LIMIT,
            };
            if write_frame(&mut limited, &frame).is_err() || wrote.send(()).is_err() {
                break;
            }
        }
    });
    let mut taken = 0;
    while count.recv_timeout(Duration::from_millis(200)).is_ok() {
        taken += 1;
    }
    drop(client);
    taken
}

/// A place for a connection of a test's own.
fn temp_endpoint(temp: &TempDir) -> Endpoint {
    #[cfg(unix)]
    {
        let run = temp.path().join("run");
        ensure_private_dir(&run, &current_owner().unwrap()).unwrap();
        Endpoint::Unix(run.join("s.sock"))
    }
    #[cfg(windows)]
    {
        let _ = temp;
        Endpoint::Pipe(format!(
            r"\\.\pipe\nika-test-{:016x}",
            u64::from_be_bytes(random_bytes::<8>().unwrap())
        ))
    }
}

fn frame_of(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

/// The answer to a request `{"id": id}`, which names no op.
fn invalid_answer(id: u32) -> Vec<u8> {
    frame_of(&Answer::Err {
        id,
        err: ErrorBody {
            code: ErrorCode::Invalid,
            reason: None,
            detail: None,
        },
    })
}

/// The id of the `PermissionRequest` of the client that reads nothing.
const DEAF_ID: u32 = 2;

/// How many answers to `{"id": u32::MAX}` and then to `{"id": 0}` fill a connection whose peer
/// reads nothing so that the answer of its held call no longer fits. Worked out on connections of
/// the test's own, because the room of a buffer differs from one OS to the next.
fn fill() -> (usize, usize) {
    let (long, short) = (invalid_answer(u32::MAX), invalid_answer(0));
    let held = frame_of(&Answer::Ok {
        id: DEAF_ID,
        data: json!({}),
    });
    let all_long = taken(vec![long.clone(); 20_000]);
    for longs in (0..=all_long).rev().take(16) {
        let mut frames = vec![long.clone(); longs];
        frames.extend(vec![short.clone(); 100]);
        let shorts = taken(frames.clone()) - longs;
        frames.truncate(longs + shorts);
        frames.push(held.clone());
        if taken(frames) == longs + shorts {
            return (longs, shorts);
        }
    }
    panic!("no fill leaves too little room for the held answer");
}

#[test]
fn neg_a_parked_client_that_never_reads_does_not_hold_up_another_agents_answer() {
    let (longs, shorts) = fill();
    // The router is the test, so it lets the holds go in a fixed order: the host's own router
    // lets them go in the order of a map.
    let bare = Bare::start_with(vec![of_agent(1), of_agent(2)]);
    // Agent 1's client: a hello whose answer it reads, then nothing more is read.
    let mut deaf = dial(&bare.endpoint);
    let greeting = Request::new(
        1,
        OpName::Hello.as_str(),
        json!(HelloArgs {
            proto: PROTO,
            client: ClientKind::Hook,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            agent_token: Some(AgentToken::from_bytes([1; 32])),
        }),
    );
    write_frame(&mut deaf, &frame_of(&greeting)).unwrap();
    read_frame(&mut deaf).unwrap();
    let ids = std::iter::repeat_n(u32::MAX, longs).chain(std::iter::repeat_n(0, shorts));
    for id in ids {
        write_frame(&mut deaf, &frame_of(&json!({"id": id}))).unwrap();
    }
    let permission = Request::new(
        DEAF_ID,
        OpName::HookDeliver.as_str(),
        deliver_args(1, "PermissionRequest"),
    );
    write_frame(&mut deaf, &frame_of(&permission)).unwrap();
    let deaf_call = bare.call();
    let agent_two = hello(&bare.endpoint, ClientKind::Hook, 2).unwrap();
    let other = ask_permission_of(agent_two, 2);
    let other_call = bare.call();
    // Long enough for both calls to be parked, agent 1's first.
    thread::sleep(STALL);

    let released = Instant::now();
    deaf_call.reply.send(HookReply::Empty).unwrap();
    // By now the thread of the parked calls is writing agent 1's answer.
    thread::sleep(Duration::from_millis(200));
    other_call.reply.send(HookReply::Empty).unwrap();

    assert_eq!(other.recv_timeout(WAIT).unwrap(), Ok(json!({})));
    let waited = released.elapsed();
    // The first proves that the answer of agent 1 did not fit, the second that its limit ended it.
    assert!(waited >= Duration::from_millis(1500), "{waited:?}");
    assert!(waited < Duration::from_secs(3), "{waited:?}");
    drop(deaf);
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
