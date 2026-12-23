//! The installed plugins, from `plugins/installed_plugins.json`: of each record only
//! `installPath`, `scope`, `version` and `projectPath` are read (rule 4).
//!
//! Both paths come from a file an agent can write, so a network path is refused from its text,
//! before anything asks the OS about it.

use std::collections::HashMap;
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

/// The most bytes of the list.
const LIST_BYTES: u64 = 1024 * 1024;
/// The most plugins listed.
const PLUGINS_MAX: usize = 200;
/// The most install records looked at of one plugin.
const RECORDS_MAX: usize = 20;
/// The most characters of a version.
const VERSION_MAX: usize = 40;

/// The folder of an installed plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginFolder {
    /// The plugin.
    pub id: PluginName,
    /// Its real path, strictly inside `plugins/cache`.
    pub path: PathBuf,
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use nika_platform::paths::real_path;
    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;
    use serde_json::{Map, Value, json};

    use super::*;
    use crate::testing::ClaudeFixture;

    fn list(claude: &ClaudeFixture, plugins: &Value) {
        let text = json!({"version": 2, "plugins": plugins}).to_string();
        claude.raw("plugins/installed_plugins.json", text.as_bytes());
    }

    fn rows(claude: &ClaudeFixture, project: Option<&Path>) -> Vec<PluginRow> {
        installed(&claude.dir(), &current_owner().unwrap(), project)
    }

    fn row(id: &str, version: Option<&str>) -> PluginRow {
        PluginRow {
            id: PluginName::parse(id).unwrap(),
            version: version.map(str::to_owned),
            user: false,
            here: None,
            other: false,
        }
    }

    #[test]
    fn pos_installed_rows() {
        let claude = ClaudeFixture::new();
        let tmp = TempDir::new().unwrap();
        let project = real_path(tmp.path()).unwrap();
        // Another spelling of the project's folder.
        let dotted = format!("{}/.", project.display());
        let elsewhere = claude.root().join("elsewhere");
        let long = "x".repeat(50);
        list(
            &claude,
            &json!({
                "b@m": [{"scope": "user", "version": "1"}],
                "a@m": [
                    {"scope": "project", "projectPath": project, "version": "p"},
                    {"scope": "local", "projectPath": dotted, "version": "l"},
                    {"scope": "user", "version": "u"},
                ],
                "C@m": [{"scope": "local", "projectPath": elsewhere, "version": long}],
                "d@m": [{"scope": "project", "projectPath": project}],
                "e@m": [{"scope": "other"}, {"scope": "project"}, 1],
                "bad name": [{"scope": "user"}],
                "f@m": {"scope": "user"},
            }),
        );

        let here = rows(&claude, Some(&project));

        let expected = [
            PluginRow {
                user: true,
                here: Some(InstallScope::Local),
                ..row("a@m", Some("l"))
            },
            PluginRow {
                user: true,
                ..row("b@m", Some("1"))
            },
            PluginRow {
                other: true,
                ..row("C@m", Some(&long[..40]))
            },
            PluginRow {
                here: Some(InstallScope::Project),
                ..row("d@m", None)
            },
        ];
        assert_eq!(here, expected);
        let without = rows(&claude, None);
        assert_eq!((without[0].here, without[0].other), (None, true));
        assert_eq!(without[0].version.as_deref(), Some("u"));
    }

    #[test]
    fn neg_the_records_and_names_are_bounded() {
        let claude = ClaudeFixture::new();
        let mut records: Vec<Value> = (0..20).map(|_| json!({"scope": "none"})).collect();
        records.push(json!({"scope": "user"}));
        list(&claude, &json!({"late@m": records}));
        assert_eq!(rows(&claude, None), []);

        let many: Map<String, Value> = (0..205)
            .map(|n| (format!("p{n:03}@m"), json!([{"scope": "user"}])))
            .collect();
        list(&claude, &Value::Object(many));
        let found = rows(&claude, None);
        assert_eq!(found.len(), 200);
        assert_eq!(found[199].id.as_str(), "p199@m");

        // Over 1 MiB, not a regular file, missing: nothing.
        let big = format!("{{\"plugins\": {{}}, \"x\": \"{}\"}}", "x".repeat(1 << 20));
        claude.raw("plugins/installed_plugins.json", big.as_bytes());
        assert_eq!(rows(&claude, None), []);
        assert_eq!(rows(&ClaudeFixture::new(), None), []);
    }

    #[test]
    fn neg_a_plugin_folder_outside_the_cache_is_not_read() {
        let claude = ClaudeFixture::new();
        let outside = TempDir::new().unwrap();
        let cache = claude.root().join("plugins/cache");
        let beside = claude.root().join("plugins/cache2/x");
        let good = cache.join("m/good/1");
        for dir in [&good, &beside] {
            fs::create_dir_all(dir).unwrap();
        }
        let record = |path: &Path| json!({"installPath": path});
        #[cfg_attr(
            not(unix),
            expect(unused_mut, reason = "only Unix adds a link to the list")
        )]
        let mut plugins = json!({
            "a@m": [record(outside.path())],
            "b@m": [record(&cache)],
            "c@m": [record(&beside)],
            "d@m": [record(Path::new("plugins/cache/m/good/1"))],
            "e@m": [{"installPath": 1}, record(&cache.join("gone"))],
            "good@m": [record(outside.path()), record(&good)],
        });
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.path(), cache.join("out")).unwrap();
            plugins["f@m"] = json!([record(&cache.join("out"))]);
        }
        list(&claude, &plugins);

        let found = folders(&claude.dir(), &current_owner().unwrap());

        assert_eq!(
            found,
            [PluginFolder {
                id: PluginName::parse("good@m").unwrap(),
                path: real_path(&good).unwrap(),
            }]
        );
    }
}
