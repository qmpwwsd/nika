//! The terminals of real agents: what an agent of the running host prints is on its screen, and
//! its viewers end with it. The agents are `fake-claude`, which must be built beside this test
//! program's folder (`cargo build -p nika-cli --features test-fakes --bin fake-claude`). The
//! cases of a program of the test itself use a start road of their own, in `road`.

mod activity;
mod control_attach;
mod control_keys;
mod control_limits;
mod control_pump;
mod control_view;
mod needs_you;
mod own_exe;
mod road;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Once};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::error::ErrorCode;
use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use nika_platform::channel::Endpoint;
use nika_platform::paths::real_path;
use nika_platform::testing::TempDir;
use nika_platform::trust::{Untrusted, trusted_chain};
use nika_platform::user::current_owner;
use nika_screen::Term;
use nika_screen::screen::Size;
use serde_json::{Value, json};

use super::index_tests::{Host, Wire, app_facts};
use crate::features::sessions::{
    EndReason, FakeScreen, Next, PeerFacts, Screens, TermIoError, TermSize, Terminal, View, Viewer,
    VtScreens, screen_contract,
};

/// The longest a test waits for something that must happen.
const WAIT: Duration = Duration::from_secs(5);

/// Types `bytes` as a person in a view of the terminal does.
fn type_as_person(terminal: &Terminal, bytes: &[u8]) -> Result<(), TermIoError> {
    terminal.person_typed(bytes)
}

/// The file name of a program.
fn program_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// The `fake-claude` cargo built.
fn built_fake_claude() -> PathBuf {
    let own = std::env::current_exe().unwrap();
    // Cargo puts a binary some folders above a test program.
    own.ancestors()
        .skip(2)
        .map(|folder| folder.join(program_name("fake-claude")))
        .find(|built| built.is_file())
        .expect("build it first: cargo build -p nika-cli --features test-fakes --bin fake-claude")
}

/// Puts `program` at `here`. On Unix it is a hard link where one can be made, so no file is
/// written that a program is then run from. On Windows it is a copy: a link keeps the access
/// rights of the original.
fn place(program: &Path, here: &Path) {
    let _ = fs::remove_file(here);
    if cfg!(windows) || fs::hard_link(program, here).is_err() {
        fs::copy(program, here).unwrap();
    }
}

/// Puts the built `fake-claude` beside this test program, where the host looks for it.
fn fake_claude_beside() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let own = std::env::current_exe().unwrap();
        let here = own.parent().unwrap().join(program_name("fake-claude"));
        place(&built_fake_claude(), &here);
    });
}

/// A folder `folder` with a program for the host to take for its own, and `fake-claude` beside
/// it. Gives the real path of the host's program, checked to pass the folder-chain check (S12),
/// so that a refusal names the folder.
fn programs_in(folder: &Path) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    let built = built_fake_claude();
    place(&built, &folder.join(program_name("fake-claude")));
    let own = folder.join(program_name("nika"));
    place(&built, &own);
    let own = real_path(&own).unwrap();
    trusted_chain(&own, &current_owner().unwrap()).expect("the placed program is trusted");
    own
}

/// The folder a test's host is made in: the first of the system temp folder and the folder of
/// this test program whose chain of folders the current user alone controls (S12), because what
/// an agent is handed must pass that check and it refuses a world-writable `/tmp`. When neither
/// does, the test fails and names each candidate and the folder that was refused.
fn trusted_parent() -> PathBuf {
    let owner = current_owner().unwrap();
    let own = std::env::current_exe().unwrap();
    let mut refused = Vec::new();
    for candidate in [std::env::temp_dir(), own.parent().unwrap().to_path_buf()] {
        match trusted_chain(&candidate, &owner) {
            Ok(()) => return candidate,
            Err(Untrusted::Folder(folder)) => refused.push(format!(
                "{} (refused at {})",
                candidate.display(),
                folder.display()
            )),
        }
    }
    panic!(
        "no folder to make the test's host in is trusted: {}",
        refused.join("; ")
    );
}

/// A running host whose agents are ended when the test leaves, also when an assertion fails.
struct Agents {
    host: Option<Host>,
    app: Option<Wire>,
    /// Holds the socket: the trusted folder may lie too deep for one.
    socket: TempDir,
}

