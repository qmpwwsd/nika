//! The names of the operations a client can ask of the host.

/// An operation of the channel, named on the wire by a dotted lowercase word such as
/// `agent.spawn`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpName {
    /// The first frame of a connection: both ends introduce themselves.
    Hello,
    /// A liveness check.
    Ping,
    /// What the host knows about itself.
    Status,
    /// Ask the host to stop.
    Shutdown,
    /// Start an agent.
    AgentSpawn,
    /// Hand a hook's event to the host.
    HookDeliver,
    /// List the projects.
    ProjectsList,
    /// Add a project.
    ProjectsAdd,
    /// Remove a project.
    ProjectsRemove,
    /// Read a project's own settings.
    ProjectsSettingsGet,
    /// Change a project's own settings.
    ProjectsSettingsSet,
    /// Read the settings.
    SettingsGet,
    /// Change the settings.
    SettingsSet,
    /// Say that the notices of a migration have been shown.
    NoticesSeen,
    /// List the models.
    ModelsList,
    /// List the permission modes.
    ModesList,
    /// List the templates.
    TemplatesList,
    /// List the agent kinds.
    KindsList,
    /// Save the user's agent kinds.
    KindsSave,
    /// Read the list of sessions.
    SnapshotGet,
    /// Ask for events on this connection.
    Subscribe,
    /// Stop asking for events.
    Unsubscribe,
    /// List the commands a session can run.
    CommandsList,
    /// Read one page of a session's history.
    HistoryPage,
    /// Read one page of a subagent's history.
    SubagentPage,
    /// Read one piece of a picture in a session's history.
    ImageGet,
    /// Read an agent's report file.
    ReportGet,
    /// List the installed plugins.
    PluginsList,
    /// Read one installed plugin's details.
    PluginsInfo,
    /// List the skills.
    SkillsList,
    /// Read one skill.
    SkillsInfo,
    /// Set the state of a plugin or a skill in nika's own config.
    ItemSet,
    /// Show what saving a project skill would change.
    SkillsPreview,
    /// Save a project skill after its preview.
    SkillsApply,
    /// List the sessions and folders removed from the list.
    HiddenList,
    /// Remove a session from the list.
    SessionRemove,
    /// Show a removed session again.
    SessionUnhide,
    /// Remove a folder from the list.
    GroupRemove,
    /// Show a removed folder again.
    GroupUnhide,
    /// Read the token totals and cost estimates of a period.
    UsageSummary,
    /// Open a live view of an agent's terminal; the connection then carries its stream.
    SessionView,
    /// Set the size of an agent's terminal, which needs an open app view.
    SessionResize,
    /// Attach the user's own terminal to an agent's; the connection then carries its stream.
    SessionAttach,
    /// Send the user's own keys, text and pastes to an agent.
    SessionKeys,
    /// Type what a person types live into an agent's terminal view.
    SessionInput,
    /// Interrupt the turn an agent is working on.
    SessionStop,
    /// End an agent's session the clean way, with `/exit`.
    SessionEnd,
}

