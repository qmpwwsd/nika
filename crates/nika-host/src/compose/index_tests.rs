//! The session list over the local channel, in a running host whose clients are told apart by a
//! fake identity. Claude's folder is a synthetic one and every other folder is the host's own temp
//! folder, so no test reads the real ones. Also the ticker, over a fake of Claude's files.
//!
//! Over 400 lines: the cases of the list on the wire, which share the host and its client.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use nika_claude::dirs::ClaudeDir;
use nika_claude::testing::{ClaudeFixture, S1, S2, S3};
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::frame::{read_frame, write_frame};
use nika_kernel::ids::{AgentToken, ProjectKey, SessionId};
use nika_kernel::ops::OpName;
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::{Answer, ClientKind, Event, HelloArgs, PROTO, Request, Topic};
use nika_kernel::view::{SessionRow, Snapshot};
use nika_platform::backup::iso_stamp;
use nika_platform::channel::{Conn, Endpoint};
use nika_platform::paths::{Paths, project_key_for, real_path};
use nika_platform::procinfo::own_exe_realpath;
use nika_platform::testing::TempDir;
use serde_json::{Value, from_slice, from_value, json, to_value, to_vec};

use super::hooks::tests::{agent, record};
use super::index::{attempt, claude_folder, start_ticker};
use super::tests::{no_other_host, temp_config};
use super::*;
use crate::features::host::fake_views;
use crate::features::sessions::{AgentRecord, FakePeerIdentity, Identity, PeerFacts};

/// A fourth synthetic session, beside the three of the fixtures.
const S4: &str = "44444444-4444-4444-8444-444444444444";

/// How long a test waits for something that must happen.
const WAIT: Duration = Duration::from_secs(5);
/// How long a test waits for a pushed list: the read of Claude's files is used again for 3 s and
/// the ticker comes once a second.
pub(super) const EVENT_WAIT: Duration = Duration::from_secs(6);
/// How long a test listens to show that no list is pushed.
const QUIET: Duration = Duration::from_secs(3);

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

pub(super) fn app_facts() -> PeerFacts {
    facts(ChainResult::Root, Some(own_exe_realpath().unwrap()))
}

pub(super) fn user_facts() -> PeerFacts {
    facts(ChainResult::Root, None)
}

pub(super) fn agent_facts() -> PeerFacts {
    facts(ChainResult::Agent(agent(1)), None)
}

/// A connection that reads its own frames, as the answers and the events share the stream.
pub(super) struct Wire {
    pub(super) conn: Conn,
    id: u32,
    /// The events read while an answer was awaited.
    events: VecDeque<Event>,
}

impl Wire {
    /// A connection that has said hello as `client`; every client but the app shows the token of
    /// agent 1 when `token` says so.
    pub(super) fn open(endpoint: &Endpoint, client: ClientKind, token: bool) -> Self {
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
        let mut wire = Self {
            conn,
            id: 0,
            events: VecDeque::new(),
        };
        let hello = HelloArgs {
            proto: PROTO,
            client,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            agent_token: token.then(|| AgentToken::from_bytes([1; 32])),
        };
        wire.call(OpName::Hello, to_value(hello).unwrap()).unwrap();
        wire
    }

    /// The next frame, `None` when none comes `within` that time.
    fn frame(&mut self, within: Duration) -> Option<Value> {
        let _ = self.conn.set_read_timeout(Some(within)); // macOS refuses it after a close
        let bytes = read_frame(&mut self.conn).ok()?;
        Some(from_slice(&bytes).unwrap())
    }

    /// Sends a request and gives its answer's data, or the code of its error.
    pub(super) fn call(&mut self, op: OpName, args: Value) -> Result<Value, ErrorCode> {
        self.answer(op, args).map_err(|error| error.code)
    }

    /// Sends a request and gives its answer, keeping the events that come before it.
    pub(super) fn answer(&mut self, op: OpName, args: Value) -> Result<Value, ErrorBody> {
        self.id += 1;
        let body = to_vec(&Request::new(self.id, op.as_str(), args)).unwrap();
        write_frame(&mut self.conn, &body).unwrap();
        loop {
            let frame = self.frame(WAIT).expect("no answer");
            if frame.get("ev").is_some() {
                self.events.push_back(from_value(frame).unwrap());
                continue;
            }
            return match from_value::<Answer>(frame).unwrap() {
                Answer::Ok { id, data } => {
                    assert_eq!(id, self.id);
                    Ok(data)
                }
                Answer::Err { err, .. } => Err(err),
            };
        }
    }

