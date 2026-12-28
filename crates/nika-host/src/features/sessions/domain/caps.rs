//! What each caller may ask (spec 3.3 and 3.4 point 4): the role caps of the ops. It does no
//! I/O: the caller and the op come in as values.
//!
//! It fails closed. Each op is named in one row, which lists the callers that may ask it; every
//! other caller is refused.

use nika_kernel::ops::OpName;

use crate::shared::caller::Caller;

/// Whether `caller` may ask `op`.
///
/// The match on the op has no wildcard arm: a new op does not compile until it has a row.
pub(crate) const fn allowed(caller: &Caller, op: OpName) -> bool {
    match op {
        // Every caller: `hello` is how a connection begins.
        OpName::Hello => true,
        // The app and the command line. No agent caller may spawn, or stop an agent, until E6 adds
        // nesting; the projects come from the app's picker or the command line.
        OpName::Ping
        | OpName::SessionStop
        | OpName::SessionEnd
        | OpName::AgentSpawn
        | OpName::ProjectsList
        | OpName::ProjectsAdd
        | OpName::ProjectsRemove
        | OpName::ProjectsSettingsGet
        | OpName::ProjectsSettingsSet => matches!(caller, Caller::VerifiedApp | Caller::User),
        // The user's own terminal alone: not the app, which draws its views with `session.view`,
        // and no agent, hook or outside session.
        OpName::SessionAttach => matches!(caller, Caller::User),
        OpName::Status => matches!(
            caller,
            Caller::VerifiedApp | Caller::User | Caller::Agent { .. } | Caller::OutsideAgent
        ),
        OpName::HookDeliver => matches!(caller, Caller::Hook { .. }),
        // The app alone: it stops the host, holds the settings, models, modes, templates and
        // kinds, is shown the list of sessions, and reads and changes the commands, histories,
        // pictures, reports, plugins, skills and the hidden list (E3.2), and reads the usage
        // totals (E3.3). E6 opens `history.page` and `report.get` to orchestrators; until then no
        // other caller gets these. It alone types for the user (`session.keys` and
        // `session.input`, E5.1).
        OpName::Shutdown
        | OpName::SettingsGet
        | OpName::SettingsSet
        | OpName::NoticesSeen
        | OpName::ModelsList
        | OpName::ModesList
        | OpName::TemplatesList
        | OpName::KindsList
        | OpName::KindsSave
        | OpName::SnapshotGet
        | OpName::Subscribe
        | OpName::Unsubscribe
        | OpName::CommandsList
        | OpName::HistoryPage
        | OpName::SubagentPage
        | OpName::ImageGet
        | OpName::ReportGet
        | OpName::PluginsList
        | OpName::PluginsInfo
        | OpName::SkillsList
        | OpName::SkillsInfo
        | OpName::ItemSet
        | OpName::SkillsPreview
        | OpName::SkillsApply
        | OpName::HiddenList
        | OpName::SessionRemove
        | OpName::SessionUnhide
        | OpName::GroupRemove
        | OpName::GroupUnhide
        | OpName::SessionView
        | OpName::SessionResize
        | OpName::SessionKeys
        | OpName::SessionInput
        | OpName::UsageSummary => matches!(caller, Caller::VerifiedApp),
    }
}

#[cfg(test)]
mod tests;
