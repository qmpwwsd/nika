//! The tray: what its menu says and what a press on an item means. The icon itself is in
//! `system`, which no test builds.

use std::time::Duration;

use nika_kernel::ids::ProjectKey;
use nika_kernel::proto::AgentStatus;
use nika_kernel::text::clean;
use nika_kernel::view::{Group, GroupKey, GroupKind, RowState, SessionRow, Snapshot};
use serde::Deserialize;
use serde_json::Value;

use crate::link::LinkState;

#[cfg(not(feature = "test-fakes"))]
pub(crate) mod system;

#[cfg(test)]
mod tests;

/// The projects the menu lists.
const PROJECTS: usize = 8;
/// The characters of a project's name in the menu.
const NAME: usize = 28;

/// What the menu and the icon say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrayView {
    pub(crate) line: String,
    /// Each project's key and its item's label, written for a menu.
    pub(crate) projects: Vec<(ProjectKey, String)>,
    pub(crate) attention: bool,
}

fn failed(row: &SessionRow) -> bool {
    let agent = row.agent.as_ref();
    agent.is_some_and(|agent| agent.status == AgentStatus::Failed)
}

/// Whether the session of `row` needs the user, as the page's `needsYou` has it. The menu and the
/// notifications both ask here.
pub(crate) fn needs_you(row: &SessionRow) -> bool {
    row.state == RowState::Attention && !failed(row)
}

/// The sessions by state, counted as the page counts them: a failed agent is in no count.
#[derive(Default, Clone, Copy)]
struct Counts {
    needs_you: usize,
    waiting: usize,
    working: usize,
    /// Live, with no state seen yet.
    starting: usize,
}

impl Counts {
    fn add(mut self, row: &SessionRow) -> Self {
        if needs_you(row) {
            self.needs_you += 1;
        } else if !failed(row) {
            match row.state {
                RowState::Waiting => self.waiting += 1,
                RowState::Working => self.working += 1,
                RowState::Unseen => self.starting += 1,
                RowState::Attention | RowState::Ended => {}
            }
        }
        self
    }

    fn of(group: &Group) -> Self {
        group.sessions.iter().fold(Self::default(), Self::add)
    }
}

fn need_you(count: usize) -> Option<String> {
    let verb = if count == 1 { "needs" } else { "need" };
    (count > 0).then(|| format!("{count} {verb} you"))
}

fn part(count: usize, word: &str) -> Option<String> {
    (count > 0).then(|| format!("{count} {word}"))
}