    /// The next event, `None` when none comes `within` that time.
    pub(super) fn event(&mut self, within: Duration) -> Option<Event> {
        let waiting = self.events.pop_front();
        waiting.or_else(|| Some(from_value(self.frame(within)?).unwrap()))
    }

    pub(super) fn subscribe(&mut self) {
        let answer = self.call(OpName::Subscribe, json!({"topics": ["agents"]}));
        assert_eq!(answer, Ok(json!({"topics": ["agents"]})));
    }
}

/// A running host with the project `demo`, over a Claude folder of its own.
pub(super) struct Host {
    pub(super) temp: TempDir,
    pub(super) claude: ClaudeFixture,
    pub(super) endpoint: Endpoint,
    pub(super) sessions: Arc<Sessions>,
    pub(super) project: ProjectKey,
    running: thread::JoinHandle<Result<RunOutcome, HostError>>,
}

impl Host {
    /// A host whose connections read as `clients`, one each, in the order they are made.
    fn start(clients: Vec<PeerFacts>) -> Self {
        let temp = TempDir::new().unwrap();
        Self::start_over(ClaudeFixture::new(), temp, clients, |_| {})
    }

    /// `set` changes the config a case needs otherwise, last of all.
    pub(super) fn start_over(
        claude: ClaudeFixture,
        temp: TempDir,
        clients: Vec<PeerFacts>,
        set: impl FnOnce(&mut HostConfig),
    ) -> Self {
        let demo = demo(&temp);
        let project = project_key_for(&demo).unwrap();
        let mut config = temp_config(&temp);
        config.idle_exit = Duration::from_secs(60);
        config.app_exe = Some(own_exe_realpath().unwrap());
        config.claude_dir = Some(claude.root().to_path_buf());
        config.seed_projects = vec![(project.clone(), demo)];
        set(&mut config);
        let endpoint = config.endpoint.clone();
        let sessions = Arc::new(Sessions::new());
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
            claude,
            endpoint,
            sessions,
            project,
            running,
        }
    }

    pub(super) fn app(&self) -> Wire {
        Wire::open(&self.endpoint, ClientKind::App, false)
    }

    /// Puts agent `n` of the demo project, which runs `session`, into the host's table.
    pub(super) fn run_agent(&self, n: u8, session: &str) {
        let agent = AgentRecord {
            project: self.project.clone(),
            session: SessionId::parse(session).unwrap(),
            ..record(n, now_ms())
        };
        self.sessions.insert(agent).unwrap();
    }

    /// A transcript of `session` in the demo project, with one message of the user.
    fn transcript(&self, session: &str) {
        transcript(&self.claude, &self.temp, session);
    }

    pub(super) fn stop(self, mut app: Wire) {
        let ended = app.call(OpName::Shutdown, json!({"end_agents": true}));
        assert_eq!(ended, Ok(json!({})));
        let outcome = self.running.join().unwrap();
        assert!(matches!(outcome, Ok(RunOutcome::Exited)), "{outcome:?}");
    }
}

fn now_ms() -> u64 {
    SystemClock.unix_ms()
}

/// The folder `demo` of `temp`, made if it is not there.
pub(super) fn demo(temp: &TempDir) -> PathBuf {
    let folder = temp.path().join("demo");
    fs::create_dir_all(&folder).unwrap();
    real_path(&folder).unwrap()
}

fn transcript(claude: &ClaudeFixture, temp: &TempDir, session: &str) {
    let line = json!({
        "type": "user",
        "cwd": demo(temp),
        "timestamp": iso_stamp(now_ms()),
        "message": {"role": "user", "content": "hello"},
    });
    let _ = claude.transcript("demo", session, &[line]);
}

fn rows(data: &Value) -> Vec<SessionRow> {
    let snapshot: Snapshot = from_value(data.clone()).unwrap();
    let groups = snapshot.groups.into_iter();
    groups.flat_map(|group| group.sessions).collect()
}

fn row(data: &Value, session: &str) -> Option<SessionRow> {
    let session = SessionId::parse(session).unwrap();
    rows(data).into_iter().find(|row| row.session == session)
}

#[test]
fn pos_the_app_lists_owned_and_outside_sessions() {
    let host = Host::start(vec![app_facts()]);
    host.transcript(S1);
    host.transcript(S2);
    host.run_agent(1, S1);
    let mut app = host.app();

    let data = app.call(OpName::SnapshotGet, json!({})).unwrap();

    assert!(row(&data, S1).unwrap().agent.is_some());
    assert!(row(&data, S2).unwrap().agent.is_none());
    let snapshot: Snapshot = from_value(data).unwrap();
    assert!(snapshot.transcripts_readable);
    host.stop(app);
}

