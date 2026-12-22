//! The connection limits of S7 on a real server: a listener on an endpoint in the test's own
//! folder, the host's pipeline and ops, and peers and agents that the test makes up. The clients
//! connect as the CLI, the app and the hooks do.

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::frame::{FrameError, read_frame, write_frame};
use nika_kernel::ids::{AgentId, AgentName, ProjectKey};
use nika_kernel::ops::OpName;
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::{Answer, PROTO, Request};
use nika_platform::channel::{Conn, Endpoint, Listener};
#[cfg(unix)]
use nika_platform::private_fs::ensure_private_dir;
#[cfg(windows)]
use nika_platform::rand::random_bytes;
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;
use serde_json::{Value, from_slice, json, to_vec};

use super::tests::{log_events, temp_paths};
use super::*;
use crate::features::sessions::{AgentLookup, AgentRole, ChainResult, FakePeerIdentity, PeerFacts};
use crate::shared::caller::AcceptedView;
use crate::shared::clock::{Clock, FakeClock};

/// How long a client waits for the host before a test fails instead of hanging.
const WAIT: Duration = Duration::from_secs(10);

/// The desktop app of these tests.
const APP: &str = "/opt/nika/nika-app";

/// The agents of these tests: every id is an agent with a name.
struct Agents;

impl AgentLookup for Agents {
    fn by_token(&self, _: &str) -> Option<AgentId> {
        None
    }

    fn role(&self, _: AgentId) -> Option<AgentRole> {
        Some(AgentRole::Agent)
    }

    fn is_live(&self, _: &AgentId) -> bool {
        true
    }

    fn label(&self, _: AgentId) -> Option<(ProjectKey, AgentName)> {
        let project = ProjectKey::parse("2222222222222222").unwrap();
        Some((project, AgentName::parse("demo").unwrap()))
    }
}

/// A live client that started before it was accepted, whose walk ended at `chain`.
fn facts(chain: ChainResult, exe: Option<&str>) -> PeerFacts {
    PeerFacts {
        pid: 900,
        alive: true,
        start: Some(ProcStart(10)),
        accepted_at: ProcStart(20),
        chain,
        outside_claude: false,
        exe: exe.map(PathBuf::from),
    }
}

/// A process below the agent `n`.
fn agent(n: u8) -> PeerFacts {
    facts(ChainResult::Agent(AgentId::from_bytes([n; 8])), None)
}

fn user() -> PeerFacts {
    facts(ChainResult::Root, None)
}

fn app() -> PeerFacts {
    facts(ChainResult::Root, Some(APP))
}

/// A host serving on an endpoint of its own, and the folder that holds it.
struct Host {
    _tmp: TempDir,
    endpoint: Endpoint,
    /// Whether the client that connects next runs the app: what the host asks at accept.
    app_peer: Arc<AtomicBool>,
    /// How many clients the host has asked that of.
    asked: Arc<AtomicU32>,
}

impl Host {
    /// A host that reads the client of each accept as the next of `facts`.
    fn start(facts: Vec<PeerFacts>, limits: ServerLimits) -> Self {
        Self::clocked(facts, limits, Arc::new(SystemClock))
    }

    /// The same host, counting its rate limit by the time of `clock`.
    fn clocked(facts: Vec<PeerFacts>, limits: ServerLimits, clock: Arc<dyn Clock>) -> Self {
        Self::built(facts, limits, clock, Arc::new(|_| {}))
    }

    /// The same host, telling `refusals` of what it refuses.
    fn logged(facts: Vec<PeerFacts>, limits: ServerLimits, refusals: RefusalSink) -> Self {
        Self::built(facts, limits, Arc::new(SystemClock), refusals)
    }

