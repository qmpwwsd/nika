//! The desktop notification that a session needs the user. Its texts are fixed: a session name
//! and the host's words for the need are never in one, for they may come from a model.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use nika_kernel::ids::SessionId;
use nika_kernel::text::clean;
use nika_kernel::view::{Group, SessionRow, Snapshot};
use serde_json::Value;
use tauri::plugin::{Plugin, TauriPlugin};
use tauri::{AppHandle, Runtime};

use crate::tray::needs_you;

#[cfg(not(feature = "test-fakes"))]
pub(crate) mod system;

#[cfg(test)]
mod tests;

/// The characters of a name in a notification.
const NAME: usize = 40;
/// More new needs than this at once are one notification.
const SINGLY: usize = 3;
/// The notices that may wait for the one that is being shown.
const WAITING: usize = 8;

/// What one notification says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) title: String,
    pub(crate) body: String,
}

fn notice(body: String) -> Notice {
    let title = "nika".to_owned();
    Notice { title, body }
}

/// `text` as one clean line of at most [`NAME`] characters, maybe empty. `linux`: its desktop
/// reads markup in the body of a notification.
pub(crate) fn plain(text: &str, linux: bool) -> String {
    // The marks that only steer how text is shown go, and leave no space behind.
    let shown = |c: &char| c.is_control() || !nika_kernel::text::is_unsafe(*c);
    let text: String = text.chars().filter(shown).collect();
    let mut name = clean(&text, NAME + 1).unwrap_or_default();
    if name.chars().count() > NAME {
        name = name.chars().take(NAME - 1).collect::<String>() + "…";
    }
    if linux {
        name = name
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
    }
    name
}

/// The notification of the one session `row` of `group`.
fn one(group: &Group, row: &SessionRow) -> Notice {
    let linux = cfg!(target_os = "linux");
    let project = plain(&group.name, linux);
    if project.is_empty() {
        return notice("An agent needs you".to_owned());
    }
    let who = match &row.agent {
        Some(agent) => plain(agent.name.as_str(), linux),
        None => "A session".to_owned(),
    };
    notice(format!("{who} in {project} needs you"))
}

/// Which sessions needed the user in the last snapshot, by the ids of the bell's inbox. It stays
/// while the link is away.
pub(crate) struct Notifier {
    needing: Option<HashSet<SessionId>>,
}

impl Notifier {
    pub(crate) fn new() -> Self {
        Self { needing: None }
    }

    /// The notifications for the sessions that need the user now and did not in the last
    /// snapshot; none for the first one. With `on` false or the window `focused` they count as
    /// told.
    pub(crate) fn on_snapshot(&mut self, s: &Snapshot, on: bool, focused: bool) -> Vec<Notice> {
        let mut now = HashSet::new();
        let mut new = Vec::new();
        for group in &s.groups {
            for row in group.sessions.iter().filter(|row| needs_you(row)) {
                let first = now.insert(row.session.clone());
                let before = self.needing.as_ref();
                if first && before.is_some_and(|before| !before.contains(&row.session)) {
                    new.push((group, row));
                }
            }
        }
        // A list that could not be read proves nothing about a session it lacks.
        if !s.sessions_readable
            && let Some(before) = &self.needing
        {
            let rows = s.groups.iter().flat_map(|group| &group.sessions);
            let listed: HashSet<&SessionId> = rows.map(|row| &row.session).collect();
            now.extend(before.iter().filter(|id| !listed.contains(id)).cloned());
        }
        self.needing = Some(now);
        if !on || focused {
            return Vec::new();
        }
        if new.len() > SINGLY {
            return vec![notice(format!("{} agents need you", new.len()))];
        }
        new.into_iter()
            .map(|(group, row)| one(group, row))
            .collect()
    }
}

/// Puts a notification on the desktop.
pub(crate) trait Show: Send + Sync {
    /// Shows `notice`. It may take long; a failure is not told.
    fn show(&self, notice: &Notice);
}

struct Told {
    notifier: Notifier,
    /// `notifications.needsYou`, as the last settings answer that passed had it.
    on: bool,
}

/// What the notifications know, and the one thread that shows them.
pub(crate) struct Alerts {
    told: Mutex<Told>,
    focused: AtomicBool,
    queue: SyncSender<Notice>,
}

impl Alerts {
    pub(crate) fn new(show: Arc<dyn Show>) -> Self {
        let (queue, notices) = mpsc::sync_channel::<Notice>(WAITING);
        let shows = move || {
            for notice in notices {
                show.show(&notice);
            }
        };
        // Without the thread nothing is shown.
        let _ = thread::Builder::new()
            .name("nika-notify".to_owned())
            .spawn(shows);
        let told = Told {
            notifier: Notifier::new(),
            on: false,
        };
        Self {
            told: Mutex::new(told),
            focused: AtomicBool::new(false),
            queue,
        }
    }

    fn told(&self) -> MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes in a snapshot. It waits for nothing, so the link may call it: what the queue cannot
    /// take while a show hangs is dropped.
    pub(crate) fn snapshot(&self, snapshot: &Snapshot) {
        let mut told = self.told();
        let (on, focused) = (told.on, self.focused.load(Ordering::SeqCst));
        for notice in told.notifier.on_snapshot(snapshot, on, focused) {
            let _ = self.queue.try_send(notice);
        }
    }

    /// Takes the setting from the answer of `settings.get` or `settings.set`.
    pub(crate) fn settings(&self, answer: &Value) {
        if let Some(on) = answer["settings"]["notifications"]["needsYou"].as_bool() {
            self.told().on = on;
        }
    }

    /// Whether the window has the focus. Kept here: asking the window would wait for the main
    /// thread.
    pub(crate) fn focus(&self, focused: bool) {
        self.focused.store(focused, Ordering::SeqCst);
    }
}

/// The notification plugin without its script and its commands, which only its own
/// `initialization_script` and `extend_api` would give the page.
struct Quiet<R: Runtime>(TauriPlugin<R>);

impl<R: Runtime> Plugin<R> for Quiet<R> {
    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn initialize(
        &mut self,
        app: &AppHandle<R>,
        config: Value,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.0.initialize(app, config)
    }
}

/// The notification plugin, used from Rust only: the page keeps its own `Notification` and gets
/// no command.
pub(crate) fn plugin<R: Runtime>() -> impl Plugin<R> {
    Quiet(tauri_plugin_notification::init())
}