#[test]
fn pos_a_new_session_arrives_as_an_agents_event() {
    let host = Host::start(vec![app_facts()]);
    host.transcript(S1);
    let mut app = host.app();
    let now = app.call(OpName::SnapshotGet, json!({})).unwrap();

    app.subscribe();
    let first = app.event(EVENT_WAIT).unwrap();
    assert_eq!((first.ev.as_str(), first.seq), (Topic::Agents.name(), 1));
    assert_eq!(first.data, now);

    host.transcript(S3);
    let next = app.event(EVENT_WAIT).unwrap();
    assert_eq!(next.seq, 2);
    assert!(row(&next.data, S3).is_some());
    host.stop(app);
}

#[test]
fn pos_a_later_subscriber_gets_the_list_although_nothing_changed() {
    let host = Host::start(vec![app_facts(), app_facts()]);
    host.transcript(S1);
    let mut first = host.app();
    first.subscribe();
    let seen = first.event(EVENT_WAIT).unwrap();

    let mut later = host.app();
    later.subscribe();
    let event = later.event(EVENT_WAIT).unwrap();

    assert_eq!((event.seq, event.data), (1, seen.data));
    host.stop(first);
}

#[test]
fn neg_an_unchanged_list_is_not_pushed_again() {
    let host = Host::start(vec![app_facts()]);
    host.transcript(S1);
    host.run_agent(1, S2);
    let mut app = host.app();
    app.subscribe();
    app.event(EVENT_WAIT).unwrap();

    // Several ticks, and past the time one read of Claude's files is used again.
    assert_eq!(app.event(EVENT_WAIT), None);
    host.stop(app);
}

#[test]
fn neg_after_unsubscribe_no_event_comes() {
    let host = Host::start(vec![app_facts()]);
    host.transcript(S1);
    let mut app = host.app();
    app.subscribe();
    app.event(EVENT_WAIT).unwrap();
    host.run_agent(2, S2);
    assert!(app.event(EVENT_WAIT).is_some(), "no event while subscribed");

    assert_eq!(app.call(OpName::Unsubscribe, json!({})), Ok(json!({})));
    host.run_agent(3, S3);

    // One event may have been on its way (Ruling T9-b). Whether it came or not, a change made
    // after that wait is pushed to no one.
    let _ = app.event(QUIET);
    host.run_agent(4, S4);
    assert_eq!(app.event(QUIET), None);
    assert_eq!(app.call(OpName::Ping, json!({})), Ok(json!({})));
    host.stop(app);
}

#[test]
fn neg_no_agent_hook_or_command_line_gets_the_snapshot() {
    let host = Host::start(vec![
        app_facts(),
        user_facts(),
        agent_facts(),
        agent_facts(),
    ]);
    host.run_agent(1, S1);
    let app = host.app();
    let user = Wire::open(&host.endpoint, ClientKind::Cli, false);
    let agent = Wire::open(&host.endpoint, ClientKind::Cli, true);
    let hook = Wire::open(&host.endpoint, ClientKind::Hook, true);

    for (who, mut wire) in [("user", user), ("agent", agent), ("hook", hook)] {
        for (op, args) in [
            (OpName::SnapshotGet, json!({})),
            (OpName::Subscribe, json!({"topics": ["agents"]})),
            (OpName::Unsubscribe, json!({})),
        ] {
            let answer = wire.call(op, args);
            assert_eq!(answer, Err(ErrorCode::Forbidden), "{who} {op:?}");
        }
    }
    host.stop(app);
}

/// Every file and folder below `root`, with its size and the time it was last written.
fn listing(root: &Path) -> BTreeMap<OsString, (u64, SystemTime)> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                folders.push(path.clone());
            }
            let seen = (meta.len(), meta.modified().unwrap());
            found.insert(path.into_os_string(), seen);
        }
    }
    found
}

