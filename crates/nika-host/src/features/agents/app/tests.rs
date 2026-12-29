//! Tests of the spawner: what it asks of its ports and in which order, what it hands the start
//! road, and what each refusal is. The table and the real runtime are the host's; the terminal,
//! the folder, `claude`, the path to `nika` and the env are fakes.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use nika_kernel::ids::{AgentId, AgentName, Brief, ModelId, ProjectKey};
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::AgentStatus;

use super::{AgentSpawner, SpawnPorts};
use crate::features::agents::domain::fake::{
    FixedBin, FixedClaude, FixedEnv, FixedHooks, FixedProjects, RecordingPty,
};
use crate::features::agents::domain::{
    AgentBinPaths, BinRefused, EnvRefused, SpawnRefused, SpawnRequest,
};
use crate::features::sessions::{
    Caller, ClaudeRuntime, ExitObserver, FakeScreens, RandomMinter, Sessions, SpawnError, Spawned,
    StartPorts,
};
use crate::shared::clock::{Clock, FakeClock};

const PROJECT: &str = "2222222222222222";
const OTHER_PROJECT: &str = "3333333333333333";

/// An absolute path on this OS.
fn abs(name: &str) -> PathBuf {
    let root = if cfg!(windows) {
        r"C:\spawn-test"
    } else {
        "/spawn-test"
    };
    PathBuf::from(root).join(name)
}

/// A hearer of ends.
struct Seen(Arc<Mutex<Vec<AgentId>>>);

impl ExitObserver for Seen {
    fn exited(&self, id: &AgentId) {
        self.0.lock().unwrap().push(id.clone());
    }
}

struct Rig {
    sessions: Arc<Sessions>,
    pty: Arc<RecordingPty>,
    claude: Arc<FixedClaude>,
    env: Arc<FixedEnv>,
    hooks: Arc<FixedHooks>,
    spawner: AgentSpawner,
}

struct Parts {
    claude: FixedClaude,
    bin: FixedBin,
    env: FixedEnv,
    hooks: FixedHooks,
    pty: RecordingPty,
}

impl Parts {
    fn working() -> Self {
        Self {
            claude: FixedClaude::at(abs("claude")),
            bin: FixedBin(Ok(AgentBinPaths {
                path_dir: abs("bin"),
                nika: abs("bin").join("nika"),
            })),
            env: FixedEnv::giving(vec![
                (OsString::from("PATH"), OsString::from("/spawn-test/bin")),
                (OsString::from("TERM"), OsString::from("xterm-256color")),
            ]),
            hooks: FixedHooks::http(4711),
            pty: RecordingPty::answering(Ok(Spawned {
                pid: 4242,
                start: Some(ProcStart(77)),
            })),
        }
    }
}

impl Rig {
    fn working() -> Self {
        Self::with(Parts::working())
    }

    fn with(parts: Parts) -> Self {
        let sessions = Arc::new(Sessions::new());
        let pty = Arc::new(parts.pty);
        let claude = Arc::new(parts.claude);
        let env = Arc::new(parts.env);
        let hooks = Arc::new(parts.hooks);
        let starting = StartPorts {
            runtime: Arc::new(ClaudeRuntime),
            pty: Arc::clone(&pty) as _,
            screens: Arc::new(FakeScreens),
            minter: Arc::new(RandomMinter),
            exit: Arc::new(Seen(Arc::default())),
            log: Arc::new(|_| {}),
            clock: Arc::new(FakeClock::new()) as Arc<dyn Clock>,
        };
        let world = SpawnPorts {
            projects: Arc::new(FixedProjects(vec![
                (ProjectKey::parse(PROJECT).unwrap(), abs("project")),
                (ProjectKey::parse(OTHER_PROJECT).unwrap(), abs("other")),
            ])),
            claude: Arc::clone(&claude) as _,
            bin: Arc::new(parts.bin),
            env: Arc::clone(&env) as _,
            hooks: Arc::clone(&hooks) as _,
        };
        Self {
            spawner: AgentSpawner::new(Arc::clone(&sessions), starting, world),
            sessions,
            pty,
            claude,
            env,
            hooks,
        }
    }