    fn built(
        facts: Vec<PeerFacts>,
        limits: ServerLimits,
        clock: Arc<dyn Clock>,
        refusals: RefusalSink,
    ) -> Self {
        let tmp = TempDir::new().unwrap();
        let owner = current_owner().unwrap();
        #[cfg(unix)]
        let endpoint = {
            let run = tmp.path().join("run");
            ensure_private_dir(&run, &owner).unwrap();
            let path = run.join("host.sock");
            // Ruling E: a test never listens outside its own folder.
            assert!(path.starts_with(tmp.path()));
            Endpoint::Unix(path)
        };
        #[cfg(windows)]
        let endpoint = Endpoint::Pipe(format!(
            r"\\.\pipe\nika-test-{:016x}",
            u64::from_be_bytes(random_bytes::<8>().unwrap())
        ));
        let identity = Identity::new(
            Arc::new(FakePeerIdentity::sequence(facts)),
            Arc::new(Agents),
            Arc::new(Vec::new),
            Some(PathBuf::from(APP)),
        );
        let app_peer = Arc::new(AtomicBool::new(false));
        let peer_runs_app = Arc::clone(&app_peer);
        let asked = Arc::new(AtomicU32::new(0));
        let count = Arc::clone(&asked);
        let server = assemble(owner, PROTO, identity, clock)
            .limited(limits)
            .app_peers(Arc::new(move |_| {
                // Read first, so that a count the test has seen means the flag was read too.
                let app = peer_runs_app.load(Ordering::SeqCst);
                count.fetch_add(1, Ordering::SeqCst);
                app
            }))
            .refusing_to(refusals);
        let listener = Listener::bind(&endpoint).unwrap();
        thread::spawn(move || server.serve(&listener));
        Self {
            _tmp: tmp,
            endpoint,
            app_peer,
            asked,
        }
    }

