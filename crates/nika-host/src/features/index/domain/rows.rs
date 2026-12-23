//! One row per session, joined from the host's agents, the registry and the transcripts
//! (0.x `src/model.js`). Every text is agent-written and is cleaned here.
//!
//! Over 400 lines: one join, whose rules read the same three sources.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use nika_kernel::ids::{ModelId, ProjectKey, SessionId};
use nika_kernel::proto::AgentStatus;
use nika_kernel::text::{clean, display_path};
use nika_kernel::view::{
    CompactionState, ContextView, ModelView, ReportView, RowState, SessionRow, SubagentRow,
    SubagentState,
};

use crate::features::index::domain::background;
use crate::features::index::domain::facts::{Facts, Live, Seen};
use crate::features::index::domain::folders::{CWD_MAX, Place};
use crate::features::sessions::OwnedSession;
use crate::features::settings::{Compaction, compact_point, model_label, model_window};

/// How long ago a session with no process was last active to still be listed.
pub(crate) const ACTIVE_WINDOW_MS: u64 = 7 * 86_400_000;
/// The most subagents a row shows.
pub(crate) const SUBAGENTS_SHOWN: usize = 20;

/// The lengths, in characters, of the texts of a row.
const NAME_MAX: usize = 128;
const TITLE_MAX: usize = 300;
const ATTENTION_MAX: usize = 80;
const MODEL_MAX: usize = 80;
const BRANCH_MAX: usize = 200;
const VERSION_MAX: usize = 32;
const PROMPT_MAX: usize = 200;
const STATUS_MAX: usize = 300;
const LABEL_MAX: usize = 80;
const DESCRIPTION_MAX: usize = 300;
/// The most characters of the id of a claude.ai session.
const BRIDGE_MAX: usize = 64;

/// A row and what its group is chosen by.
#[derive(Debug, Clone)]
pub(crate) struct Row {
    /// The row as the app is shown it, without its worktree, which `group` fills in.
    pub(crate) wire: SessionRow,
    pub(crate) live: bool,
    /// The folder, raw, for its place.
    pub(crate) place_cwd: Option<String>,
    /// The project of the owned agent.
    pub(crate) project: Option<ProjectKey>,
    /// The session in the pane that this background session continues.
    pub(crate) host_id: Option<SessionId>,
    /// nika started it, or its host, as General.
    pub(crate) general: bool,
}

/// What the three sources say about one session.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Found<'a> {
    pub(super) owned: Option<&'a OwnedSession>,
    pub(super) live: Option<&'a Live>,
    pub(super) seen: Option<&'a Seen>,
    /// `owned` had ended or failed before the read of Claude's files began.
    pub(super) ended_before_read: bool,
}

impl Found<'_> {
    /// Whether the session runs: the host's word for its own agent, unless it runs again, else the
    /// registry's.
    pub(super) fn runs(&self) -> bool {
        self.owned.map_or(self.live.is_some(), |owned| {
            is_running(owned.row.status) || self.resumed()
        })
    }

    /// Whether the user resumed the session of an ended agent outside nika.
    fn resumed(&self) -> bool {
        self.live.is_some_and(|live| resumes(self, live))
    }

    /// Whether the session has a row: a transcript alone needs a conversation since `cutoff`.
    fn is_listed(&self, cutoff: u64) -> bool {
        self.owned.is_some()
            || self.live.is_some()
            || self.seen.is_some_and(|seen| {
                seen.facts.has_conversation
                    && seen.mtime_ms.max(seen.facts.last_at.unwrap_or(0)) >= cutoff
            })
    }

    fn title(&self) -> Option<String> {
        let facts = &self.seen?.facts;
        text(facts.custom_title.as_deref(), TITLE_MAX)
            .or_else(|| text(facts.ai_title.as_deref(), TITLE_MAX))
    }

    fn started_at(&self) -> Option<u64> {
        self.live
            .and_then(|live| live.started_at)
            .or_else(|| self.seen?.facts.started_at)
    }
}

