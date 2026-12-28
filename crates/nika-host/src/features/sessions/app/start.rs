//! Starting an agent and ending its record: the start road and the exit road of the agent table.
//!
//! `start` takes a launch spec that the caller has filled but for the session and the two tokens,
//! which it mints itself. The record goes into the table, working, before the program is started,
//! so a program that ends at once still finds it; the process is noted once it exists. The exit
//! road runs from the thread that waits for the program.

use std::sync::Arc;

use nika_kernel::error::ConflictReason;
use nika_kernel::ids::{AgentId, AgentName, ProjectKey};

use crate::features::sessions::app::Sessions;
use crate::features::sessions::app::terminal::{Terminal, Waits};
use crate::features::sessions::domain::agent::AgentRecord;
use crate::features::sessions::domain::refused::Refused;
use crate::features::sessions::domain::runtime::{
    AgentRuntime, ExitObserver, LaunchPlan, LaunchSpecBuilder,
};
use crate::features::sessions::domain::start::{
    AGENT_TOKEN_ENV, HOOK_TOKEN_ENV, Minter, OnExit, PtySpawn, SpawnError, Spawned, StartError,
    Started,
};
use crate::features::sessions::domain::status::{AgentEvent, AgentState};
use crate::features::sessions::domain::terminal::{Screens, TerminalSink};
use crate::shared::caller::AgentRole;
use crate::shared::clock::Clock;
use crate::shared::log::LogEvent;

/// Where the start road writes what it logs: the host builds it from its log, as it does the
/// sinks of the other parts.
pub(crate) type StartLog = Arc<dyn Fn(LogEvent) + Send + Sync>;

/// The ports the start road uses, which the host fills.
pub(crate) struct StartPorts {
    /// What the program is and how it is started.
    pub(crate) runtime: Arc<dyn AgentRuntime>,
    /// Where the program runs.
    pub(crate) pty: Arc<dyn PtySpawn>,
    /// What makes the screen of each agent's terminal.
    pub(crate) screens: Arc<dyn Screens>,
    /// Where the ids and secrets come from.
    pub(crate) minter: Arc<dyn Minter>,
    /// Told when an agent's process is gone or could not be started.
    pub(crate) exit: Arc<dyn ExitObserver>,
    /// The host's log.
    pub(crate) log: StartLog,
    /// The time of a status change.
    pub(crate) clock: Arc<dyn Clock>,
}

impl Sessions {
    /// Starts an agent: mints its ids and tokens, puts its record into the table (working, with no
    /// process yet) and runs its program.
    ///
    /// `spec` has everything but the session and the tokens, which this adds (the two tokens as
    /// variables of the env, never in the argv). A program that cannot be started leaves the
    /// record Failed with the reason `spawn-error`, its tokens taken back, and the observer told.
    /// When the program ends, whenever that is, the record is ended or failed by its exit code,
    /// its tokens are taken back, the observer is told and the end is logged, in that order.
    ///
    /// # Errors
    ///
    /// [`StartError::Mint`] when an id or a token cannot be made, [`StartError::Spec`] when the
    /// spec is incomplete, [`StartError::NameTaken`] when a live agent of `project` has `name`,
    /// [`StartError::Closed`] when the host is shutting down, and [`StartError::Spawn`] when the
    /// program cannot be started.
    pub(crate) fn start(
        self: &Arc<Self>,
        ports: &StartPorts,
        spec: LaunchSpecBuilder,
        project: ProjectKey,
        name: AgentName,
    ) -> Result<Started, StartError> {
        let mint = |_| StartError::Mint;
        let id = ports.minter.agent_id().map_err(mint)?;
        let session = ports.minter.session_id().map_err(mint)?;
        let agent_token = ports.minter.agent_token().map_err(mint)?;
        let hook_token = ports.minter.hook_token().map_err(mint)?;
        let spec = spec
            .session(session.clone())
            .env_var(AGENT_TOKEN_ENV, agent_token.as_str())
            .env_var(HOOK_TOKEN_ENV, hook_token.as_str())
            .build()
            .map_err(StartError::Spec)?;
        let plan = ports.runtime.launch(&spec);
        let record = AgentRecord {
            id: id.clone(),
            project: project.clone(),
            name: name.clone(),
            model: spec.model.clone(),
            role: AgentRole::Agent,
            session: session.clone(),
            process: None,
            agent_token,
            hook_token,
            state: AgentState::started(ports.clock.unix_ms()),
        };
        self.insert(record).map_err(|refused| match refused {
            Refused::Why(ConflictReason::NameTaken) => StartError::NameTaken,
            _ => StartError::Closed,
        })?;
        (ports.log)(LogEvent::AgentStarted {
            id: id.clone(),
            project,
            name,
            model: spec.model,
        });
        let ending = Ending::of(ports);
        let on_exit = self.exit_road(&ending, &id);
        if let Ok(Spawned { pid, start }) = self.spawn_in_terminal(ports, &plan, &id, on_exit) {
            // A program that ended before its start was read is no root: it has no start to be
            // told from another process that has its pid.
            if let Some(start) = start {
                self.set_process(&id, pid, start);
            }
            Ok(Started { id, session })
        } else {
            self.end(&ending, &id, AgentEvent::SpawnFailed, None);
            Err(StartError::Spawn)
        }
    }

