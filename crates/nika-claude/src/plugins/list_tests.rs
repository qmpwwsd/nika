//! Tests of the list of installed plugins and of their folders.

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

/// A project folder and a link to it, both in a temp folder.
#[cfg(unix)]
fn linked_project(tmp: &TempDir) -> (PathBuf, PathBuf) {
    let project = tmp.path().join("project");
    fs::create_dir(&project).unwrap();
    let project = real_path(&project).unwrap();
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&project, &link).unwrap();
    (project, link)
}

#[cfg(unix)]
#[test]
fn pos_a_record_that_names_the_project_through_a_link_is_here() {
    let claude = ClaudeFixture::new();
    let tmp = TempDir::new().unwrap();
    let (project, link) = linked_project(&tmp);
    list(
        &claude,
        &json!({"a@m": [{"scope": "local", "projectPath": link}]}),
    );

    let found = rows(&claude, Some(&project));

    assert_eq!(found[0].here, Some(InstallScope::Local));
}

#[cfg(unix)]
#[test]
fn pos_a_project_asked_about_through_a_link_is_here() {
    let claude = ClaudeFixture::new();
    let tmp = TempDir::new().unwrap();
    let (project, link) = linked_project(&tmp);
    list(
        &claude,
        &json!({"a@m": [{"scope": "project", "projectPath": project}]}),
    );

    let found = rows(&claude, Some(&link));

    assert_eq!(found[0].here, Some(InstallScope::Project));
}

#[test]
fn neg_a_plugin_folder_shows_no_path() {
    let folder = PluginFolder {
        id: PluginName::parse("p@m").unwrap(),
        path: PathBuf::from("MARKER"),
    };

    let shown = format!("{folder:?}");

    assert!(
        shown.contains("p@m") && !shown.contains("MARKER"),
        "{shown}"
    );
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
