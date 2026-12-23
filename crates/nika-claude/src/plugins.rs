//! The installed plugins, from `plugins/installed_plugins.json`: of each record only
//! `installPath`, `scope`, `version` and `projectPath` are read (rule 4).
//!
//! Both paths come from a file an agent can write, so a network path is refused from its text,
//! before anything asks the OS about it.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use nika_kernel::ids::PluginName;
use nika_kernel::text::clean;
use nika_kernel::view::{InstallScope, PluginRow};
use nika_platform::fsrules::{NameRules, check_built_path};
use nika_platform::paths::real_path;
use nika_platform::safe_read::read_bounded;
use nika_platform::user::Owner;
use serde_json::{Map, Value};

use crate::dirs::ClaudeDir;

mod info;
#[cfg(test)]
mod list_tests;

pub use self::info::{InfoError, ManifestRefusal, info};

/// The most bytes of the list.
const LIST_BYTES: u64 = 1024 * 1024;
/// The most plugins listed.
const PLUGINS_MAX: usize = 200;
/// The most install records looked at of one plugin.
const RECORDS_MAX: usize = 20;
/// The most characters of a version.
const VERSION_MAX: usize = 40;

/// The folder of an installed plugin.
#[derive(Clone, PartialEq, Eq)]
pub struct PluginFolder {
    /// The plugin.
    pub id: PluginName,
    /// Its real path, strictly inside `plugins/cache`.
    pub path: PathBuf,
}

/// The folder is not shown: no path goes into a log or an error.
impl fmt::Debug for PluginFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginFolder")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// The installed plugins, at most 200, by id without regard to case. `project` is the folder
/// asked about; a plugin with no usable record is left out.
#[must_use]
pub fn installed(dir: &ClaudeDir, owner: &Owner, project: Option<&Path>) -> Vec<PluginRow> {
    let list = read_list(dir, owner);
    let mut ids = ids(&list);
    ids.sort_by_cached_key(|(id, _)| (id.as_str().to_lowercase(), id.as_str().to_owned()));
    let mut here = Here::new(project);
    ids.into_iter()
        .filter_map(|(id, records)| row(id, records, &mut here))
        .take(PLUGINS_MAX)
        .collect()
}

/// The folder of each of the first 200 plugins by id: that of its first record whose
/// `installPath` leads strictly inside `plugins/cache`. A plugin with none is left out.
#[must_use]
pub fn folders(dir: &ClaudeDir, owner: &Owner) -> Vec<PluginFolder> {
    let Some(cache) = cache(dir) else {
        return Vec::new();
    };
    let list = read_list(dir, owner);
    let mut ids = ids(&list);
    ids.sort_by(|a, b| a.0.cmp(&b.0));
    ids.into_iter()
        .take(PLUGINS_MAX)
        .filter_map(|(id, records)| {
            let path = records.iter().take(RECORDS_MAX).find_map(|record| {
                let path = real_of(record.get("installPath")?.as_str()?)?;
                is_inside(&path, &cache).then_some(path)
            })?;
            Some(PluginFolder { id, path })
        })
        .collect()
}

/// The real path of `plugins/cache`.
pub(crate) fn cache(dir: &ClaudeDir) -> Option<PathBuf> {
    real_path(&dir.plugins().join("cache")).ok()
}

/// `path` is below `root` and not `root` itself, part by part; both are real paths.
pub(crate) fn is_inside(path: &Path, root: &Path) -> bool {
    path != root && path.starts_with(root)
}

/// The real path of an absolute path a file names.
fn real_of(path: &str) -> Option<PathBuf> {
    check_built_path(path, NameRules::HOST).ok()?;
    let path = Path::new(path);
    path.is_absolute().then(|| real_path(path).ok())?
}

/// The `plugins` object of the list; empty when the list is missing, unsafe, too large or no
/// object.
fn read_list(dir: &ClaudeDir, owner: &Owner) -> Map<String, Value> {
    let path = dir.plugins().join("installed_plugins.json");
    let plugins = read_bounded(&path, LIST_BYTES, owner)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|mut list| list.get_mut("plugins").map(Value::take));
    match plugins {
        Some(Value::Object(plugins)) => plugins,
        _ => Map::new(),
    }
}

/// The plugins of the list with a name that holds and a list of records.
fn ids(list: &Map<String, Value>) -> Vec<(PluginName, &[Value])> {
    list.iter()
        .filter_map(|(id, records)| {
            let id = PluginName::parse(id).ok()?;
            Some((id, records.as_array()?.as_slice()))
        })
        .collect()
}

/// Says whether a record's `projectPath` is the project asked about.
struct Here {
    project: Option<PathBuf>,
    /// Each distinct path is resolved once.
    reals: HashMap<String, Option<PathBuf>>,
}

impl Here {
    fn new(project: Option<&Path>) -> Self {
        Self {
            project: project.and_then(|path| real_path(path).ok()),
            reals: HashMap::new(),
        }
    }

    fn is(&mut self, path: &str) -> bool {
        let Some(project) = &self.project else {
            return false;
        };
        if Path::new(path) == project {
            return true;
        }
        let real = self
            .reals
            .entry(path.to_owned())
            .or_insert_with(|| real_of(path));
        real.as_ref() == Some(project)
    }
}

/// The version a record gives, which may be none.
struct Version(Option<String>);

/// The versions of the records of one plugin, the first of each that has one; `None` for a kind
/// with no record.
#[derive(Default)]
struct Versions {
    in_local: Option<Version>,
    project: Option<Version>,
    user: Option<Version>,
    first: Option<Version>,
}

fn keep(slot: &mut Option<Version>, version: Option<&String>) {
    let kept = slot.take().and_then(|kept| kept.0);
    *slot = Some(Version(kept.or_else(|| version.cloned())));
}

/// The row of one plugin; `None` when no record is usable.
fn row(id: PluginName, records: &[Value], here: &mut Here) -> Option<PluginRow> {
    let mut versions = Versions::default();
    let mut other = false;
    for record in records.iter().take(RECORDS_MAX) {
        let text = |field: &str| record.get(field).and_then(Value::as_str);
        let version = text("version").and_then(|v| clean(v, VERSION_MAX));
        let slot = match text("scope") {
            Some("user") => Some(&mut versions.user),
            Some(scope @ ("project" | "local")) => {
                let Some(path) = text("projectPath") else {
                    continue;
                };
                if !here.is(path) {
                    other = true;
                    None
                } else if scope == "local" {
                    Some(&mut versions.in_local)
                } else {
                    Some(&mut versions.project)
                }
            }
            _ => continue,
        };
        if let Some(slot) = slot {
            keep(slot, version.as_ref());
        }
        versions.first.get_or_insert(Version(version));
    }
    let Versions {
        in_local,
        project,
        user,
        first,
    } = versions;
    let first = first?.0;
    let scope = if in_local.is_some() {
        Some(InstallScope::Local)
    } else {
        project.is_some().then_some(InstallScope::Project)
    };
    let is_user = user.is_some();
    Some(PluginRow {
        id,
        version: in_local.or(project).or(user).map_or(first, |kept| kept.0),
        user: is_user,
        here: scope,
        other,
    })
}