/// One row per session: every owned agent, every live session and every transcript with a recent
/// conversation. A background child and its host are one row. `home` is shown as `~`; `places` is
/// asked only about sessions that could be such a pair.
pub(crate) fn merge(
    facts: &Facts,
    now_ms: u64,
    compaction: &Compaction,
    home: Option<&str>,
    places: &dyn Fn(Option<&str>) -> Place,
) -> Vec<Row> {
    let mut found = by_session(facts);
    let cutoff = now_ms.saturating_sub(ACTIVE_WINDOW_MS);
    found.retain(|_, one| one.is_listed(cutoff));
    let hosts = background::hosts(&found, places);
    let absorbed: BTreeSet<&SessionId> = hosts.values().collect();
    let join = Join {
        facts,
        compaction,
        home,
    };
    found
        .iter()
        .filter(|(session, _)| !absorbed.contains(session))
        .map(|(session, one)| {
            let host = hosts
                .get(session)
                .and_then(|host| Some((host, *found.get(host)?)));
            join.row(session, *one, host)
        })
        .collect()
}

/// The sources of each session. Of two entries of one kind, the one that wins does not depend on
/// their order.
fn by_session(facts: &Facts) -> BTreeMap<SessionId, Found<'_>> {
    let mut found: BTreeMap<SessionId, Found<'_>> = BTreeMap::new();
    for owned in &facts.owned {
        let one = found.entry(owned.session.clone()).or_default();
        let rank = |o: &OwnedSession| (is_running(o.row.status), o.row.since, o.row.id.clone());
        if one.owned.is_none_or(|kept| rank(owned) > rank(kept)) {
            one.owned = Some(owned);
            one.ended_before_read = facts.ended_before_read.contains(&owned.row.id);
        }
    }
    for live in &facts.live {
        let one = found.entry(live.session.clone()).or_default();
        // An entry that resumes an ended agent goes before the one that ended with it.
        let so_far = *one;
        let rank = |l: &Live| (resumes(&so_far, l), l.updated_at, l.started_at);
        if one
            .live
            .is_none_or(|kept| (rank(live), live) > (rank(kept), kept))
        {
            one.live = Some(live);
        }
    }
    for seen in &facts.seen {
        let one = found.entry(seen.session.clone()).or_default();
        // Two of one time are told apart by everything they say.
        let rank = |s: &Seen| (s.mtime_ms, s.facts.last_at);
        if one
            .seen
            .is_none_or(|kept| (rank(seen), &seen.facts) > (rank(kept), &kept.facts))
        {
            one.seen = Some(seen);
        }
    }
    found
}

/// What every row is made with.
struct Join<'a> {
    facts: &'a Facts,
    compaction: &'a Compaction,
    home: Option<&'a str>,
}