impl OpName {
    /// The op with exactly this wire name, or `None` (a name is matched as given: no case folding
    /// and no trimming).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "hello" => Some(Self::Hello),
            "ping" => Some(Self::Ping),
            "status" => Some(Self::Status),
            "shutdown" => Some(Self::Shutdown),
            "agent.spawn" => Some(Self::AgentSpawn),
            "hook.deliver" => Some(Self::HookDeliver),
            "projects.list" => Some(Self::ProjectsList),
            "projects.add" => Some(Self::ProjectsAdd),
            "projects.remove" => Some(Self::ProjectsRemove),
            "projects.settings.get" => Some(Self::ProjectsSettingsGet),
            "projects.settings.set" => Some(Self::ProjectsSettingsSet),
            "settings.get" => Some(Self::SettingsGet),
            "settings.set" => Some(Self::SettingsSet),
            "notices.seen" => Some(Self::NoticesSeen),
            "models.list" => Some(Self::ModelsList),
            "modes.list" => Some(Self::ModesList),
            "templates.list" => Some(Self::TemplatesList),
            "kinds.list" => Some(Self::KindsList),
            "kinds.save" => Some(Self::KindsSave),
            "snapshot.get" => Some(Self::SnapshotGet),
            "subscribe" => Some(Self::Subscribe),
            "unsubscribe" => Some(Self::Unsubscribe),
            "commands.list" => Some(Self::CommandsList),
            "history.page" => Some(Self::HistoryPage),
            "subagent.page" => Some(Self::SubagentPage),
            "image.get" => Some(Self::ImageGet),
            "report.get" => Some(Self::ReportGet),
            "plugins.list" => Some(Self::PluginsList),
            "plugins.info" => Some(Self::PluginsInfo),
            "skills.list" => Some(Self::SkillsList),
            "skills.info" => Some(Self::SkillsInfo),
            "item.set" => Some(Self::ItemSet),
            "skills.preview" => Some(Self::SkillsPreview),
            "skills.apply" => Some(Self::SkillsApply),
            "hidden.list" => Some(Self::HiddenList),
            "session.remove" => Some(Self::SessionRemove),
            "session.unhide" => Some(Self::SessionUnhide),
            "group.remove" => Some(Self::GroupRemove),
            "group.unhide" => Some(Self::GroupUnhide),
            "usage.summary" => Some(Self::UsageSummary),
            "session.view" => Some(Self::SessionView),
            "session.resize" => Some(Self::SessionResize),
            "session.attach" => Some(Self::SessionAttach),
            "session.keys" => Some(Self::SessionKeys),
            "session.input" => Some(Self::SessionInput),
            "session.stop" => Some(Self::SessionStop),
            "session.end" => Some(Self::SessionEnd),
            _ => None,
        }
    }

    /// The wire name, for example `hook.deliver`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hello => "hello",
            Self::Ping => "ping",
            Self::Status => "status",
            Self::Shutdown => "shutdown",
            Self::AgentSpawn => "agent.spawn",
            Self::HookDeliver => "hook.deliver",
            Self::ProjectsList => "projects.list",
            Self::ProjectsAdd => "projects.add",
            Self::ProjectsRemove => "projects.remove",
            Self::ProjectsSettingsGet => "projects.settings.get",
            Self::ProjectsSettingsSet => "projects.settings.set",
            Self::SettingsGet => "settings.get",
            Self::SettingsSet => "settings.set",
            Self::NoticesSeen => "notices.seen",
            Self::ModelsList => "models.list",
            Self::ModesList => "modes.list",
            Self::TemplatesList => "templates.list",
            Self::KindsList => "kinds.list",
            Self::KindsSave => "kinds.save",
            Self::SnapshotGet => "snapshot.get",
            Self::Subscribe => "subscribe",
            Self::Unsubscribe => "unsubscribe",
            Self::CommandsList => "commands.list",
            Self::HistoryPage => "history.page",
            Self::SubagentPage => "subagent.page",
            Self::ImageGet => "image.get",
            Self::ReportGet => "report.get",
            Self::PluginsList => "plugins.list",
            Self::PluginsInfo => "plugins.info",
            Self::SkillsList => "skills.list",
            Self::SkillsInfo => "skills.info",
            Self::ItemSet => "item.set",
            Self::SkillsPreview => "skills.preview",
            Self::SkillsApply => "skills.apply",
            Self::HiddenList => "hidden.list",
            Self::SessionRemove => "session.remove",
            Self::SessionUnhide => "session.unhide",
            Self::GroupRemove => "group.remove",
            Self::GroupUnhide => "group.unhide",
            Self::UsageSummary => "usage.summary",
            Self::SessionView => "session.view",
            Self::SessionResize => "session.resize",
            Self::SessionAttach => "session.attach",
            Self::SessionKeys => "session.keys",
            Self::SessionInput => "session.input",
            Self::SessionStop => "session.stop",
            Self::SessionEnd => "session.end",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [(OpName, &str); 47] = [
        (OpName::SessionEnd, "session.end"),
        (OpName::SessionStop, "session.stop"),
        (OpName::SessionInput, "session.input"),
        (OpName::SessionKeys, "session.keys"),
        (OpName::NoticesSeen, "notices.seen"),
        (OpName::SessionAttach, "session.attach"),
        (OpName::SessionView, "session.view"),
        (OpName::SessionResize, "session.resize"),
        (OpName::UsageSummary, "usage.summary"),
        (OpName::Hello, "hello"),
        (OpName::Ping, "ping"),
        (OpName::Status, "status"),
        (OpName::Shutdown, "shutdown"),
        (OpName::AgentSpawn, "agent.spawn"),
        (OpName::HookDeliver, "hook.deliver"),
        (OpName::ProjectsList, "projects.list"),
        (OpName::ProjectsAdd, "projects.add"),
        (OpName::ProjectsRemove, "projects.remove"),
        (OpName::ProjectsSettingsGet, "projects.settings.get"),
        (OpName::ProjectsSettingsSet, "projects.settings.set"),
        (OpName::SettingsGet, "settings.get"),
        (OpName::SettingsSet, "settings.set"),
        (OpName::ModelsList, "models.list"),
        (OpName::ModesList, "modes.list"),
        (OpName::TemplatesList, "templates.list"),
        (OpName::KindsList, "kinds.list"),
        (OpName::KindsSave, "kinds.save"),
        (OpName::SnapshotGet, "snapshot.get"),
        (OpName::Subscribe, "subscribe"),
        (OpName::Unsubscribe, "unsubscribe"),
        (OpName::CommandsList, "commands.list"),
        (OpName::HistoryPage, "history.page"),
        (OpName::SubagentPage, "subagent.page"),
        (OpName::ImageGet, "image.get"),
        (OpName::ReportGet, "report.get"),
        (OpName::PluginsList, "plugins.list"),
        (OpName::PluginsInfo, "plugins.info"),
        (OpName::SkillsList, "skills.list"),
        (OpName::SkillsInfo, "skills.info"),
        (OpName::ItemSet, "item.set"),
        (OpName::SkillsPreview, "skills.preview"),
        (OpName::SkillsApply, "skills.apply"),
        (OpName::HiddenList, "hidden.list"),
        (OpName::SessionRemove, "session.remove"),
        (OpName::SessionUnhide, "session.unhide"),
        (OpName::GroupRemove, "group.remove"),
        (OpName::GroupUnhide, "group.unhide"),
    ];

    #[test]
    fn pos_e2_op_names_round_trip() {
        for w in [
            "projects.list",
            "projects.add",
            "projects.remove",
            "projects.settings.get",
            "projects.settings.set",
            "settings.get",
            "settings.set",
            "models.list",
            "modes.list",
            "templates.list",
            "kinds.list",
            "kinds.save",
        ] {
            assert_eq!(OpName::parse(w).map(OpName::as_str), Some(w));
        }
    }

    #[test]
    fn neg_e2_op_name_near_misses() {
        for w in [
            "projects.List",
            "projects",
            "projects.settings",
            "settings.get ",
            "kinds.delete",
            "command.list",
        ] {
            assert_eq!(OpName::parse(w), None, "{w}");
        }
    }

    #[test]
    fn neg_e3_op_name_near_misses() {
        for w in [
            "history",
            "history.pages",
            "skill.info",
            "Item.set",
            "group.hide",
            "usage",
            "usage.get",
        ] {
            assert_eq!(OpName::parse(w), None, "{w}");
        }
    }

    #[test]
    fn pos_op_names() {
        assert_eq!(OpName::parse("agent.spawn"), Some(OpName::AgentSpawn));
        assert_eq!(OpName::HookDeliver.as_str(), "hook.deliver");
    }

    #[test]
    fn pos_op_names_round_trip_every_op() {
        for (op, name) in ALL {
            assert_eq!(op.as_str(), name);
            assert_eq!(OpName::parse(name), Some(op));
        }
    }

    #[test]
    fn neg_unknown_op_name() {
        assert_eq!(OpName::parse("session.nope"), None);
        assert_eq!(OpName::parse("Hello"), None);
    }

    #[test]
    fn neg_op_name_is_matched_exactly() {
        for s in [
            "",
            " hello",
            "hello ",
            "agent.spawn\n",
            "AGENT.SPAWN",
            "agent_spawn",
            "agent.",
        ] {
            assert_eq!(OpName::parse(s), None, "{s:?}");
        }
    }
}
