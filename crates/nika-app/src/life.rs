//! Closing, quitting and restarting the host, and the login entry. What touches the system (the
//! dialog, the login entry, the app's exit) stands behind a small trait or closure.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::ProjectKey;
use nika_kernel::proto::{AgentRow, AgentStatus, StatusData};
use nika_kernel::text::clean;
use nika_kernel::view::{GroupKey, Snapshot};
use serde_json::{Value, from_value, json};

use crate::commands::{Shell, refusal};
use crate::link::{HostLink, LinkState};

#[cfg(any(not(feature = "test-fakes"), test))]
mod desktop;
#[cfg(any(not(feature = "test-fakes"), test))]
pub(crate) use desktop::*;
#[cfg(not(feature = "test-fakes"))]
pub(crate) mod system;

#[cfg(test)]
pub(crate) mod doubles;
#[cfg(test)]
mod login_tests;
#[cfg(test)]
mod tests;

const FAILED: &str = "The agents could not be ended. nika stays open.";
/// The agents the question names.
const NAMED: usize = 10;
const END_YES: &str = "End agents and quit";
const RESTART_YES: &str = "Restart and end agents";
/// The reason of a refusal while another question is open.
pub(crate) const QUESTION_OPEN: &str = "question-open";
/// How long a host that failed a call has to be seen gone, and the pause between two looks.
const GONE_WAIT: Duration = Duration::from_secs(2);
const GONE_PAUSE: Duration = Duration::from_millis(100);

/// The time, so that a test can wait without waiting.
pub(crate) trait Clock {
    fn now(&self) -> Instant;

    fn sleep(&self, time: Duration);
}

/// The system's clock.
struct Wall;

impl Clock for Wall {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, time: Duration) {
        thread::sleep(time);
    }
}

/// A native dialog. The page can neither answer nor skip it.
pub(crate) trait Ask: Send + Sync {
    /// Asks and waits, with the safe button the default. Only the button `yes` is a yes. Never
    /// call it on the main thread.
    fn yes(&self, title: &str, text: &str, yes: &str) -> bool;

    /// Says what went wrong.
    fn tell(&self, title: &str, text: &str);
}

/// Start at login.
pub(crate) trait LoginItem: Send + Sync {
    /// Whether it is on; `None` when this build or system has no such entry. An error when the
    /// entry could not be read.
    fn enabled(&self) -> Result<Option<bool>, ErrorBody>;

    /// Writes or removes the entry.
    fn set(&self, on: bool) -> Result<(), ErrorBody>;
}

/// No dialog, so every answer is no.
struct NoAsk;

impl Ask for NoAsk {
    fn yes(&self, _title: &str, _text: &str, _yes: &str) -> bool {
        false
    }

    fn tell(&self, _title: &str, _text: &str) {}
}

/// No login entry.
pub(crate) struct NoLogin;

impl LoginItem for NoLogin {
    fn enabled(&self) -> Result<Option<bool>, ErrorBody> {
        Ok(None)
    }

    fn set(&self, _on: bool) -> Result<(), ErrorBody> {
        Err(refusal(ErrorCode::Unsupported, None))
    }
}

/// What the shell has of the desktop. Without it nothing quits and nothing is ended.
pub(crate) struct Desk {
    pub(crate) ask: Arc<dyn Ask>,
    pub(crate) login: Arc<dyn LoginItem>,
    /// Ends the app.
    pub(crate) quit: Arc<dyn Fn() + Send + Sync>,
    pub(crate) config_dir: Option<String>,
    pub(crate) state_dir: Option<String>,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            ask: Arc::new(NoAsk),
            login: Arc::new(NoLogin),
            quit: Arc::new(|| {}),
            config_dir: None,
            state_dir: None,
        }
    }
}

fn agents_word(count: usize) -> String {
    let word = if count == 1 { "agent" } else { "agents" };
    format!("{count} {word}")
}

/// The title and the text of the question before agents are ended.
pub(crate) fn end_question(
    agents: &[AgentRow],
    names: &dyn Fn(&ProjectKey) -> String,
) -> (String, String) {
    let title = format!("End {} and quit?", agents_word(agents.len()));
    let mut lines: Vec<String> = agents
        .iter()
        .take(NAMED)
        .map(|agent| format!("{} / {}", names(&agent.project), agent.name.as_str()))
        .collect();
    if agents.len() > NAMED {
        lines.push(format!("and {} more", agents.len() - NAMED));
    }
    (title, lines.join("\n"))
}

/// The agents that run, or `None` when the host did not say.
fn running(link: &dyn HostLink) -> Option<Vec<AgentRow>> {
    let data = link.call("status", json!({})).ok()?;
    let status: StatusData = from_value(data).ok()?;
    let live =
        |agent: &AgentRow| matches!(agent.status, AgentStatus::Working | AgentStatus::Waiting);
    Some(status.agents.into_iter().filter(live).collect())
}

