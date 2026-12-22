//! Tests of the host's hook plumbing as a whole: the real listener, router, parker, agent table
//! and log, with a raw `TcpStream` as Claude. What each part does alone is tested beside it; these
//! are about what only the wiring decides: that a post reaches the table, that the refusals share
//! one throttled log line, that the ticker lets the holds go, and that leaving lets go every hold.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::error::ErrorCode;
use nika_kernel::ids::{AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};
use nika_kernel::ops::OpName;
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::{AgentStatus, ClientKind, HelloArgs, PROTO};
use nika_platform::channel::{Conn, Endpoint};
use nika_platform::paths::Paths;
use nika_platform::procinfo::own_exe_realpath;
use nika_platform::testing::TempDir;
use serde_json::json;

use super::*;
use crate::compose::tests::{log_events, no_other_host, started_line, temp_config, temp_paths};
use crate::compose::{claim_and_serve_over, claim_and_serve_with};
use crate::features::hooks::h1_client::{Client, Reply, Request};
use crate::features::hooks::{self as hook_ops, HOLD_TIMEOUT};
use crate::features::sessions::{
    AgentRecord, AgentRole, AgentState, Caller, ChainResult, FakePeerIdentity, Identity, NoAgents,
    OsPeerIdentity, PeerFacts,
};
use crate::shared::clock::{FakeClock, SystemClock};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, RequestCtx};
use crate::shared::throttle::LOG_WINDOW;
use crate::{HostConfig, RunOutcome};

/// How long a test waits for something that must happen before it fails instead of hanging.
const WAIT: Duration = Duration::from_secs(10);

pub(in crate::compose) fn agent(n: u8) -> AgentId {
    AgentId::from_bytes([n; 8])
}

/// The line the log writes when the hold of agent `n` is let go for `why`.
fn released(n: u8, why: &str) -> String {
    format!("hold_released agent={} why={why}", agent(n).as_str())
}

pub(in crate::compose) fn token(n: u8) -> String {
    HookToken::from_bytes([n; 32]).as_str().to_owned()
}

/// Waits until `done` holds, or fails the test.
fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

/// The agent `n` as the table keeps it.
pub(in crate::compose) fn record(n: u8, now_ms: u64) -> AgentRecord {
    AgentRecord {
        id: agent(n),
        project: ProjectKey::parse("2222222222222222").unwrap(),
        name: AgentName::parse(&format!("agent-{n}")).unwrap(),
        model: ModelId::parse("claude-haiku-5-5").unwrap(),
        role: AgentRole::Agent,
        session: SessionId::from_random([n; 16]),
        process: None,
        agent_token: AgentToken::from_bytes([n; 32]),
        hook_token: HookToken::from_bytes([n; 32]),
        state: AgentState::started(now_ms),
    }
}

/// A running hook plumbing with a table, a clock that stands still, and a log of its own.
struct Rig {
    _temp: TempDir,
    paths: Paths,
    sessions: Arc<Sessions>,
    clock: Arc<FakeClock>,
    hooks: Hooks,
}

impl Rig {
    fn start() -> Self {
        let temp = TempDir::new().unwrap();
        let paths = temp_paths(&temp);
        let log = Arc::new(HostLog::open(&paths).unwrap());
        let sessions = Arc::new(Sessions::new());
        let clock = Arc::new(FakeClock::new());
        let hooks = Hooks::start(
            Arc::clone(&sessions),
            Arc::clone(&clock) as Arc<dyn Clock>,
            log,
            HOLD_TIMEOUT,
            H1Listener::bind(),
        )
        .unwrap_or_else(|error| panic!("the hooks did not start: {error}"));
        Self {
            _temp: temp,
            paths,
            sessions,
            clock,
            hooks,
        }
    }

    fn add_agent(&self, n: u8) {
        self.sessions
            .insert(record(n, self.clock.unix_ms()))
            .unwrap();
    }

    /// Posts `event` for agent `n` as Claude would, and reads the answer.
    fn post(&self, event: &str, n: u8) -> Reply {
        Client::exchange(
            self.hooks.port(),
            &Request::hook(self.hooks.port(), event, &token(n)),
        )
    }

    /// Sends a `PermissionRequest` of agent `n` and gives the connection, once the router holds it.
    fn hold(&self, n: u8) -> Client {
        let held = self.hooks.router.held();
        let mut client = Client::connect(self.hooks.port());
        let request = Request::hook(self.hooks.port(), "PermissionRequest", &token(n));
        client.send(&request.bytes());
        wait_until("the router holds the request", || {
            self.hooks.router.held() > held
        });
        client
    }

