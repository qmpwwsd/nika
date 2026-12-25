use std::sync::Arc;

use nika_platform::paths::{Paths, home_from_process_env};
use nika_platform::user::Owner;

use super::reading::{Reading, ReadingPorts, reading};
use super::{config, index};
use crate::features::projects::{OsFolders, Projects};
use crate::features::sessions::Sessions;
use crate::features::settings::{self, KindsFile, Lists, OsTemplates, SettingsService};
use crate::shared::clock::Clock;
use crate::shared::log::{HostLog, OnWriteFailed, write_failures};
use crate::{HostConfig, HostError};

/// The features a host's ops are answered by.
pub(super) struct Features {
    pub(super) projects: Arc<Projects>,
    pub(super) settings: Arc<SettingsService>,
    pub(super) lists: Arc<Lists>,
    pub(super) views: index::Views,
    /// `None` when there is no Claude folder to read.
    pub(super) reading: Option<Reading>,
}

/// Makes the [`Features`] of the host that has won its place.
///
/// # Errors
///
/// With `test-fakes`, the errors of listing the projects the host is started with.
#[cfg_attr(
    not(feature = "test-fakes"),
    expect(
        clippy::unnecessary_wraps,
        reason = "only a build with test-fakes lists projects at the start, which can fail"
    )
)]
pub(super) fn features(
    config: &HostConfig,
    sessions: &Arc<Sessions>,
    clock: &Arc<dyn Clock>,
    owner: &Owner,
    log: &Arc<HostLog>,
) -> Result<Features, HostError> {
    let (projects, settings) =
        config_features(&config.paths, owner.clone(), Arc::clone(clock), log);
    #[cfg(feature = "test-fakes")]
    config::seed(&config.seed_projects, &projects)?;
    let lists = settings_lists(
        &config.paths,
        owner.clone(),
        write_failures(Arc::clone(log)),
    );
    let views = index::views(config, sessions, &projects, &settings, clock, owner, log);
    let reading = reading(ReadingPorts {
        paths: config.paths.clone(),
        owner: owner.clone(),
        claude: views.claude.clone(),
        views: &views,
        projects: Arc::clone(&projects),
        settings: Arc::clone(&settings),
        clock: Arc::clone(clock),
        log: Arc::clone(log),
    });
    Ok(Features {
        projects,
        settings,
        lists,
        views,
        reading,
    })
}

/// The features over the store of `config.json`, which is read here for the first time. Both get
/// the same store: only it knows what its migration could not carry over.
pub(super) fn config_features(
    paths: &Paths,
    owner: Owner,
    clock: Arc<dyn Clock>,
    log: &Arc<HostLog>,
) -> (Arc<Projects>, Arc<SettingsService>) {
    let store = config::start(paths, owner, Arc::clone(&clock), log);
    let home = home_from_process_env().and_then(|home| home.into_os_string().into_string().ok());
    let settings = Arc::new(SettingsService::new(Arc::clone(&store)));
    let projects = Arc::new(Projects::new(store, Arc::new(OsFolders), clock, home));
    (projects, settings)
}

/// The lists of the Settings page over the files of `paths` that are `owner`'s.
pub(super) fn settings_lists(paths: &Paths, owner: Owner, on_failed: OnWriteFailed) -> Arc<Lists> {
    let templates = OsTemplates::new(paths.templates_dir(), owner.clone());
    settings::lists(templates, KindsFile::new(paths, owner, on_failed))
}
