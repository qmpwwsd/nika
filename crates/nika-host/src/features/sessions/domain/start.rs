//! What starting an agent needs from outside the feature, as plain values and ports: the ids and
//! secrets the host mints, the terminal the program runs in, and what the start hands back. The
//! domain owns its errors, which hold no text of the OS.

use std::sync::Arc;

use nika_kernel::ids::{AgentId, AgentToken, HookToken, SessionId};
use nika_kernel::proc::ProcStart;

use crate::features::sessions::domain::runtime::{LaunchPlan, LaunchSpecError};
use crate::features::sessions::domain::terminal::TerminalSink;

/// The variable that holds the agent's token, which the CLI inside the agent sends in `hello`.
pub(crate) const AGENT_TOKEN_ENV: &str = "NIKA_AGENT_TOKEN";

/// The variable that holds the agent's hook token. It is the one `nika_claude::settings` names in
/// the hook settings (`HOOK_TOKEN_ENV`); a test of the Claude adapter holds the two together.
pub(crate) const HOOK_TOKEN_ENV: &str = "NIKA_HOOK_TOKEN";

/// The OS could not give the random bytes for an id or a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MintError;

/// Makes the ids and secrets of a new agent. Every call gives a new value.
pub(crate) trait Minter: Send + Sync {
    /// The host's id of the agent.
    fn agent_id(&self) -> Result<AgentId, MintError>;

    /// The Claude session the agent runs in.
    fn session_id(&self) -> Result<SessionId, MintError>;

    /// The secret the agent proves itself with.
    fn agent_token(&self) -> Result<AgentToken, MintError>;

    /// The secret the agent's hooks prove themselves with.
    fn hook_token(&self) -> Result<HookToken, MintError>;
}

/// The program could not be started in a terminal. The reason is not kept: the host never shows
/// text of the OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpawnError;

/// A program that runs in a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spawned {
    /// Its process id.
    pub(crate) pid: u32,
    /// When it started, read right after it did. `None` when it had ended before that, which
    /// leaves no start to name it by: such a process is no agent's root.
    pub(crate) start: Option<ProcStart>,
}

/// What runs when the program has ended, with its exit code, or `None` when a signal ended it.
pub(crate) type OnExit = Box<dyn FnOnce(Option<i32>) + Send>;

/// Starts a program in a terminal the host owns.
pub(crate) trait PtySpawn: Send + Sync {
    /// Runs `plan` in a terminal of 40 rows and 120 columns, connects `terminal` to its input and
    /// size, gives `terminal` everything it prints, and calls `on_exit` once, from a thread of its
    /// own, when it has ended; `terminal` is ended after the last of the output. `id` names the
    /// agent for the OS's own bookkeeping (a Windows job). When this fails, `on_exit` never runs.
    ///
    /// # Errors
    ///
    /// [`SpawnError`] when the program cannot be started.
    fn spawn(
        &self,
        plan: &LaunchPlan,
        id: AgentId,
        terminal: Arc<dyn TerminalSink>,
        on_exit: OnExit,
    ) -> Result<Spawned, SpawnError>;
}

/// An agent that was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Started {
    /// The host's id of the agent.
    pub(crate) id: AgentId,
    /// The Claude session it runs in.
    pub(crate) session: SessionId,
}

/// Why an agent was not started. No variant holds text of the OS or a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StartError {
    /// A live agent of the project has the name already.
    NameTaken,
    /// The host takes no new agent: it is shutting down.
    Closed,
    /// The launch spec could not be built.
    Spec(LaunchSpecError),
    /// An id or a secret could not be made.
    Mint,
    /// The terminal or the program could not be started. The agent stays in the table as Failed
    /// with the reason `spawn-error`.
    Spawn,
}