    fn row_of(&self, n: u8) -> (AgentStatus, String) {
        let rows = self.sessions.rows(&Caller::User);
        let row = rows.into_iter().find(|row| row.id == agent(n)).unwrap();
        (row.status, row.reason)
    }

    fn log(&self) -> Vec<String> {
        log_events(&self.paths)
    }
}

/// The body of every accepted hook.
const EMPTY: &[u8] = b"{}";

#[test]
fn pos_a_stop_posted_to_the_listener_reaches_the_agent_table() {
    let rig = Rig::start();
    rig.add_agent(1);
    assert_eq!(rig.row_of(1), (AgentStatus::Working, "start".to_owned()));

    let reply = rig.post("Stop", 1);

    assert_eq!(reply.status(), Some(200));
    assert_eq!(reply.body(), EMPTY);
    assert_eq!(
        rig.row_of(1),
        (AgentStatus::Waiting, "hook:Stop".to_owned())
    );
    assert_eq!(rig.log(), Vec::<String>::new());
}

#[test]
fn pos_h1_gives_the_hook_url_of_the_bound_port_and_h2_the_command_of_the_trusted_nika() {
    let rig = Rig::start();
    let nika = if cfg!(windows) {
        PathBuf::from(r"C:\trusted\nika.exe")
    } else {
        PathBuf::from("/trusted/nika")
    };

    let h1 = rig.hooks.wiring(Transport::H1).target(&nika);
    let h2 = rig.hooks.wiring(Transport::H2).target(&nika);

    assert_eq!(
        h1,
        HookTarget::Http {
            port: rig.hooks.port()
        }
    );
    assert_eq!(h2, HookTarget::Command { nika });
}

#[test]
fn neg_h1_names_no_program_and_h2_names_no_port() {
    let rig = Rig::start();
    let one = PathBuf::from("/one/nika");
    let other = PathBuf::from("/other/nika");

    let h1_one = rig.hooks.wiring(Transport::H1).target(&one);
    let h1_other = rig.hooks.wiring(Transport::H1).target(&other);

    assert_eq!(h1_one, h1_other, "H1 does not depend on the program");
    assert!(
        !format!("{:?}", rig.hooks.wiring(Transport::H2).target(&one))
            .contains(&rig.hooks.port().to_string()),
        "H2 does not name the port"
    );
}

#[test]
fn pos_the_exit_observer_of_the_hooks_lets_go_the_hold_of_the_agent_that_ended() {
    let rig = Rig::start();
    rig.add_agent(1);
    let mut held = rig.hold(1);

    rig.hooks.exit().exited(&agent(1));

    let reply = held.read_reply(WAIT);
    assert_eq!(reply.status(), Some(200));
    assert_eq!(reply.body(), EMPTY);
}

#[test]
fn neg_a_token_the_table_does_not_know_is_403_and_changes_nothing() {
    let rig = Rig::start();
    rig.add_agent(1);

    let unknown = Client::exchange(
        rig.hooks.port(),
        &Request::hook(rig.hooks.port(), "Stop", &token(9)),
    );
    rig.sessions.revoke(&agent(1));
    let revoked = rig.post("Stop", 1);

    assert_eq!(unknown.status(), Some(403));
    assert_eq!(revoked.status(), Some(403));
    // Neither post reached the agent: its row is as it was started.
    assert_eq!(rig.row_of(1), (AgentStatus::Working, "start".to_owned()));
}

#[test]
fn pos_a_refused_hook_is_logged_once_in_a_window_with_the_count_of_the_others() {
    let rig = Rig::start();
    // Five posts with a token nobody holds: one line for the window, and the four are counted.
    for _ in 0..5 {
        let reply = Client::exchange(
            rig.hooks.port(),
            &Request::hook(rig.hooks.port(), "Stop", &token(9)),
        );
        assert_eq!(reply.status(), Some(403));
    }
    assert_eq!(
        rig.log(),
        ["hook_refused status=403 reason=token suppressed=0"]
    );

    rig.clock.advance(LOG_WINDOW);
    let reply = Client::exchange(
        rig.hooks.port(),
        &Request::hook(rig.hooks.port(), "Stop", &token(9)),
    );

    assert_eq!(reply.status(), Some(403));
    assert_eq!(
        rig.log(),
        [
            "hook_refused status=403 reason=token suppressed=0",
            "hook_refused status=403 reason=token suppressed=4",
        ]
    );
}