impl Join<'_> {
    /// The row of `session`. Its agent, name, report and start come from `host` when it has one.
    fn row(
        &self,
        session: &SessionId,
        one: Found<'_>,
        host: Option<(&SessionId, Found<'_>)>,
    ) -> Row {
        let (origin, pane) = host.unwrap_or((session, one));
        let runs = pane.runs();
        let state = state_of(&pane, &one);
        let cwd = one
            .live
            .and_then(|live| live.cwd.clone())
            .or_else(|| one.seen?.facts.cwd.clone());
        let host_id = host.map(|(host, _)| host.clone());
        let (subagents, subagents_more) = self.subagents(session, runs);
        let general = self.facts.general.contains(session)
            || host_id
                .as_ref()
                .is_some_and(|host| self.facts.general.contains(host));
        let wire = SessionRow {
            session: session.clone(),
            agent: pane.owned.map(|owned| owned.row.clone()),
            state,
            attention: (state == RowState::Attention)
                .then(|| text(one.live?.status.as_deref(), ATTENTION_MAX))
                .flatten(),
            unverified: one.live.is_some_and(|live| live.unverified),
            name: self.name(origin, &pane),
            title: one.title(),
            model: model(&one),
            // nika's setting holds only in the process that nika started, while it runs.
            context: self.context(
                &one,
                pane.owned.is_some_and(|owned| is_running(owned.row.status)),
            ),
            cwd: self.shown(cwd.as_deref()),
            worktree: None,
            branch: one
                .seen
                .and_then(|seen| text(seen.facts.git_branch.as_deref(), BRANCH_MAX)),
            version: version(&one),
            started_at: pane.started_at(),
            last_activity: last_activity(&one),
            last_prompt: one
                .seen
                .and_then(|seen| text(seen.facts.last_prompt.as_deref(), PROMPT_MAX)),
            last_turn: one.seen.and_then(|seen| seen.facts.last_turn),
            bridge_url: bridge_url(&one),
            report: self.report(origin),
            subagents,
            subagents_more,
        };
        Row {
            wire,
            live: runs,
            place_cwd: cwd,
            project: pane.owned.map(|owned| owned.row.project.clone()),
            host_id,
            general,
        }
    }

    /// The report's name, the agent's, the user's registry name, the title, the registry name,
    /// else the start of the id.
    fn name(&self, session: &SessionId, found: &Found<'_>) -> String {
        let registry = found.live.and_then(|live| live.name.as_deref());
        let chosen = found.live.is_some_and(|live| live.name_by_user);
        self.facts
            .reports
            .get(session)
            .and_then(|report| clean(&report.name, NAME_MAX))
            .or_else(|| found.owned.map(|owned| owned.row.name.as_str().to_owned()))
            .or_else(|| text(registry.filter(|_| chosen), NAME_MAX))
            .or_else(|| clean(&found.title()?, NAME_MAX))
            .or_else(|| text(registry, NAME_MAX))
            .unwrap_or_else(|| session.as_str().chars().take(8).collect())
    }

    fn report(&self, session: &SessionId) -> Option<ReportView> {
        let report = self.facts.reports.get(session)?;
        Some(ReportView {
            name: clean(&report.name, NAME_MAX).unwrap_or_default(),
            status: text(report.status.as_deref(), STATUS_MAX),
            rc: report.rc,
            has_file: report.has_file,
        })
    }

    /// How full the context is. `ours` says that nika's setting holds in the process; without a
    /// model only the tokens are known.
    fn context(&self, one: &Found<'_>, ours: bool) -> Option<ContextView> {
        let size = one.seen?.facts.context.as_ref()?;
        let model = size.model.as_ref().map(ModelId::as_str);
        let point = model.and_then(|model| compact_point(model, self.compaction));
        let window = model.map(|model| point.map_or_else(|| model_window(model), |p| p.window));
        let compaction = match (self.compaction.enabled, ours) {
            (false, _) => CompactionState::Off,
            (true, true) => CompactionState::On,
            (true, false) => CompactionState::None,
        };
        Some(ContextView {
            tokens: size.tokens,
            window,
            pct: window.map(|window| percent(size.tokens, window)),
            compact_at: point.filter(|_| ours).map(|point| point.at),
            compaction,
        })
    }

    /// A folder as it is shown; none for one too long to climb.
    fn shown(&self, cwd: Option<&str>) -> Option<String> {
        let cwd = cwd.filter(|cwd| cwd.len() <= CWD_MAX)?;
        display_path(cwd, self.home.unwrap_or(""))
    }

    /// The subagents shown, running first and then by newest activity, and how many are left out.
    fn subagents(&self, session: &SessionId, runs: bool) -> (Vec<SubagentRow>, u32) {
        let mut rows: Vec<SubagentRow> = self
            .facts
            .subs
            .get(session)
            .into_iter()
            .flatten()
            .map(|sub| SubagentRow {
                id: sub.row.id.clone(),
                label: clean(&sub.row.label, LABEL_MAX).unwrap_or_default(),
                description: text(sub.row.description.as_deref(), DESCRIPTION_MAX),
                model: text(sub.row.model.as_deref(), MODEL_MAX),
                state: match (sub.finished, runs) {
                    (true, _) => SubagentState::Finished,
                    (false, true) => SubagentState::Running,
                    (false, false) => SubagentState::Stopped,
                },
                last_activity: sub.row.last_activity,
            })
            .collect();
        rows.sort_by_cached_key(|row| {
            let idle = row.state != SubagentState::Running;
            (idle, Reverse(row.last_activity), row.id.clone())
        });
        let more = rows.len().saturating_sub(SUBAGENTS_SHOWN);
        rows.truncate(SUBAGENTS_SHOWN);
        (rows, u32::try_from(more).unwrap_or(u32::MAX))
    }
}