    fn spawn(
        &self,
        project: &str,
        name: &str,
    ) -> Result<crate::features::sessions::Started, SpawnRefused> {
        self.spawner.spawn(SpawnRequest {
            project: ProjectKey::parse(project).unwrap(),
            name: AgentName::parse(name).unwrap(),
            model: ModelId::parse("claude-haiku-5-5").unwrap(),
            brief: Brief::parse("say hello").unwrap(),
        })
    }

    fn rows(&self) -> Vec<(AgentStatus, String)> {
        self.sessions
            .rows(&Caller::User)
            .into_iter()
            .map(|row| (row.status, row.reason))
            .collect()
    }
}

#[test]
fn pos_a_spawn_runs_claude_in_the_project_folder_with_the_env_the_hooks_and_the_tokens() {
    let rig = Rig::working();

    let started = rig.spawn(PROJECT, "demo").unwrap();

    let plans = rig.pty.plans.lock().unwrap().clone();
    assert_eq!(plans.len(), 1);
    let (id, plan) = &plans[0];
    assert_eq!(*id, started.id);
    assert_eq!(plan.program, abs("claude"));
    assert_eq!(plan.cwd, abs("project"));
    let args: Vec<String> = plan
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(&args[0..2], ["--model", "claude-haiku-5-5"]);
    assert_eq!(&args[2..4], ["--session-id", started.session.as_str()]);
    assert!(
        args[5].contains("127.0.0.1:4711"),
        "the hook settings name the port"
    );
    assert_eq!(&args[6..], ["--", "say hello"]);
    let names: Vec<String> = plan
        .env
        .iter()
        .map(|(n, _)| n.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        ["PATH", "TERM", "NIKA_AGENT_TOKEN", "NIKA_HOOK_TOKEN"]
    );
    assert_eq!(rig.rows(), [(AgentStatus::Working, "start".to_owned())]);
}

#[test]
fn pos_the_env_is_built_for_the_folder_of_nika_and_the_hooks_for_its_program() {
    let rig = Rig::working();

    rig.spawn(PROJECT, "demo").unwrap();

    assert_eq!(*rig.env.asked.lock().unwrap(), [abs("bin")]);
    assert_eq!(*rig.hooks.asked.lock().unwrap(), [abs("bin").join("nika")]);
}

#[test]
fn pos_the_same_name_in_another_project_is_free() {
    let rig = Rig::working();

    rig.spawn(PROJECT, "demo").unwrap();
    rig.spawn(OTHER_PROJECT, "demo").unwrap();

    assert_eq!(rig.pty.spawned(), 2);
    let plans = rig.pty.plans.lock().unwrap().clone();
    assert_eq!(plans[1].1.cwd, abs("other"));
}

#[test]
fn neg_an_unknown_project_is_refused_and_nothing_else_is_asked() {
    let rig = Rig::working();

    let refused = rig.spawn("9999999999999999", "demo").unwrap_err();

    assert_eq!(refused, SpawnRefused::UnknownProject);
    assert_eq!(rig.claude.asked(), 0);
    assert!(rig.env.asked.lock().unwrap().is_empty());
    assert_eq!(rig.pty.spawned(), 0);
    assert_eq!(rig.rows(), Vec::new());
}

#[test]
fn neg_a_claude_that_cannot_be_found_is_unavailable_and_leaves_no_record() {
    let rig = Rig::with(Parts {
        claude: FixedClaude::missing(),
        ..Parts::working()
    });

    assert_eq!(rig.spawn(PROJECT, "demo"), Err(SpawnRefused::Unavailable));
    assert_eq!(rig.pty.spawned(), 0);
    assert_eq!(rig.rows(), Vec::new());
}