#[test]
fn pos_a_second_permission_request_is_answered_empty_and_logged_through_the_shared_throttle() {
    let rig = Rig::start();
    rig.add_agent(1);
    let mut first = rig.hold(1);

    let second = rig.post("PermissionRequest", 1);

    assert_eq!(second.status(), Some(200));
    assert_eq!(second.body(), EMPTY);
    assert_eq!(rig.hooks.router.held(), 1, "the first hold is still open");
    assert_eq!(
        rig.log(),
        ["hook_refused status=409 reason=second-hold suppressed=0"]
    );
    // The first one is still held: nothing was answered on its connection.
    let quiet = first.read_reply(Duration::from_millis(100));
    assert_eq!(quiet.bytes, b"");
    assert!(!quiet.closed);
}

#[test]
fn pos_the_ticker_lets_a_hold_go_once_it_has_run_out() {
    let rig = Rig::start();
    rig.add_agent(1);
    let mut client = rig.hold(1);
    // The clock stands still: only the test moves it, and the ticker, which looks every second,
    // finds the hold old enough.
    rig.clock.advance(HOLD_TIMEOUT);

    let reply = client.read_reply(WAIT);

    assert_eq!(reply.status(), Some(200));
    assert_eq!(reply.body(), EMPTY);
    assert_eq!(rig.hooks.router.held(), 0);
    assert_eq!(rig.log(), [released(1, "timeout")]);
}

#[test]
fn neg_a_hold_that_has_not_run_out_is_kept_by_the_ticker() {
    let rig = Rig::start();
    rig.add_agent(1);
    let mut client = rig.hold(1);
    rig.clock
        .advance(HOLD_TIMEOUT.saturating_sub(Duration::from_secs(1)));

    // Longer than a tick of the ticker, so it has looked at least once.
    let quiet = client.read_reply(Duration::from_millis(1500));

    assert_eq!(quiet.bytes, b"");
    assert!(!quiet.closed);
    assert_eq!(rig.hooks.router.held(), 1);
}

#[test]
fn pos_closing_lets_go_every_hold_with_empty_json_and_waits_for_the_answers() {
    let rig = Rig::start();
    rig.add_agent(1);
    rig.add_agent(2);
    let mut one = rig.hold(1);
    let mut two = rig.hold(2);

    rig.hooks.close();

    // The answers were on their sockets before `close` returned: nothing awaits an answer.
    assert!(rig.hooks.listener.wait_replies(Duration::ZERO));
    for client in [&mut one, &mut two] {
        let reply = client.read_reply(WAIT);
        assert_eq!(reply.status(), Some(200));
        assert_eq!(reply.body(), EMPTY);
    }
    let mut lines = rig.log();
    lines.sort();
    assert_eq!(lines, [released(1, "host-exit"), released(2, "host-exit")]);
}

#[test]
fn pos_closing_gives_the_second_wait_only_what_the_first_left() {
    let spent = Duration::from_millis(50);
    let limit = Duration::from_secs(3);
    let left = std::cell::Cell::new(None);

    drain(
        limit,
        [&|_| thread::sleep(spent), &|rest| left.set(Some(rest))],
    );

    assert!(
        left.get()
            .is_some_and(|rest| rest <= limit.saturating_sub(spent))
    );
}

#[test]
fn pos_closing_waits_for_the_answer_of_a_parked_channel_call() {
    let rig = Rig::start();
    rig.add_agent(1);
    let table = hook_ops::register(OpTable::new(), &rig.sessions, rig.hooks.channel());
    let mut ctx = RequestCtx::new(ConnInfo::test());
    ctx.caller = Some(Caller::Hook { agent: agent(1) });
    ctx.req = Some(nika_kernel::proto::Request {
        v: 1,
        id: 7,
        op: OpName::HookDeliver.as_str().to_owned(),
        args: json!({
            "token": token(1),
            "event": "PermissionRequest",
            "body": {"hook_event_name": "PermissionRequest", "session_id": "s"},
        }),
    });
    (table.get(OpName::HookDeliver).unwrap().run)(&ctx).unwrap();
    let written = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&written);
    // A slow connection: the answer is on it only after a moment.
    ctx.deferred
        .take()
        .expect("the request is held")
        .hand_over(Box::new(move |result| {
            thread::sleep(Duration::from_millis(200));
            assert_eq!(result, Ok(json!({})));
            seen.store(true, Ordering::Release);
        }));

    rig.hooks.close();

    assert!(written.load(Ordering::Acquire));
}