impl Agents {
    fn start() -> Self {
        // On Windows the target folder of a CI machine is on a drive where every signed-in user
        // may delete, which the check rightly refuses: the host gets programs of its own.
        Self::start_with(|temp| cfg!(windows).then(|| programs_in(&temp.join("b"))))
    }

    /// A host that takes for its own the program `own_exe` gives for the host's temp folder, or
    /// the running one.
    fn start_with(own_exe: impl FnOnce(&Path) -> Option<PathBuf>) -> Self {
        Self::start_over(vec![app_facts()], own_exe)
    }

    /// [`start`](Self::start) for a host whose first `apps` connections are the app's.
    fn start_for(apps: usize) -> Self {
        Self::start_as(std::iter::repeat_with(app_facts).take(apps).collect())
    }

    /// [`start`](Self::start) for a host whose connections read as `clients`, in order.
    fn start_as(clients: Vec<PeerFacts>) -> Self {
        Self::start_over(clients, |temp| {
            cfg!(windows).then(|| programs_in(&temp.join("b")))
        })
    }

    fn start_over(clients: Vec<PeerFacts>, own_exe: impl FnOnce(&Path) -> Option<PathBuf>) -> Self {
        fake_claude_beside();
        let temp = TempDir::new_in(&trusted_parent()).unwrap();
        let own_exe = own_exe(temp.path());
        let socket = TempDir::new().unwrap();
        let host = Host::start_over(
            nika_claude::testing::ClaudeFixture::new(),
            temp,
            clients,
            |config| {
                if cfg!(unix) {
                    config.endpoint = Endpoint::Unix(socket.path().join("host.sock"));
                }
                config.own_exe = own_exe;
            },
        );
        let app = host.app();
        Self {
            host: Some(host),
            app: Some(app),
            socket,
        }
    }

    fn host(&self) -> &Host {
        self.host.as_ref().unwrap()
    }

    /// What the host answers to the start of an agent with `brief`.
    fn ask_spawn(&mut self, brief: &str) -> Result<Value, ErrorCode> {
        self.ask_spawn_as("worker", brief)
    }

    /// [`ask_spawn`](Self::ask_spawn) of an agent called `name`.
    fn ask_spawn_as(&mut self, name: &str, brief: &str) -> Result<Value, ErrorCode> {
        let project = self.host().project.clone();
        self.app.as_mut().unwrap().call(
            OpName::AgentSpawn,
            json!({"project": project, "name": name, "model": "claude-haiku-5-5",
                   "brief": brief}),
        )
    }

    /// Starts an agent with `brief` and gives its id and terminal.
    fn spawn(&mut self, brief: &str) -> (AgentId, Arc<Terminal>) {
        let data = self.ask_spawn(brief).unwrap();
        let id = AgentId::parse(data["id"].as_str().unwrap()).unwrap();
        let terminal = self.host().sessions.terminal(&id).expect("a terminal");
        (id, terminal)
    }
}

impl Drop for Agents {
    fn drop(&mut self) {
        if let (Some(host), Some(app)) = (self.host.take(), self.app.take()) {
            host.stop(app);
        }
    }
}

/// Feeds what `viewer` gets into `term` until `done` holds, the viewer ends or `WAIT` passes.
/// Gives how it ended, if it did.
fn watch_until(
    viewer: &Viewer,
    term: &mut Term,
    done: impl Fn(&Term) -> bool,
) -> (bool, Option<EndReason>) {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        match viewer.next(Duration::from_millis(100)) {
            Next::Repaint { size, bytes } => {
                term.resize(Size::new(size.cols(), size.rows()).unwrap());
                term.feed(&bytes);
            }
            Next::Out(bytes) => term.feed(&bytes),
            Next::Idle => {}
            Next::End(reason) => return (done(term), Some(reason)),
        }
        if done(term) {
            return (true, None);
        }
    }
    (false, None)
}

/// Whether a row of `term` holds `text`.
fn shows(term: &Term, text: &str) -> bool {
    term.screen().texts().iter().any(|row| row.contains(text))
}

fn attach(terminal: &Arc<Terminal>) -> Viewer {
    terminal.watch(View::Attach, TermSize::DEFAULT).unwrap()
}