#[test]
fn neg_a_path_to_nika_that_is_not_trusted_is_unavailable_and_leaves_no_record() {
    for refused in [
        BinRefused::Untrusted(abs("elsewhere")),
        BinRefused::Io(std::io::ErrorKind::PermissionDenied),
    ] {
        let rig = Rig::with(Parts {
            bin: FixedBin(Err(refused.clone())),
            ..Parts::working()
        });

        assert_eq!(
            rig.spawn(PROJECT, "demo"),
            Err(SpawnRefused::Unavailable),
            "{refused:?}"
        );
        assert_eq!(rig.pty.spawned(), 0);
        assert_eq!(rig.rows(), Vec::new());
    }
}

#[test]
fn neg_an_env_that_is_refused_is_unavailable_and_leaves_no_record() {
    for why in [EnvRefused::NoSystemRoot, EnvRefused::PathDir] {
        let rig = Rig::with(Parts {
            env: FixedEnv::refusing(why.clone()),
            ..Parts::working()
        });

        assert_eq!(
            rig.spawn(PROJECT, "demo"),
            Err(SpawnRefused::Unavailable),
            "{why:?}"
        );
        assert_eq!(rig.pty.spawned(), 0);
        assert_eq!(rig.rows(), Vec::new());
    }
}

#[test]
fn neg_a_hook_command_that_is_not_an_absolute_path_is_unavailable_and_leaves_no_record() {
    // The launch spec refuses a command hook whose `nika` is relative: Claude would look it up
    // along its own PATH and cwd.
    let rig = Rig::with(Parts {
        hooks: FixedHooks::command_with(PathBuf::from("nika")),
        ..Parts::working()
    });

    assert_eq!(rig.spawn(PROJECT, "demo"), Err(SpawnRefused::Unavailable));
    assert_eq!(rig.pty.spawned(), 0);
    assert_eq!(rig.rows(), Vec::new());
}

#[test]
fn neg_a_live_name_of_the_project_is_name_taken_and_spawns_nothing_more() {
    let rig = Rig::working();
    rig.spawn(PROJECT, "demo").unwrap();

    assert_eq!(rig.spawn(PROJECT, "demo"), Err(SpawnRefused::NameTaken));

    assert_eq!(rig.pty.spawned(), 1);
    assert_eq!(rig.rows().len(), 1);
}

#[test]
fn neg_a_terminal_that_does_not_start_is_unavailable_and_the_record_is_failed_spawn_error() {
    let rig = Rig::with(Parts {
        pty: RecordingPty::answering(Err(SpawnError)),
        ..Parts::working()
    });

    assert_eq!(rig.spawn(PROJECT, "demo"), Err(SpawnRefused::Unavailable));

    assert_eq!(
        rig.rows(),
        [(AgentStatus::Failed, "spawn-error".to_owned())]
    );
    // The name is free again.
    assert_eq!(rig.spawn(PROJECT, "demo"), Err(SpawnRefused::Unavailable));
    assert_eq!(rig.pty.spawned(), 2);
}

#[test]
fn neg_a_spawn_after_the_door_closed_is_unavailable_and_starts_no_program() {
    let rig = Rig::working();
    rig.sessions.close_door(false);

    assert_eq!(rig.spawn(PROJECT, "demo"), Err(SpawnRefused::Unavailable));

    assert_eq!(rig.pty.spawned(), 0);
    assert_eq!(rig.rows(), []);
}

#[test]
fn pos_the_end_of_the_program_ends_the_record_through_the_start_road() {
    let rig = Rig::working();
    rig.spawn(PROJECT, "demo").unwrap();

    let on_exit = rig
        .pty
        .exits
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pop()
        .unwrap();
    on_exit(Some(0));

    assert_eq!(rig.rows(), [(AgentStatus::Ended, "exit:0".to_owned())]);
}