fn joined(parts: [Option<String>; 2]) -> Option<String> {
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// What needs the user and what works. With neither, what else is live: a live agent is never
/// "Nothing running".
fn line(total: Counts) -> String {
    let busy = [need_you(total.needs_you), part(total.working, "working")];
    let live = [
        part(total.waiting, "waiting"),
        part(total.starting, "starting"),
    ];
    joined(busy)
        .or_else(|| joined(live))
        .unwrap_or_else(|| "Nothing running".to_owned())
}

/// `name` in one line of at most [`NAME`] characters.
fn short_name(name: &str) -> String {
    let Some(name) = clean(name, NAME + 1) else {
        return "untitled".to_owned();
    };
    if name.chars().count() <= NAME {
        return name;
    }
    let cut: String = name.chars().take(NAME - 1).collect();
    format!("{cut}…")
}

/// The item of one project. A menu reads one `&` as a mark for a key, so it is written twice.
fn label(group: &Group) -> String {
    let counts = Counts::of(group);
    let parts: Vec<String> = [
        part(counts.needs_you, "needs you"),
        part(counts.waiting, "waiting"),
        part(counts.working, "working"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut label = short_name(&group.name);
    if !parts.is_empty() {
        label = format!("{label} — {}", parts.join(", "));
    }
    label.replace('&', "&&")
}

fn offline(line: &str) -> TrayView {
    TrayView {
        line: line.to_owned(),
        projects: Vec::new(),
        attention: false,
    }
}

/// The view for `link`, with the last `snapshot` the host sent.
pub(crate) fn tray_view(link: &LinkState, snapshot: Option<&Snapshot>) -> TrayView {
    match link {
        LinkState::Connecting => return offline("Connecting…"),
        LinkState::Offline { .. } => return offline("Host not reachable"),
        LinkState::Mismatch { .. } => return offline("nika was updated"),
        LinkState::Online => {}
    }
    let Some(snapshot) = snapshot else {
        // What runs is not known yet.
        return offline("Connecting…");
    };
    let rows = snapshot.groups.iter().flat_map(|group| &group.sessions);
    let total = rows.fold(Counts::default(), Counts::add);
    let projects = snapshot
        .groups
        .iter()
        .filter(|group| group.kind == GroupKind::Project)
        .filter_map(|group| match &group.key {
            GroupKey::Project(key) => Some((key.clone(), label(group))),
            GroupKey::General => None,
        })
        .take(PROJECTS)
        .collect();
    TrayView {
        line: line(total),
        projects,
        attention: total.needs_you > 0,
    }
}

/// What to do after an event of the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    Nothing,
    /// Show the view again.
    Show,
    /// The link has come up: show, and ask for the snapshot.
    Fetch,
}

/// What the tray knows, from the events the page gets. Reading them takes no lock of the link.
pub(crate) struct Heard {
    link: LinkState,
    snapshot: Option<Snapshot>,
    /// How many link changes and snapshots were taken in.
    count: u64,
    /// Whether a thread asks for the snapshot.
    asking: bool,
}

impl Default for Heard {
    fn default() -> Self {
        Self {
            link: LinkState::Connecting,
            snapshot: None,
            count: 0,
            asking: false,
        }
    }
}

fn link_of(data: &Value) -> LinkState {
    match data["state"].as_str() {
        Some("online") => LinkState::Online,
        Some("connecting") => LinkState::Connecting,
        Some("mismatch") => {
            let agents = data["agents"].as_u64();
            let agents = agents.and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            LinkState::Mismatch { agents }
        }
        _ => LinkState::Offline {
            reason: "not-running",
        },
    }
}

impl Heard {
    /// Takes the event `ev` in, a `shell.link` or a snapshot.
    pub(crate) fn hear(&mut self, ev: &str, data: &Value) -> Next {
        match ev {
            "shell.link" => {
                let link = link_of(data);
                if link != self.link {
                    self.count += 1;
                }
                self.link = link;
                if self.link != LinkState::Online {
                    self.snapshot = None;
                    return Next::Show;
                }
                // The link says its state again each time the page asks: fetch only what is missing.
                if self.snapshot.is_none() {
                    Next::Fetch
                } else {
                    Next::Show
                }
            }
            "agents" => match Snapshot::deserialize(data) {
                Ok(snapshot) => {
                    self.count += 1;
                    self.snapshot = Some(snapshot);
                    Next::Show
                }
                Err(_) => Next::Nothing,
            },
            _ => Next::Nothing,
        }
    }

    /// Where things stand, to be given to [`Heard::fetched`] after a fetch.
    pub(crate) fn seen(&self) -> u64 {
        self.count
    }

    /// The snapshot, when one has been taken in since `at`.
    pub(crate) fn news(&self, at: u64) -> Option<&Snapshot> {
        self.snapshot.as_ref().filter(|_| self.count != at)
    }

    /// Takes in the snapshot fetched since `at`, unless something newer came or the link went.
    pub(crate) fn fetched(&mut self, at: u64, data: &Value) -> Next {
        if self.count != at || self.link != LinkState::Online {
            return Next::Nothing;
        }
        self.hear("agents", data)
    }

    /// Whether a thread that asks for the snapshot is to start: false while one asks already.
    pub(crate) fn start_asking(&mut self) -> bool {
        !std::mem::replace(&mut self.asking, true)
    }

    /// Whether that thread goes on: the link is up and no answer or event has filled the menu.
    pub(crate) fn keep_asking(&mut self) -> bool {
        self.asking = self.link == LinkState::Online && self.snapshot.is_none();
        self.asking
    }

    /// The thread ends without having been told to.
    pub(crate) fn stopped_asking(&mut self) {
        self.asking = false;
    }

    pub(crate) fn view(&self) -> TrayView {
        tray_view(&self.link, self.snapshot.as_ref())
    }
}

/// How long to wait after the try number `tries`, from 0: longer each time, never more than 5 s.
pub(crate) fn pause(tries: u32) -> Duration {
    Duration::from_secs((1 << tries.min(3)).min(5))
}

/// What an item of the tray's menu asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Press {
    Open,
    Login,
    Quit,
    QuitAndEnd,
    Project(ProjectKey),
}

/// The press of the item `id`.
pub(crate) fn pressed(id: &str) -> Option<Press> {
    match id {
        "open" => Some(Press::Open),
        "login" => Some(Press::Login),
        "quit" => Some(Press::Quit),
        "quit-end" => Some(Press::QuitAndEnd),
        _ => id
            .strip_prefix("project:")
            .and_then(|key| ProjectKey::parse(key).ok())
            .map(Press::Project),
    }
}