#[test]
fn neg_the_host_writes_nothing_into_claudes_folder() {
    let claude = ClaudeFixture::new();
    let temp = TempDir::new().unwrap();
    transcript(&claude, &temp, S1);
    claude.registry(
        4242,
        &json!({"pid": 4242, "sessionId": S1, "cwd": demo(&temp)}),
    );
    let root = claude.root().to_path_buf();
    let before = listing(&root);

    let host = Host::start_over(claude, temp, vec![app_facts()], |_| {});
    let mut app = host.app();
    let data = app.call(OpName::SnapshotGet, json!({})).unwrap();
    assert!(row(&data, S1).is_some(), "the folder was not read");
    app.subscribe();
    app.event(EVENT_WAIT).unwrap();
    assert_eq!(listing(&root), before);
    host.stop(app);
}

#[test]
fn pos_a_given_claude_folder_is_the_one_read() {
    let given = Path::new("/work/claude");
    let env = |_: &str| Some(OsString::from("/work/elsewhere"));

    let folder = claude_folder(Some(given), &env).unwrap();

    assert_eq!(folder, ClaudeDir::at(given.to_path_buf()));
}

#[test]
fn neg_without_a_home_there_is_no_claude_folder() {
    assert_eq!(claude_folder(None, &|_| None), None);
}

#[test]
fn neg_a_tick_that_panics_does_not_end_the_ticker() {
    let views = fake_views();
    views.source.panics.store(true, Ordering::SeqCst);
    let mailbox = views.bus.mailbox();
    mailbox.subscribe(&[Topic::Agents]);

    let (_temp, paths, log) = own_log();

    start_ticker(Arc::clone(&views.service), Arc::clone(&views.bus), log).unwrap();

    let (send, receive) = mpsc::channel();
    let taking = Arc::clone(&mailbox);
    thread::spawn(move || send.send(taking.next()));
    let events = receive.recv_timeout(EVENT_WAIT).unwrap().unwrap();
    assert_eq!(events[0].ev, Topic::Agents.name());
    assert!(views.source.reads.load(Ordering::SeqCst) >= 2);
    assert_eq!(logged(&paths), ["agents_tick_failed"]);
    mailbox.unsubscribe();
}

/// A log in a temp folder of its own.
fn own_log() -> (TempDir, Paths, Arc<HostLog>) {
    let temp = TempDir::new().unwrap();
    let paths = temp_config(&temp).paths;
    let log = Arc::new(HostLog::open(&paths).unwrap());
    (temp, paths, log)
}

/// The lines of the log, each without its time.
fn logged(paths: &Paths) -> Vec<String> {
    let text = fs::read_to_string(paths.state.join("logs").join("host.log")).unwrap();
    let lines = text.lines().map(|line| line.split_once(' ').unwrap().1);
    lines.map(str::to_owned).collect()
}

#[test]
fn neg_ticks_that_panic_in_a_row_are_logged_once() {
    let views = fake_views();
    let mailbox = views.bus.mailbox();
    mailbox.subscribe(&[Topic::Agents]);
    let (_temp, paths, log) = own_log();
    let mut failing = false;

    for _ in 0..2 {
        views.source.panics.store(true, Ordering::SeqCst);
        attempt(|| views.service.tick(), &mut failing, &log);
    }

    // Both ticks reached the source, so both panicked.
    assert_eq!(views.source.reads.load(Ordering::SeqCst), 2);
    // The whole line: nothing of the panic's text is in it.
    assert_eq!(logged(&paths), ["agents_tick_failed"]);
}

#[test]
fn pos_a_tick_that_works_lets_the_next_failure_be_logged_again() {
    let views = fake_views();
    let mailbox = views.bus.mailbox();
    let (_temp, paths, log) = own_log();
    let mut failing = false;
    let mut tick = || attempt(|| views.service.tick(), &mut failing, &log);
    let fail = || views.source.panics.store(true, Ordering::SeqCst);

    mailbox.subscribe(&[Topic::Agents]);
    fail();
    tick();
    // Nobody listens: the tick reads nothing and works, and no read is kept for the next one.
    mailbox.unsubscribe();
    tick();
    mailbox.subscribe(&[Topic::Agents]);
    fail();
    tick();

    assert_eq!(views.source.reads.load(Ordering::SeqCst), 2);
    assert_eq!(logged(&paths), ["agents_tick_failed", "agents_tick_failed"]);
}

#[test]
fn neg_a_ticker_nobody_listens_to_reads_nothing() {
    let views = fake_views();

    let (_temp, _paths, log) = own_log();

    start_ticker(Arc::clone(&views.service), Arc::clone(&views.bus), log).unwrap();
    // Longer than the time between two ticks.
    thread::sleep(Duration::from_millis(1_500));

    assert_eq!(views.source.reads.load(Ordering::SeqCst), 0);
}
