//! The pages of history, the commands, the plugins and skills, the removed list and the usage
//! totals of a host: the services over Claude's folder and the ops the app asks them by.

use std::sync::Arc;

use nika_claude::dirs::ClaudeDir;
use nika_platform::paths::Paths;
use nika_platform::user::Owner;

use super::index::Views;
use crate::features::extensions::{self, ClaudeLibrary, ExtensionsService, OsProjectFiles};
use crate::features::hidden::{self, HiddenService};
use crate::features::projects::Projects;
use crate::features::read::{
    self, ClaudeTranscripts, ClaudeUsage, NoRecords, OsLedgers, ReadService, UsageService,
};
use crate::features::settings::{self, ClaudeCommands, CommandsService, SettingsService};
use crate::shared::clock::Clock;
use crate::shared::log::HostLog;
use crate::shared::optable::OpTable;

/// The services of one host: one history reader, one library of plugins and skills, one scan of
/// commands, one keeper of the usage ledgers, and the removed list of [`Views`].
pub(super) struct Reading {
    read: Arc<ReadService>,
    commands: Arc<CommandsService>,
    extensions: Arc<ExtensionsService>,
    hidden: Arc<HiddenService>,
    usage: Arc<UsageService>,
}

/// What [`reading`] is made of.
pub(super) struct ReadingPorts<'a> {
    pub(super) paths: Paths,
    pub(super) owner: Owner,
    /// Claude's folder; `None` when there is no home to hold one.
    pub(super) claude: Option<ClaudeDir>,
    pub(super) views: &'a Views,
    pub(super) projects: Arc<Projects>,
    pub(super) settings: Arc<SettingsService>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) log: Arc<HostLog>,
}

/// The reading of a host; `None` without Claude's folder, and then it has none of these ops.
pub(super) fn reading(ports: ReadingPorts<'_>) -> Option<Reading> {
    let ReadingPorts {
        paths,
        owner,
        claude,
        views,
        projects,
        settings,
        clock,
        log,
    } = ports;
    let claude = claude?;
    let usage = UsageService::new(
        Arc::clone(&views.index),
        Arc::clone(&projects),
        Arc::new(ClaudeUsage::new(owner.clone())),
        Arc::new(OsLedgers::new(&paths, owner.clone())),
        Arc::clone(&clock),
    )
    .with_records(Arc::new(NoRecords));
    usage.warning_to(log);
    let transcripts = Arc::new(ClaudeTranscripts::new(owner.clone()));
    let read = ReadService::new(Arc::clone(&views.index), transcripts, Arc::clone(&clock));
    let scan = ClaudeCommands::new(claude.clone(), owner.clone(), Arc::clone(&clock));
    let commands =
        CommandsService::new(Arc::new(scan), Arc::clone(&projects), Arc::clone(&settings));
    let library = ClaudeLibrary::new(claude, owner.clone());
    let files = OsProjectFiles::new(paths, owner, clock);
    let extensions = ExtensionsService::new(Arc::new(library), projects, settings, Arc::new(files));
    Some(Reading {
        read: Arc::new(read),
        commands: Arc::new(commands),
        extensions: Arc::new(extensions),
        hidden: Arc::clone(&views.hidden),
        usage: Arc::new(usage),
    })
}

impl Reading {
    /// Adds the ops of these services to `table`.
    pub(super) fn register(&self, table: OpTable) -> OpTable {
        let table = read::register(table, &self.read);
        let table = settings::register_commands(table, &self.commands);
        let table = extensions::register(table, &self.extensions);
        let table = read::register_usage(table, &self.usage);
        hidden::register(table, &self.hidden)
    }
}
