//! The list of sessions of a host: the index over Claude's files, the bus that pushes it and the
//! thread that asks for it while a connection listens.

use std::ffi::OsString;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nika_claude::dirs::ClaudeDir;
use nika_kernel::proto::Topic;
use nika_platform::paths::home_from_process_env;
use nika_platform::user::Owner;

use crate::features::hidden::{HiddenService, HiddenStore};
use crate::features::host::ViewService;
use crate::features::index::{
    ClaudeSource, Index, IndexPorts, NoGeneral, NoSource, OsGit, temp_root,
};
use crate::features::projects::Projects;
use crate::features::sessions::Sessions;
use crate::features::settings::SettingsService;
use crate::shared::clock::Clock;
use crate::shared::events::EventBus;
use crate::shared::log::{HostLog, LogEvent};
use crate::{HostConfig, HostError};

/// The time between two looks at the list while a connection listens: the most often it is sent.
const TICK: Duration = Duration::from_secs(1);
/// How long the ticker parks before it looks again whether a connection listens. A new listener
/// wakes it at once.
const PARK: Duration = Duration::from_secs(60);

/// The pieces that show the app the list of sessions.
pub(super) struct Views {
    #[expect(dead_code, reason = "E3.2 T6 pages a session's history with it")]
    pub(super) index: Arc<Index>,
    pub(super) bus: Arc<EventBus>,
    pub(super) service: Arc<ViewService>,
    #[expect(dead_code, reason = "Task 14 of E3.2 serves `hidden` with it")]
    pub(super) hidden: Arc<HiddenService>,
}

/// The views of a host that runs `config` as `owner`.
pub(super) fn views(
    config: &HostConfig,
    sessions: &Arc<Sessions>,
    projects: &Arc<Projects>,
    settings: &Arc<SettingsService>,
    clock: &Arc<dyn Clock>,
    owner: &Owner,
    log: &Arc<HostLog>,
) -> Views {
    let env = |name: &str| std::env::var_os(name);
    // A folder given to the host is a test's: the scratchpads of the machine are not read then.
    let scratchpads = match config.claude_dir {
        Some(_) => None,
        None => temp_root(owner),
    };
    let index = Arc::new(Index::new(IndexPorts {
        source: match claude_folder(config.claude_dir.as_deref(), &env) {
            Some(dir) => Arc::new(ClaudeSource::new(
                dir,
                owner.clone(),
                scratchpads.clone(),
                Some(config.paths.state.join("projects")),
            )),
            None => Arc::new(NoSource),
        },
        sessions: Arc::clone(sessions),
        projects: Arc::clone(projects),
        settings: Arc::clone(settings),
        general: Arc::new(NoGeneral),
        git: Arc::new(OsGit::new(owner.clone())),
        clock: Arc::clone(clock),
        home: home_from_process_env().and_then(|home| home.into_os_string().into_string().ok()),
        temp_root: scratchpads,
    }));
    let hidden = HiddenService::new(
        Arc::new(HiddenStore::new(&config.paths, owner.clone())),
        Arc::clone(&index),
        Arc::clone(sessions),
        Arc::clone(projects),
        Arc::clone(clock),
    );
    let hidden = Arc::new(hidden.warning_to(Arc::clone(log)));
    let bus = EventBus::new();
    let (shown, removed) = (Arc::clone(&index), Arc::clone(&hidden));
    let service = Arc::new(ViewService::new(shown, removed, Arc::clone(&bus)));
    Views {
        index,
        bus,
        service,
        hidden,
    }
}

/// The folder `given`, else Claude's own as `env` says; `None` when there is no home to hold one.
pub(super) fn claude_folder(
    given: Option<&Path>,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<ClaudeDir> {
    match given {
        Some(folder) => Some(ClaudeDir::at(folder.to_path_buf())),
        None => ClaudeDir::resolve(env),
    }
}

/// Starts the thread that publishes the list once a second while a connection listens. It holds
/// no lock while it waits, and publishing only stores the list, so no slow connection holds it up.
/// The thread is detached: it ends with the process.
///
/// # Errors
///
/// [`HostError::Channel`] when the thread cannot be started.
pub(super) fn start_ticker(
    service: Arc<ViewService>,
    bus: Arc<EventBus>,
    log: Arc<HostLog>,
) -> Result<(), HostError> {
    let tick = move || {
        let mut failing = false;
        loop {
            if !bus.wait_wanted(Topic::Agents, PARK) {
                continue;
            }
            attempt(|| service.tick(), &mut failing, &log);
            thread::sleep(TICK);
        }
    };
    thread::Builder::new()
        .name("nika-host-agents".to_owned())
        .spawn(tick)
        .map(drop)
        .map_err(|error| HostError::Channel(error.kind()))
}

/// One tick of the ticker. A tick that panics leaves the next one its turn: the locks it may hold
/// are taken again whether or not they are poisoned. `failing` says that the last tick panicked,
/// so only the first of a row writes a line.
pub(super) fn attempt(tick: impl FnOnce(), failing: &mut bool, log: &HostLog) {
    let failed = catch_unwind(AssertUnwindSafe(tick)).is_err();
    if failed && !*failing {
        log.write(LogEvent::AgentsTickFailed);
    }
    *failing = failed;
}