    /// What runs when the program of the agent `id` has ended.
    fn exit_road(self: &Arc<Self>, ending: &Ending, id: &AgentId) -> OnExit {
        let sessions = Arc::clone(self);
        let ending = ending.clone();
        let id = id.clone();
        Box::new(move |code| {
            // Dropped on every way out, a panic too. The viewers hold the terminal themselves and
            // still get what was parsed before the end; output that still waited for room after
            // the drain limit is dropped.
            let _forget = DropTerminal(&sessions, &id);
            sessions.end(&ending, &id, AgentEvent::Exited { code }, code);
        })
    }

    /// Files a new terminal for the agent `id` and runs `plan` in it. A program that cannot be
    /// started, or a terminal that cannot be made, leaves none.
    fn spawn_in_terminal(
        &self,
        ports: &StartPorts,
        plan: &LaunchPlan,
        id: &AgentId,
        on_exit: OnExit,
    ) -> Result<Spawned, SpawnError> {
        let terminal = Terminal::start(id, ports.screens.open(), Waits::default());
        let terminal = terminal.map_err(|_| SpawnError)?;
        self.add_terminal(id.clone(), Arc::clone(&terminal), Arc::clone(&ports.clock));
        let sink = Arc::clone(&terminal) as Arc<dyn TerminalSink>;
        let spawned = ports.pty.spawn(plan, id.clone(), sink, on_exit);
        if spawned.is_err() {
            terminal.end();
            self.drop_terminal(id);
        }
        spawned
    }

    /// The end of the agent `id`: the event is applied (an exit, or the failed start), the tokens
    /// are taken back, the observer is told and the end is logged, in that order.
    fn end(&self, ending: &Ending, id: &AgentId, event: AgentEvent, code: Option<i32>) {
        self.apply(id, event, None, ending.clock.unix_ms());
        self.revoke(id);
        ending.observer.exited(id);
        (ending.log)(LogEvent::AgentEnded {
            id: id.clone(),
            code,
        });
    }
}

/// Takes the terminal of an agent out of the table when it is dropped.
struct DropTerminal<'a>(&'a Sessions, &'a AgentId);

impl Drop for DropTerminal<'_> {
    fn drop(&mut self) {
        self.0.drop_terminal(self.1);
    }
}

/// What the end of an agent needs, kept apart from the start's other ports so that the thread that
/// waits for the program can hold it.
#[derive(Clone)]
struct Ending {
    observer: Arc<dyn ExitObserver>,
    log: StartLog,
    clock: Arc<dyn Clock>,
}

impl Ending {
    fn of(ports: &StartPorts) -> Self {
        Self {
            observer: Arc::clone(&ports.exit),
            log: Arc::clone(&ports.log),
            clock: Arc::clone(&ports.clock),
        }
    }
}