/// Whether the host still has the agent at work.
pub(crate) const fn is_running(status: AgentStatus) -> bool {
    matches!(status, AgentStatus::Working | AgentStatus::Waiting)
}

/// Whether `live` is a process that runs the session of an ended or failed agent. An entry of the
/// ended process itself must not bring the agent back, and a claude that still runs the session
/// must not be missed, as a second one would write the same transcript (S20).
///
/// Only a read that began before the end can hold the ended process, so only such an entry is held
/// back, unless its process started after the end. The cost: a process that is still closing shows
/// as running until the next read.
fn resumes(one: &Found<'_>, live: &Live) -> bool {
    one.owned.is_some_and(|owned| {
        !is_running(owned.row.status)
            && (one.ended_before_read || live.started_at.is_some_and(|at| at > owned.row.since))
    })
}

/// An owned agent's state is the host's; it is unseen while no file of Claude's shows it. An
/// outside session's, and that of an agent that runs again, is the registry's word.
fn state_of(pane: &Found<'_>, one: &Found<'_>) -> RowState {
    if let Some(owned) = pane.owned.filter(|_| !pane.resumed()) {
        return match owned.row.status {
            AgentStatus::Ended | AgentStatus::Failed => RowState::Ended,
            _ if one.live.is_none() && one.seen.is_none() => RowState::Unseen,
            AgentStatus::Working => RowState::Working,
            AgentStatus::Waiting => RowState::Waiting,
        };
    }
    let Some(live) = one.live else {
        return RowState::Ended;
    };
    match text(live.status.as_deref(), ATTENTION_MAX).as_deref() {
        Some("busy" | "shell") => RowState::Working,
        Some("idle") => RowState::Waiting,
        _ => RowState::Attention,
    }
}

/// `value` cleaned and cut to `max` characters.
fn text(value: Option<&str>, max: usize) -> Option<String> {
    clean(value?, max)
}

fn model(one: &Found<'_>) -> Option<ModelView> {
    let id = text(one.seen?.facts.model.as_deref(), MODEL_MAX)?;
    let label = model_label(&id).unwrap_or_else(|| id.clone());
    Some(ModelView { id, label })
}

fn version(one: &Found<'_>) -> Option<String> {
    let raw = one
        .live
        .and_then(|live| live.version.as_deref())
        .or_else(|| one.seen?.facts.version.as_deref());
    text(raw, VERSION_MAX)
}

/// The newest of the registry's and the transcript's times.
fn last_activity(one: &Found<'_>) -> Option<u64> {
    let registry = one.live.and_then(|live| live.updated_at);
    let written = one.seen.map(|seen| seen.mtime_ms);
    let told = one.seen.and_then(|seen| seen.facts.last_at);
    registry.max(written).max(told)
}

/// The page on claude.ai of the first id that is one: the registry's, then the transcript's.
fn bridge_url(one: &Found<'_>) -> Option<String> {
    let registry = one.live.and_then(|live| live.bridge.as_deref());
    let transcript = one.seen.and_then(|seen| seen.facts.bridge.as_deref());
    registry.into_iter().chain(transcript).find_map(link)
}

/// `(session|cse)_<1 to 64 letters and digits>`, on the raw text.
fn link(id: &str) -> Option<String> {
    let rest = id
        .strip_prefix("session_")
        .or_else(|| id.strip_prefix("cse_"))?;
    let valid = (1..=BRIDGE_MAX).contains(&rest.len())
        && rest.bytes().all(|byte| byte.is_ascii_alphanumeric());
    valid.then(|| format!("https://claude.ai/code/session_{rest}"))
}

/// `tokens` of `window` in per cent with one decimal, half up.
fn percent(tokens: u64, window: u64) -> f64 {
    let half = window.checked_div(2).unwrap_or(0);
    let tenths = tokens
        .saturating_mul(1000)
        .saturating_add(half)
        .checked_div(window)
        .unwrap_or(0);
    f64::from(u32::try_from(tenths).unwrap_or(u32::MAX)) / 10.0
}

#[cfg(test)]
mod tests;