#[test]
fn pos_closing_twice_does_nothing_the_second_time() {
    let rig = Rig::start();
    rig.add_agent(1);
    let mut client = rig.hold(1);

    rig.hooks.close();
    rig.hooks.close();

    let reply = client.read_reply(WAIT);
    assert_eq!(reply.body(), EMPTY);
    assert_eq!(rig.log(), [released(1, "host-exit")]);
}

#[test]
fn neg_nothing_is_taken_after_closing() {
    let rig = Rig::start();
    rig.add_agent(1);
    let port = rig.hooks.port();

    rig.hooks.close();

    // The listener is shut: a connection is refused, or is closed with no answer.
    let reply = Client::try_connect(port).map(|mut client| {
        client.send(&Request::hook(port, "Stop", &token(1)).bytes());
        client.read_reply(Duration::from_secs(2))
    });
    assert!(reply.is_none_or(|reply| reply.status().is_none()));
    assert_eq!(rig.row_of(1), (AgentStatus::Working, "start".to_owned()));
}

#[test]
fn pos_dropping_the_hooks_lets_go_the_holds_like_closing() {
    let rig = Rig::start();
    rig.add_agent(1);
    let mut client = rig.hold(1);
    let Rig { hooks, paths, .. } = rig;

    drop(hooks);

    let reply = client.read_reply(WAIT);
    assert_eq!(reply.body(), EMPTY);
    assert_eq!(log_events(&paths), [released(1, "host-exit")]);
}

#[test]
fn neg_a_listener_that_could_not_be_bound_is_a_hooks_error_without_the_os_text() {
    let temp = TempDir::new().unwrap();
    let log = Arc::new(HostLog::open(&temp_paths(&temp)).unwrap());

    let started = Hooks::start(
        Arc::new(Sessions::new()),
        Arc::new(SystemClock),
        log,
        Duration::from_secs(30),
        Err(io::Error::from(io::ErrorKind::AddrInUse)),
    );

    let error = started.err().expect("no hooks without a listener");
    assert!(matches!(error, HostError::Hooks(io::ErrorKind::AddrInUse)));
    assert_eq!(error.to_string(), "hook listener error: address in use");
}

#[test]
fn neg_a_host_whose_hook_listener_fails_does_not_serve_and_leaves_no_host_json() {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);

    let outcome = claim_and_serve_with(
        &config,
        &no_other_host(),
        "test-policy",
        &Arc::new(Sessions::new()),
        &|| Err(io::Error::from(io::ErrorKind::AddrInUse)),
    );

    assert!(
        matches!(outcome, Err(HostError::Hooks(io::ErrorKind::AddrInUse))),
        "{outcome:?}"
    );
    assert!(!config.paths.run.join("host.json").exists());
    assert_eq!(log_events(&config.paths)[0], started_line());
}

#[test]
fn neg_a_host_that_loses_the_claim_never_binds_the_hook_listener() {
    use crate::shared::instance::{Instance, Terms};
    use nika_kernel::proto::PROTO;
    use std::sync::atomic::{AtomicBool, Ordering};

    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    let terms = Terms {
        proto: PROTO,
        check_every: config.inode_check_every,
        changes: Box::new(|_| {}),
    };
    let first = Instance::claim(
        &config.paths,
        &config.endpoint,
        &no_other_host(),
        Arc::new(|_| {}),
        terms,
    );
    let first = first.unwrap().expect("the first host takes the place");
    let bound = AtomicBool::new(false);

    let outcome = claim_and_serve_with(
        &config,
        &no_other_host(),
        "test-policy",
        &Arc::new(Sessions::new()),
        &|| {
            bound.store(true, Ordering::SeqCst);
            H1Listener::bind()
        },
    );

    assert!(
        matches!(outcome, Ok(RunOutcome::AnotherHostRunning)),
        "{outcome:?}"
    );
    assert!(!bound.load(Ordering::SeqCst));
    drop(first);
}

/// Connects to the host's socket as it comes up and says hello as the desktop app, which is this
/// test's own program (`app_exe`).
fn connect_as_app(endpoint: &Endpoint) -> HostClient<Conn> {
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
    let mut app = HostClient::new(conn);
    app.hello(&HelloArgs {
        proto: PROTO,
        client: ClientKind::App,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        agent_token: None,
    })
    .unwrap();
    app
}