    /// Waits until the host has looked at `n` clients in all.
    fn wait_until_asked(&self, n: u32) {
        let deadline = Instant::now() + WAIT;
        while self.asked.load(Ordering::SeqCst) < n {
            assert!(Instant::now() < deadline, "the host never accepted them");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn connect(&self) -> Client {
        let conn = Conn::connect(&self.endpoint).unwrap();
        conn.set_read_timeout(Some(WAIT)).unwrap();
        Client { conn, last_id: 0 }
    }

    /// A connection whose `hello` as `kind` the host takes.
    fn welcomed(&self, kind: &str) -> Client {
        let mut client = self.connect();
        let answer = client.hello(kind);
        assert!(is_ok(&answer), "{answer:?}");
        client
    }
}

struct Client {
    conn: Conn,
    last_id: u32,
}

impl Client {
    fn send(&mut self, op: OpName, args: Value) -> Answer {
        self.last_id += 1;
        let request = Request::new(self.last_id, op.as_str(), args);
        write_frame(&mut self.conn, &to_vec(&request).unwrap()).unwrap();
        from_slice(&read_frame(&mut self.conn).unwrap()).unwrap()
    }

    fn hello(&mut self, kind: &str) -> Answer {
        let args = json!({"proto": PROTO, "client": kind, "version": "1.0.0-dev.1"});
        self.send(OpName::Hello, args)
    }

    /// Whether the host has ended the connection: the next read finds the end of the stream, and
    /// not only a quiet one.
    fn closed(&mut self) -> bool {
        read_frame(&mut self.conn) == Err(FrameError::Closed)
    }
}

fn is_ok(answer: &Answer) -> bool {
    matches!(answer, Answer::Ok { .. })
}

/// The answer to the first request of a connection that the host gives no slot.
fn no_slot(running: u32, max: u32) -> Answer {
    Answer::Err {
        id: 1,
        err: ErrorBody {
            code: ErrorCode::Conflict,
            reason: Some("limit".to_owned()),
            detail: Some(json!({"scope": "connections", "running": running, "max": max})),
        },
    }
}

#[test]
fn pos_s7_the_app_gets_in_while_32_agent_connections_are_tried() {
    // Sixteen agents try two connections each: the first fifteen get theirs.
    let mut peers: Vec<PeerFacts> = (1..=15).flat_map(|n| [agent(n), agent(n)]).collect();
    // The two that get no slot are read at their accept too.
    peers.extend([user(), user(), app()]);
    let host = Host::start(peers, ServerLimits::default());
    let mut served = Vec::new();
    for n in 0..32 {
        let mut client = host.connect();
        let answer = client.hello("cli");
        if n < 30 {
            assert!(is_ok(&answer), "{n}: {answer:?}");
            served.push(client);
        } else {
            assert_eq!(answer, no_slot(30, 30), "{n}");
            assert!(client.closed(), "{n}");
        }
    }

    host.app_peer.store(true, Ordering::SeqCst);
    let mut app = host.welcomed("app");

    assert!(is_ok(&app.send(OpName::Ping, json!({}))));
    assert!(is_ok(&served[0].send(OpName::Status, json!({}))));
}

#[test]
fn pos_s7_the_app_gets_in_while_two_refusals_are_pending() {
    // The 30 that are served and the two that are refused are each read at their accept.
    let mut peers = vec![user(); 32];
    peers.push(app());
    // The clients that get no slot are still waiting when the app comes, however slow the machine.
    let limits = ServerLimits {
        refusal_wait: Duration::from_secs(600),
        ..ServerLimits::default()
    };
    let host = Host::start(peers, limits);
    let _served: Vec<Client> = (0..30).map(|_| host.welcomed("cli")).collect();
    // Two more, which send nothing: telling them holds the last two of the 32 threads.
    let mut waiting = [host.connect(), host.connect()];
    host.wait_until_asked(32);

    host.app_peer.store(true, Ordering::SeqCst);
    let mut app = host.welcomed("app");
    assert!(is_ok(&app.send(OpName::Ping, json!({}))));

    // Both were still waiting while the app got in: each is answered only now.
    for refused in &mut waiting {
        assert_eq!(refused.hello("cli"), no_slot(30, 30));
    }
}

#[test]
fn neg_an_agents_third_connection_is_refused() {
    let host = Host::start(
        vec![agent(1), agent(1), agent(1), agent(2)],
        ServerLimits::default(),
    );
    // An agent's hook counts with it.
    let mut first = host.welcomed("cli");
    let _hook = host.welcomed("hook");

    let mut third = host.connect();
    assert_eq!(third.hello("cli"), no_slot(2, 2));
    assert!(third.closed());

    // Another agent has two of its own, and the connections that were let in go on.
    let _other = host.welcomed("cli");
    assert!(is_ok(&first.send(OpName::Status, json!({}))));
}

#[test]
fn pos_an_agent_may_connect_again_once_one_of_its_connections_closed() {
    // Each retry takes one of these peers and one of the agent's tokens. There are more peers than
    // retries in all of WAIT, and fewer retries a second than tokens come back.
    let host = Host::start(vec![agent(1); 300], ServerLimits::default());
    let first = host.welcomed("cli");
    let _second = host.welcomed("cli");
    drop(first);

    // The host sees the end of the first connection on a thread of its own.
    let deadline = Instant::now() + WAIT;
    loop {
        let answer = host.connect().hello("cli");
        if is_ok(&answer) {
            break;
        }
        assert_eq!(answer, no_slot(2, 2));
        assert!(
            Instant::now() < deadline,
            "the agent's slot never came free"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// Six threads, two of them the app's: four ordinary slots. Nothing is closed for being quiet or
/// slow while a test looks.
fn four_ordinary_slots() -> ServerLimits {
    ServerLimits {
        max_threads: 6,
        idle_close: Duration::from_secs(600),
        refusal_wait: Duration::from_secs(600),
        ..ServerLimits::default()
    }
}

#[test]
fn neg_an_agent_that_never_says_hello_holds_at_most_2_slots() {
    let mut peers = vec![agent(1); 40];
    peers.push(user());
    let host = Host::start(peers, four_ordinary_slots());
    // One agent process opens 40 connections and sends nothing on them.
    let mut silent: Vec<Client> = (0..40).map(|_| host.connect()).collect();

    // The user's CLI still gets in: the agent holds its two, and one thread that refuses it.
    let mut cli = host.welcomed("cli");
    assert!(is_ok(&cli.send(OpName::Status, json!({}))));

    // Everything after the third was closed unread.
    for (n, client) in silent.iter_mut().enumerate().skip(3) {
        assert!(client.closed(), "{n}");
    }
    assert_eq!(silent[2].hello("cli"), no_slot(2, 2));
    assert!(silent[2].closed());
    for client in &mut silent[..2] {
        assert!(is_ok(&client.hello("cli")));
    }
}

#[test]
fn pos_a_peer_outside_every_agent_tree_counts_against_the_ordinary_slots() {
    let host = Host::start(vec![user(); 5], four_ordinary_slots());

    // More than an agent may have, and as many as there are ordinary slots.
    let mut silent: Vec<Client> = (0..4).map(|_| host.connect()).collect();
    let mut over = host.connect();

    assert_eq!(over.hello("cli"), no_slot(4, 4));
    for client in &mut silent {
        assert!(is_ok(&client.hello("cli")));
    }
}

#[test]
fn neg_an_agents_connection_never_takes_one_of_the_apps_slots() {
    let limits = ServerLimits {
        max_threads: 3,
        ..four_ordinary_slots()
    };
    let host = Host::start(vec![agent(1), agent(2)], limits);
    // The agent runs the app's program.
    host.app_peer.store(true, Ordering::SeqCst);

    let mut first = host.welcomed("cli");
    let mut second = host.connect();

    assert_eq!(second.hello("cli"), no_slot(1, 1));
    assert!(is_ok(&first.send(OpName::Status, json!({}))));
}

/// A process whose tree could not be read.
fn unresolved() -> PeerFacts {
    facts(ChainResult::Unresolved, None)
}

#[test]
fn neg_connections_with_an_unresolved_tree_share_one_count_of_2() {
    let mut peers = vec![unresolved(); 40];
    peers.push(user());
    let host = Host::start(peers, four_ordinary_slots());
    let mut silent: Vec<Client> = (0..40).map(|_| host.connect()).collect();
    // All 40 are accepted once the next client has its answer.
    let _cli = host.welcomed("cli");

    // Everything after the third was closed unread, and the third is told why.
    for (n, client) in silent.iter_mut().enumerate().skip(3) {
        assert!(client.closed(), "{n}");
    }
    assert_eq!(silent[2].hello("cli"), no_slot(2, 2));
    assert!(silent[2].closed());
    for client in &mut silent[..2] {
        let answer = client.hello("cli");
        assert!(matches!(answer, Answer::Err { err, .. } if err.code == ErrorCode::Forbidden));
        assert!(client.closed());
    }
}

#[test]
fn pos_a_user_gets_in_while_unresolved_connections_are_held() {
    let mut peers = vec![unresolved(); 40];
    peers.push(user());
    let host = Host::start(peers, four_ordinary_slots());
    let _silent: Vec<Client> = (0..40).map(|_| host.connect()).collect();

    let mut cli = host.welcomed("cli");

    assert!(is_ok(&cli.send(OpName::Status, json!({}))));
}

#[test]
fn neg_a_connection_with_an_unresolved_tree_never_takes_one_of_the_apps_slots() {
    let limits = ServerLimits {
        max_threads: 3,
        ..four_ordinary_slots()
    };
    let host = Host::start(vec![unresolved(), unresolved()], limits);
    // The client runs the app's program.
    host.app_peer.store(true, Ordering::SeqCst);

    let _first = host.connect();
    let mut second = host.connect();

    assert_eq!(second.hello("cli"), no_slot(1, 1));
}

#[test]
fn neg_an_agent_at_a_full_host_has_one_refusing_thread() {
    let mut peers = vec![user(); 4];
    peers.extend([agent(1), agent(1), agent(1), user()]);
    let host = Host::start(peers, four_ordinary_slots());
    let _served: Vec<Client> = (0..4).map(|_| host.welcomed("cli")).collect();
    let mut agents: Vec<Client> = (0..3).map(|_| host.connect()).collect();

    // Another client is still told why it gets no slot: the agent holds one of the two threads
    // that are left.
    assert_eq!(host.connect().hello("cli"), no_slot(4, 4));

    assert!(agents[1].closed());
    assert!(agents[2].closed());
    assert_eq!(agents[0].hello("cli"), no_slot(4, 4));
}

#[test]
fn neg_a_refused_connection_that_dribbles_is_cut() {
    // One ordinary slot, so the second client is refused.
    let limits = ServerLimits {
        max_threads: 3,
        ..ServerLimits::default()
    };
    let host = Host::start(vec![user()], limits);
    let _served = host.welcomed("cli");
    let mut slow = host.connect();
    let pause = Duration::from_millis(500);
    slow.conn.set_read_timeout(Some(pause)).unwrap();
    // The header of a frame of 1000 bytes, then one byte at a time, each well inside the 2 s that
    // the host gives the whole frame.
    slow.conn.write_all(&1000_u32.to_be_bytes()).unwrap();

    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        // A write to a connection the host has closed fails, which the read then tells too.
        let _ = slow.conn.write_all(b" ");
        match read_frame(&mut slow.conn) {
            Err(FrameError::Io(io::ErrorKind::TimedOut)) => {}
            end => break assert!(end.is_err(), "{end:?}"),
        }
        assert!(Instant::now() < deadline, "the host never cut it");
    }
}

fn is_rate_limited(answer: &Answer) -> bool {
    matches!(answer, Answer::Err { err, .. } if err.code == ErrorCode::RateLimited)
}

#[test]
fn neg_the_host_refuses_a_caller_over_its_rate() {
    // The clock stands still, so no token comes back however long the requests take.
    let clock = Arc::new(FakeClock::new());
    let host = Host::clocked(
        vec![user(), agent(1)],
        ServerLimits::default(),
        Arc::clone(&clock) as _,
    );
    // The `hello` is the first of the 100 requests of the burst.
    let mut client = host.welcomed("cli");
    for n in 2..=100 {
        assert!(is_ok(&client.send(OpName::Ping, json!({}))), "{n}");
    }
    let over = client.send(OpName::Ping, json!({}));
    assert!(is_rate_limited(&over), "101: {over:?}");

    // Another caller has a bucket of its own.
    let mut other = host.welcomed("cli");
    assert!(is_ok(&other.send(OpName::Status, json!({}))));

    // The host counts by the clock it was given: one token's time on it lets one request through.
    clock.advance(Duration::from_millis(20));
    assert!(is_ok(&client.send(OpName::Ping, json!({}))));
    assert!(is_rate_limited(&client.send(OpName::Ping, json!({}))));
}

/// A sink that notes each refusal it is told of.
fn recording() -> (Arc<Mutex<Vec<Refused>>>, RefusalSink) {
    let told = Arc::new(Mutex::new(Vec::new()));
    let note = Arc::clone(&told);
    let sink: RefusalSink = Arc::new(move |refused| note.lock().unwrap().push(refused));
    (told, sink)
}

/// The refusals noted so far.
fn told(told: &Mutex<Vec<Refused>>) -> Vec<Refused> {
    told.lock().unwrap().clone()
}

const LIMIT: Refused = Refused::Connection { reason: "limit" };

/// Two connection slots of the host are the app's, so three threads leave one for the rest.
fn one_ordinary_slot() -> ServerLimits {
    ServerLimits {
        max_threads: 3,
        ..ServerLimits::default()
    }
}

#[test]
fn pos_a_real_refusal_writes_a_conn_refused_line() {
    let tmp = TempDir::new().unwrap();
    let paths = temp_paths(&tmp);
    let log = Arc::new(HostLog::open(&paths).unwrap());
    let sink = refusal_log(log, Arc::new(SystemClock));
    let host = Host::logged(vec![user()], one_ordinary_slot(), sink);
    let _served = host.welcomed("cli");

    let mut refused = host.connect();

    assert_eq!(refused.hello("cli"), no_slot(1, 1));
    assert_eq!(
        log_events(&paths),
        ["conn_refused reason=limit suppressed=0"]
    );
}

#[test]
fn pos_a_connection_with_no_slot_or_no_thread_is_refused_for_the_limit() {
    let (noted, sink) = recording();
    let limits = ServerLimits {
        // The two clients that get no slot wait for the third, which gets no thread.
        refusal_wait: Duration::from_secs(600),
        ..one_ordinary_slot()
    };
    let host = Host::logged(vec![user()], limits, sink);
    let _served = host.welcomed("cli");
    let _waiting = [host.connect(), host.connect()];
    host.wait_until_asked(3);

    let mut no_thread = host.connect();

    assert!(no_thread.closed());
    assert_eq!(told(&noted), [LIMIT; 3]);
}

#[test]
fn pos_an_agents_third_connection_is_refused_for_the_limit() {
    let (noted, sink) = recording();
    let host = Host::logged(vec![agent(1); 3], ServerLimits::default(), sink);
    let _first = host.welcomed("cli");
    let _hook = host.welcomed("hook");
    assert_eq!(told(&noted), []);

    let mut third = host.connect();

    assert_eq!(third.hello("cli"), no_slot(2, 2));
    assert_eq!(told(&noted), [LIMIT]);
}

#[test]
fn pos_a_hello_of_another_protocol_is_refused_for_it() {
    let (noted, sink) = recording();
    let host = Host::logged(vec![user()], ServerLimits::default(), sink);
    let mut client = host.connect();

    let args = json!({"proto": [99, 0], "client": "cli", "version": "1.0.0-dev.1"});
    let answer = client.send(OpName::Hello, args);

    assert!(matches!(answer, Answer::Err { .. }), "{answer:?}");
    assert_eq!(told(&noted), [Refused::Connection { reason: "proto" }]);
}

#[test]
fn pos_a_forbidden_op_writes_a_forbidden_line() {
    let tmp = TempDir::new().unwrap();
    let paths = temp_paths(&tmp);
    let log = Arc::new(HostLog::open(&paths).unwrap());
    let host = Host::logged(
        vec![user()],
        ServerLimits::default(),
        refusal_log(log, Arc::new(SystemClock)),
    );
    let mut client = host.welcomed("cli");

    let answer = client.send(OpName::Shutdown, json!({"end_agents": false}));

    assert!(matches!(answer, Answer::Err { err, .. } if err.code == ErrorCode::Forbidden));
    assert_eq!(
        log_events(&paths),
        ["forbidden op=shutdown caller=user suppressed=0"]
    );
}

#[test]
fn pos_a_hello_that_is_forbidden_names_no_caller() {
    let (noted, sink) = recording();
    let dead = PeerFacts {
        alive: false,
        start: None,
        chain: ChainResult::Unresolved,
        ..user()
    };
    let host = Host::logged(vec![dead], ServerLimits::default(), sink);

    let answer = host.connect().hello("cli");

    assert!(matches!(answer, Answer::Err { err, .. } if err.code == ErrorCode::Forbidden));
    assert_eq!(
        told(&noted),
        [Refused::Forbidden {
            op: OpName::Hello,
            caller: "none"
        }]
    );
}

/// The app check over what the OS says of a client a real listener accepted: this process.
#[test]
fn pos_the_client_of_a_real_accept_that_runs_the_app_is_an_app_peer() {
    #[cfg(unix)]
    let tmp = TempDir::new().unwrap();
    #[cfg(unix)]
    let endpoint = {
        let run = tmp.path().join("run");
        ensure_private_dir(&run, &current_owner().unwrap()).unwrap();
        Endpoint::Unix(run.join("host.sock"))
    };
    #[cfg(windows)]
    let endpoint = Endpoint::Pipe(format!(
        r"\\.\pipe\nika-test-{:016x}",
        u64::from_be_bytes(random_bytes::<8>().unwrap())
    ));
    let listener = Listener::bind(&endpoint).unwrap();
    let _client = Conn::connect(&endpoint).unwrap();
    let accepted = listener.accept().unwrap();
    let view = AcceptedView {
        pid: accepted.peer.pid,
        at: accepted.at,
        start: accepted.pin.start(),
        exe: accepted.pin.verified_program(accepted.at),
    };

    // No host job: the test process is in the host's job when another test of this binary made it.
    let read = OsPeerIdentity::default().facts(&view, &[]);

    let app = nika_platform::procinfo::own_exe_realpath().unwrap();
    assert!(app_peers(Some(app))(&read), "{read:?}");
    assert!(!app_peers(Some(PathBuf::from(APP)))(&read));
}

#[test]
fn neg_requests_that_are_served_or_refused_for_another_reason_are_not_logged() {
    let (noted, sink) = recording();
    let host = Host::logged(vec![user()], ServerLimits::default(), sink);
    let mut client = host.welcomed("cli");
    assert!(is_ok(&client.send(OpName::Ping, json!({}))));
    assert!(is_ok(&client.send(OpName::Status, json!({}))));

    // Arguments of the wrong shape are `invalid`, not `forbidden`.
    let answer = client.send(OpName::Ping, json!({"extra": 1}));

    assert!(matches!(answer, Answer::Err { err, .. } if err.code == ErrorCode::Invalid));
    assert_eq!(told(&noted), []);
}