/// The names of the projects as the question writes them.
fn project_names(link: &dyn HostLink) -> impl Fn(&ProjectKey) -> String {
    let snapshot: Option<Snapshot> = link
        .call("snapshot.get", json!({}))
        .ok()
        .and_then(|data: Value| from_value(data).ok());
    move |key| {
        let wanted = GroupKey::Project(key.clone());
        snapshot
            .iter()
            .flat_map(|snapshot| &snapshot.groups)
            .find(|group| group.key == wanted)
            .and_then(|group| clean(&group.name, 80))
            .unwrap_or_else(|| "project".to_owned())
    }
}

fn not_ended(ask: &dyn Ask) -> ErrorBody {
    ask.tell("nika", FAILED);
    refusal(ErrorCode::Unavailable, Some("not-ended"))
}

/// Whether the host is seen gone within [`GONE_WAIT`]: it may be ending at this moment.
fn gone(link: &dyn HostLink, clock: &dyn Clock) -> bool {
    let since = clock.now();
    loop {
        if link.no_host() {
            return true;
        }
        if clock.now().duration_since(since) >= GONE_WAIT {
            return false;
        }
        clock.sleep(GONE_PAUSE);
    }
}

/// Ends the agents when the user says so. `Ok(true)` when the app may quit now; every doubt
/// whether agents still run is an error and nothing quits.
///
/// The yes covers every live agent of the last reading: one that was not named is asked about
/// first. An agent that starts after that reading and before the host takes `shutdown` is ended
/// without having been named.
pub(crate) fn quit_and_end(
    link: &dyn HostLink,
    ask: &dyn Ask,
    clock: &dyn Clock,
) -> Result<bool, ErrorBody> {
    // No host runs, so no agent does. Only the link's own look says so.
    if matches!(link.state(), LinkState::Offline { .. }) && link.no_host() {
        return Ok(true);
    }
    // A call that failed: quit only when the host, and its agents with it, is gone.
    let failed = || {
        if gone(link, clock) {
            Ok(true)
        } else {
            Err(not_ended(ask))
        }
    };
    let Some(mut agents) = running(link) else {
        return failed();
    };
    if agents.is_empty() {
        return Ok(true);
    }
    loop {
        let (title, text) = end_question(&agents, &project_names(link));
        if !ask.yes(&title, &text, END_YES) {
            return Ok(false);
        }
        let Some(now) = running(link) else {
            return failed();
        };
        let named = |agent: &AgentRow| agents.iter().any(|seen| seen.id == agent.id);
        if now.iter().all(named) {
            break;
        }
        agents = now;
    }
    match link.call("shutdown", json!({ "end_agents": true })) {
        Ok(_) => Ok(true),
        Err(_) => failed(),
    }
}

/// Restarts a host of another version, with its agents, when the user says so. The count comes
/// from a greeting made right before the question; more agents after the yes mean a new one. An
/// agent that starts after the last greeting is ended without having been counted, and one that
/// takes the place of another is not seen: a greeting gives no names.
pub(crate) fn restart(link: &dyn HostLink, ask: &dyn Ask) -> Result<(), ErrorBody> {
    let greeted = || {
        link.greet_again()
            .ok_or_else(|| refusal(ErrorCode::Conflict, None))
    };
    let mut agents = greeted()?;
    loop {
        let count = usize::try_from(agents).unwrap_or(usize::MAX);
        let text = format!("This ends {}.", agents_word(count));
        if !ask.yes("Restart nika's host?", &text, RESTART_YES) {
            return Ok(());
        }
        let now = greeted()?;
        if now <= agents {
            return link.restart_host();
        }
        agents = now;
    }
}

/// Takes the one place for a question; a second question while one is open is a conflict.
fn question(shell: &Shell) -> Result<crate::policy::Slot, ErrorBody> {
    shell
        .questions
        .claim()
        .ok_or_else(|| refusal(ErrorCode::Conflict, Some(QUESTION_OPEN)))
}

/// "Quit and end all agents…". It waits for the user: not for the main thread.
pub(crate) fn end_then_quit(shell: &Shell) -> Result<(), ErrorBody> {
    let _open = question(shell)?;
    if quit_and_end(&*shell.link, &*shell.desk.ask, &Wall)? {
        (shell.desk.quit)();
    }
    Ok(())
}

/// "Restart the host". It waits for the user: not for the main thread.
pub(crate) fn ask_restart(shell: &Shell) -> Result<(), ErrorBody> {
    let _open = question(shell)?;
    restart(&*shell.link, &*shell.desk.ask)
}
