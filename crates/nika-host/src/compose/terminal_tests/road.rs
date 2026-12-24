//! A start road of the test's own, over a real PTY, for a program that is not an agent: what the
//! road keeps of a spawn that fails, and of a program that ends at once.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nika_kernel::ids::{AgentId, AgentName, Brief, ModelId, ProjectKey};
use nika_platform::testing::TempDir;

use super::{WAIT, attach, wait_for};
use crate::features::sessions::OsPeerIdentity;
use crate::features::sessions::{
    AgentEvent, AgentRuntime, EndReason, ExitObserver, FakeScreen, HookTarget, LaunchPlan,
    LaunchSpec, Next, OnExit, PortablePtySpawn, PtySpawn, RandomMinter, RawHook, ScreenModel,
    Screens, Sessions, SpawnError, Spawned, StartError, StartPorts, TerminalSink, Viewer,
};
use crate::shared::clock::SystemClock;

/// A runtime that runs a program of the test.
struct Program {
    program: PathBuf,
    args: Vec<OsString>,
}

impl AgentRuntime for Program {
    fn launch(&self, spec: &LaunchSpec) -> LaunchPlan {
        let mut env = spec.env.clone();
        if cfg!(windows) {
            env.push(("SystemRoot".into(), std::env::var_os("SystemRoot").unwrap()));
        }
        LaunchPlan {
            program: self.program.clone(),
            args: self.args.clone(),
            env,
            cwd: spec.cwd.clone(),
        }
    }

    fn map_hook(&self, _: &RawHook) -> Option<AgentEvent> {
        None
    }
}

struct NoObserver;

impl ExitObserver for NoObserver {
    fn exited(&self, _: &AgentId) {}
}

/// The fake screens of one test, and whether the last one was dropped.
#[derive(Default)]
struct Kept(Mutex<Option<Arc<Mutex<crate::features::sessions::ScreenRecord>>>>);

impl Kept {
    fn dropped(&self) -> bool {
        let record = self.0.lock().unwrap().clone();
        record.is_some_and(|record| record.lock().unwrap().dropped)
    }
}

impl Screens for Kept {
    fn open(&self) -> Box<dyn ScreenModel> {
        let screen = FakeScreen::default();
        *self.0.lock().unwrap() = Some(screen.record());
        Box::new(screen)
    }
}

/// A PTY port that opens a viewer on the agent's terminal before the program starts, and keeps
/// the terminal and the id.
struct Watching {
    inner: PortablePtySpawn,
    sessions: Arc<Sessions>,
    seen: Mutex<Option<(AgentId, Option<Viewer>)>>,
}

impl PtySpawn for Watching {
    fn spawn(
        &self,
        plan: &LaunchPlan,
        id: AgentId,
        terminal: Arc<dyn TerminalSink>,
        on_exit: OnExit,
    ) -> Result<Spawned, SpawnError> {
        let viewer = self.sessions.terminal(&id).map(|t| attach(&t));
        *self.seen.lock().unwrap() = Some((id.clone(), viewer));
        self.inner.spawn(plan, id, terminal, on_exit)
    }
}

/// A start road that runs `program` in a temp folder.
struct Road {
    sessions: Arc<Sessions>,
    pty: Arc<Watching>,
    screens: Arc<Kept>,
    ports: StartPorts,
    folder: TempDir,
}

impl Road {
    fn over(program: PathBuf, args: &[&str]) -> Self {
        let sessions = Arc::new(Sessions::new());
        let pty = Arc::new(Watching {
            inner: PortablePtySpawn::new(&OsPeerIdentity::default()),
            sessions: Arc::clone(&sessions),
            seen: Mutex::default(),
        });
        let screens = Arc::new(Kept::default());
        let ports = StartPorts {
            runtime: Arc::new(Program {
                program,
                args: args.iter().map(OsString::from).collect(),
            }),
            pty: Arc::clone(&pty) as Arc<dyn PtySpawn>,
            screens: Arc::clone(&screens) as Arc<dyn Screens>,
            minter: Arc::new(RandomMinter),
            exit: Arc::new(NoObserver),
            log: Arc::new(|_| {}),
            clock: Arc::new(SystemClock),
        };
        Self {
            sessions,
            pty,
            screens,
            ports,
            folder: TempDir::new().unwrap(),
        }
    }

    fn start(&self) -> Result<AgentId, StartError> {
        let spec = LaunchSpec::builder()
            .claude(self.folder.path().join("unused"))
            .cwd(self.folder.path().to_path_buf())
            .model(ModelId::parse("claude-haiku-5-5").unwrap())
            .brief(Brief::parse("two words").unwrap())
            .hooks(HookTarget::Command {
                nika: self.folder.path().join("nika"),
            })
            .env(vec![("PATH".into(), "/usr/bin:/bin".into())]);
        let project = ProjectKey::parse("2222222222222222").unwrap();
        let name = AgentName::parse("worker").unwrap();
        self.sessions
            .start(&self.ports, spec, project, name)
            .map(|started| started.id)
    }

    fn seen(&self) -> (AgentId, Viewer) {
        let (id, viewer) = self.pty.seen.lock().unwrap().take().unwrap();
        (id, viewer.expect("the terminal is filed before the spawn"))
    }
}

#[test]
fn neg_a_spawn_that_fails_leaves_no_terminal() {
    let missing = TempDir::new().unwrap();
    let road = Road::over(missing.path().join("no-such-program"), &[]);

    assert_eq!(road.start(), Err(StartError::Spawn));

    let (id, viewer) = road.seen();
    assert!(road.sessions.terminal(&id).is_none());
    // Its threads end with the terminal, and with them the model is dropped.
    drop(viewer);
    assert!(wait_for(WAIT, || road.screens.dropped()));
}

#[test]
fn pos_the_last_output_of_a_program_that_ends_at_once_is_kept() {
    let road = if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap();
        let cmd = PathBuf::from(root).join(r"System32\cmd.exe");
        Road::over(cmd, &["/c", "echo last words"])
    } else {
        Road::over(PathBuf::from("/bin/sh"), &["-c", "echo last words"])
    };

    road.start().unwrap();

    let (_, viewer) = road.seen();
    let mut bytes = Vec::new();
    let deadline = Instant::now() + WAIT;
    let ended = loop {
        match viewer.next(Duration::from_millis(100)) {
            Next::Repaint { bytes: more, .. } | Next::Out(more) => bytes.extend(more),
            Next::End(reason) => break Some(reason),
            Next::Idle if Instant::now() >= deadline => break None,
            Next::Idle => {}
        }
    };
    assert_eq!(ended, Some(EndReason::Exited));
    assert!(
        String::from_utf8_lossy(&bytes).contains("last words"),
        "{:?}",
        String::from_utf8_lossy(&bytes)
    );
}