/// The `identity` stage of a host whose one client is the verified app, whatever the OS says of
/// the client's process: the facts are those of a live root process that runs `app_exe`. The test's
/// client is in the host's own process, which on Windows is inside the host's job, and the real
/// check refuses such a client (a real app is another program). The real check of the app is
/// tested apart: `pos_the_client_of_a_real_accept_that_runs_the_app_is_an_app_peer` and the tests
/// of the CLI that run the host as a program of its own.
fn app_identity(
    _peers: &Arc<OsPeerIdentity>,
    _sessions: &Arc<Sessions>,
    app_exe: Option<PathBuf>,
) -> Identity {
    let facts = PeerFacts {
        pid: 4242,
        alive: true,
        start: Some(ProcStart(10)),
        accepted_at: ProcStart(20),
        chain: ChainResult::Root,
        outside_claude: false,
        exe: app_exe.clone(),
    };
    Identity::new(
        Arc::new(FakePeerIdentity::sequence(vec![facts])),
        Arc::new(NoAgents),
        Arc::new(Vec::new),
        app_exe,
    )
}

/// A host that runs `config` over `sessions` on a thread of its own, with the app told by
/// `app_identity`, and the port its hook listener bound.
fn start_host(
    config: HostConfig,
    sessions: &Arc<Sessions>,
) -> (thread::JoinHandle<Result<RunOutcome, HostError>>, u16) {
    let (bound, port) = mpsc::channel();
    let running = Arc::clone(sessions);
    let host = thread::spawn(move || {
        claim_and_serve_over(
            &config,
            &no_other_host(),
            "test-policy",
            &running,
            &|| {
                let listener = H1Listener::bind()?;
                let _ = bound.send(listener.port());
                Ok(listener)
            },
            &app_identity,
        )
    });
    let port = port
        .recv_timeout(WAIT)
        .expect("the host bound its listener");
    (host, port)
}

/// The whole run, ended the one way that may end it while an agent runs (spec 3.1: a host idles
/// out only with no agent, no client and no schedule): the app asks `shutdown` with
/// `end_agents`. A plain `shutdown` is refused while the agent lives. The agent's permission
/// request is held when the host leaves, and the exit answers it `{}` at once, long before its
/// own timeout, and logs why. The app is told by the fake identity (`app_identity`), so the test
/// is the same on every OS; the rest of the run is real.
#[test]
fn pos_shutdown_with_end_agents_releases_holds_and_stops() {
    let temp = TempDir::new().unwrap();
    let mut config = temp_config(&temp);
    // Far above this test: only `shutdown` may end the host.
    config.idle_exit = Duration::from_secs(60);
    config.app_exe = Some(own_exe_realpath().unwrap());
    let endpoint = config.endpoint.clone();
    let paths = config.paths.clone();
    let sessions = Arc::new(Sessions::new());
    sessions.insert(record(1, 0)).unwrap();
    let (host, port) = start_host(config, &sessions);
    // Two permission requests of the same agent: the table keeps one open and refuses the other
    // as a second hold. Two workers take them, so the test cannot know which one is which; the
    // refusal in the log tells it that one of them is parked, without a sleep.
    let started = Instant::now();
    let mut one = Client::connect(port);
    one.send(&Request::hook(port, "PermissionRequest", &token(1)).bytes());
    let mut other = Client::connect(port);
    other.send(&Request::hook(port, "PermissionRequest", &token(1)).bytes());
    wait_until(
        "one of the two requests was refused as a second hold",
        || {
            log_events(&paths)
                .iter()
                .any(|line| line.starts_with("hook_refused status=409 reason=second-hold"))
        },
    );
    let mut app = connect_as_app(&endpoint);

    let refused = app.call(OpName::Shutdown, json!({"end_agents": false}));

    // The agent lives and `end_agents` is off: the host stays, and the hold stays.
    match refused {
        Err(ClientError::Remote(body)) => {
            assert_eq!(body.code, ErrorCode::Conflict);
            assert_eq!(body.reason.as_deref(), Some("not-idle"));
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(!host.is_finished());
    assert!(!log_events(&paths).contains(&released(1, "host-exit")));

    let ended = app.call(OpName::Shutdown, json!({"end_agents": true}));

    assert_eq!(ended.unwrap(), json!({}));
    // Both read `{}` with 200: the refused one at once, the held one only now, from the exit.
    for client in [&mut one, &mut other] {
        let reply = client.read_reply(WAIT);
        assert_eq!(reply.status(), Some(200));
        assert_eq!(reply.body(), EMPTY);
    }
    // Answered by the exit, not by the hold's own timeout (10 minutes) or the idle limit (60 s).
    assert!(started.elapsed() < Duration::from_secs(30));
    let outcome = host.join().unwrap();
    assert!(matches!(outcome, Ok(RunOutcome::Exited)), "{outcome:?}");
    assert!(
        log_events(&paths).contains(&released(1, "host-exit")),
        "{:?}",
        log_events(&paths)
    );
}