/// Waits until `done` holds, for `within` at most.
fn wait_for(within: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + within;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn pos_an_agents_output_is_on_its_screen() {
    let mut agents = Agents::start();
    let (_, terminal) = agents.spawn("fake tui now");
    let viewer = attach(&terminal);
    let mut term = Term::new(Size::DEFAULT);

    let (drawn, _) = watch_until(&viewer, &mut term, |term| {
        term.screen().alt && shows(term, "accept edits on")
    });

    assert!(drawn, "rows: {:?}", term.screen().texts());
}

#[test]
fn pos_a_trust_dialog_before_any_hook_is_seen() {
    let mut agents = Agents::start();
    let (_, terminal) = agents.spawn("fake trust-first now");
    let needs = |wanted| {
        wait_for(WAIT, || {
            terminal
                .last()
                .is_some_and(|reading| reading.asks() == wanted)
        })
    };

    assert!(needs(true), "the dialog was not seen");
    type_as_person(&terminal, b"\r").unwrap();
    assert!(needs(false), "the dialog stayed");
}

#[test]
fn pos_viewers_end_with_the_agent() {
    let mut agents = Agents::start();
    let (id, terminal) = agents.spawn("fake tui now");
    let viewer = attach(&terminal);
    let mut term = Term::new(Size::DEFAULT);
    let (drawn, _) = watch_until(&viewer, &mut term, |term| shows(term, "accept edits on"));
    assert!(drawn);
    type_as_person(&terminal, b"canary-line-7319\r").unwrap();
    let (echoed, _) = watch_until(&viewer, &mut term, |term| {
        shows(term, "you typed: canary-line-7319")
    });
    assert!(echoed, "rows: {:?}", term.screen().texts());

    type_as_person(&terminal, b"/exit\r").unwrap();
    let (_, end) = watch_until(&viewer, &mut term, |_| false);

    assert_eq!(end, Some(EndReason::Exited));
    let sessions = &agents.host().sessions;
    assert!(wait_for(WAIT, || sessions.terminal(&id).is_none()));
    // Nothing of the agent's screen, of what was typed, or of a path is in the host's log.
    let log = fs::read_to_string(agents.host().temp.path().join("s/logs/host.log")).unwrap();
    assert!(log.contains("agent_started"), "{log}");
    let demo = agents.host().temp.path().to_string_lossy().into_owned();
    let socket = agents.socket.path().to_string_lossy().into_owned();
    let paths = [demo.as_str(), socket.as_str()];
    for hidden in ["canary-line", "accept edits", "you typed"]
        .into_iter()
        .chain(paths)
    {
        assert!(!log.contains(hidden), "the log holds {hidden:?}");
    }
}

#[test]
fn neg_a_program_that_ends_while_a_write_waits_is_ended_at_once() {
    let mut agents = Agents::start();
    let started = Instant::now();
    let (id, terminal) = agents.spawn("fake exit-after 3000 ms");
    let viewer = attach(&terminal);
    let mut line = vec![b'x'; 63];
    line.push(b'\r');
    let typed = line.repeat(200 * 1024 / line.len());
    type_as_person(&terminal, &typed).unwrap();
    thread::sleep(Duration::from_millis(500));
    // ConPTY may take input that nobody reads, so only Unix can say that a write waits.
    #[cfg(unix)]
    assert!(terminal.unwritten() > 0, "no write waits");

    let program_end = started + Duration::from_secs(3);
    let sessions = Arc::clone(&agents.host().sessions);
    let left = (program_end + Duration::from_secs(2)).saturating_duration_since(Instant::now());
    assert!(wait_for(left, || !sessions.is_live(&id)), "not ended");
    let mut term = Term::new(Size::DEFAULT);
    let (_, end) = watch_until(&viewer, &mut term, |_| false);
    assert_eq!(end, Some(EndReason::Exited));
    // Nobody but this test holds the terminal, and nobody its screen: the four threads are gone.
    drop(viewer);
    assert!(wait_for(WAIT, || Arc::strong_count(&terminal) == 1));
    assert!(wait_for(WAIT, || terminal.threads_left() == 0));
}

#[test]
fn pos_the_fake_and_the_real_screen_pass_one_contract() {
    screen_contract(&|| Box::new(FakeScreen::default()));
    screen_contract(&|| VtScreens.open());
}
