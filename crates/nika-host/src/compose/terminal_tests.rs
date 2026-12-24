//! The terminals of real agents: what an agent of the running host prints is on its screen, and
//! its viewers end with it. The agents are `fake-claude`, which must be built beside this test
//! program's folder (`cargo build -p nika-cli --features test-fakes --bin fake-claude`). The
//! cases of a program of the test itself use a start road of their own, in `road`.

mod needs_you;
mod road;

use std::fs;
use std::sync::{Arc, Once};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use nika_platform::testing::TempDir;
use nika_screen::Term;
use nika_screen::screen::Size;
use serde_json::json;

use super::index_tests::{Host, Wire, app_facts};
use crate::features::sessions::{
    EndReason, FakeScreen, Next, Screens, TermSize, Terminal, View, Viewer, VtScreens,
    screen_contract,
};

/// The longest a test waits for something that must happen.
const WAIT: Duration = Duration::from_secs(5);

/// Puts the built `fake-claude` beside this test program, where the host looks for it.
fn fake_claude_beside() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let own = std::env::current_exe().unwrap();
        let beside = own.parent().unwrap();
        let name = format!("fake-claude{}", std::env::consts::EXE_SUFFIX);
        // Cargo puts a binary some folders above a test program.
        let built = beside
            .ancestors()
            .skip(1)
            .map(|folder| folder.join(&name))
            .find(|built| built.is_file())
            .expect(
                "build it first: cargo build -p nika-cli --features test-fakes --bin fake-claude",
            );
        // A hard link, so no file is written that a program is then run from.
        let here = beside.join(&name);
        let _ = fs::remove_file(&here);
        if fs::hard_link(&built, &here).is_err() {
            fs::copy(&built, &here).unwrap();
        }
    });
}

/// A running host whose agents are ended when the test leaves, also when an assertion fails.
struct Agents {
    host: Option<Host>,
    app: Option<Wire>,
}

impl Agents {
    fn start() -> Self {
        fake_claude_beside();
        let host = Host::start_over(
            nika_claude::testing::ClaudeFixture::new(),
            TempDir::new().unwrap(),
            vec![app_facts()],
        );
        let app = host.app();
        Self {
            host: Some(host),
            app: Some(app),
        }
    }

    fn host(&self) -> &Host {
        self.host.as_ref().unwrap()
    }

    /// Starts an agent with `brief` and gives its id and terminal.
    fn spawn(&mut self, brief: &str) -> (AgentId, Arc<Terminal>) {
        let project = self.host().project.clone();
        let data = self
            .app
            .as_mut()
            .unwrap()
            .call(
                OpName::AgentSpawn,
                json!({"project": project, "name": "worker", "model": "claude-haiku-5-5",
                       "brief": brief}),
            )
            .unwrap();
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
                .last_facts()
                .is_some_and(|facts| facts.needs_you == wanted)
        })
    };

    assert!(needs(true), "the dialog was not seen");
    terminal.type_raw(b"\r").unwrap();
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
    terminal.type_raw(b"canary-line-7319\r").unwrap();
    let (echoed, _) = watch_until(&viewer, &mut term, |term| {
        shows(term, "you typed: canary-line-7319")
    });
    assert!(echoed, "rows: {:?}", term.screen().texts());

    terminal.type_raw(b"/exit\r").unwrap();
    let (_, end) = watch_until(&viewer, &mut term, |_| false);

    assert_eq!(end, Some(EndReason::Exited));
    let sessions = &agents.host().sessions;
    assert!(wait_for(WAIT, || sessions.terminal(&id).is_none()));
    // Nothing of the agent's screen, of what was typed, or of a path is in the host's log.
    let log = fs::read_to_string(agents.host().temp.path().join("s/logs/host.log")).unwrap();
    assert!(log.contains("agent_started"), "{log}");
    let demo = agents.host().temp.path().to_string_lossy().into_owned();
    for hidden in ["canary-line", "accept edits", "you typed", demo.as_str()] {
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
    terminal.type_raw(&typed).unwrap();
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
