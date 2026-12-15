//! Supply-chain checks (S21): no HTTP or TLS client crate in the lock, `fake-claude` only as a
//! dev-dependency, and `test-fakes` neither a default feature nor turned on by a shipped
//! dependency.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use nika_platform::testing::TempDir;

use crate::rules::{Violation, violation};
use crate::{rules_hit, scan, workspace_root, write};

/// HTTP clients and TLS stacks, by exact package name. None may be in the lock.
pub(crate) const NETWORK_CRATES: &[&str] = &[
    "reqwest",
    "hyper",
    "hyper-util",
    "h2",
    "h3",
    "ureq",
    "isahc",
    "curl",
    "curl-sys",
    "attohttpc",
    "surf",
    "minreq",
    "rustls",
    "rustls-webpki",
    "rustls-native-certs",
    "webpki-roots",
    "native-tls",
    "tokio-rustls",
    "tokio-native-tls",
    "openssl",
    "openssl-sys",
    "boring",
    "boring-sys",
];

/// One violation for every package of a `Cargo.lock` text that [`NETWORK_CRATES`] names.
pub(crate) fn check_lock(lock_text: &str) -> Vec<Violation> {
    let mut out = Vec::new();
    for (n, line) in lock_text.lines().enumerate() {
        let quoted = line.strip_prefix("name = \"");
        let name = quoted.and_then(|rest| rest.strip_suffix('"'));
        if let Some(name) = name.filter(|name| NETWORK_CRATES.contains(name)) {
            let file = Path::new("Cargo.lock");
            out.push(violation(file, n + 1, "no-network-crate", name));
        }
    }
    out
}

/// Every `crates/*/Cargo.toml` below `root`, sorted.
fn manifests(root: &Path) -> Vec<PathBuf> {
    let crates = root.join("crates");
    let is_manifest = |path: &PathBuf| {
        path.ends_with("Cargo.toml") && path.parent().and_then(Path::parent) == Some(&crates)
    };
    scan::files(&crates)
        .into_iter()
        .filter(is_manifest)
        .collect()
}

/// `fake-claude` is a dev-dependency only and `test-fakes` stays out of shipped builds, in the
/// workspace's manifest and in every crate's below `root`.
pub(crate) fn check_manifests(root: &Path) -> Vec<Violation> {
    // Any crate may take a shared dependency of the workspace, with the features it turns on.
    let workspace = fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    let mut out = fakes_in_dependencies(Path::new("Cargo.toml"), &entries(&workspace));
    for path in manifests(root) {
        // A manifest that cannot be read has no lints table, which `rules` reports.
        let text = fs::read_to_string(&path).unwrap_or_default();
        let file = path.strip_prefix(root).unwrap_or(&path);
        out.extend(check_manifest(file, &text));
    }
    out
}

/// The violations of one crate's manifest.
fn check_manifest(file: &Path, text: &str) -> Vec<Violation> {
    let mut out = Vec::new();
    for (line, table, code) in lines(text) {
        if let Some((false, named)) = dependency_table(table)
            && declared(code, named) == Some("fake-claude")
        {
            out.push(violation(file, line, "fake-claude-dev-only", code));
        }
    }
    let entries = entries(text);
    out.extend(fakes_in_dependencies(file, &entries));
    out.extend(fakes_in_default(file, &entries));
    out
}

/// `test-fakes` turned on by a dependency that is not a dev-dependency.
fn fakes_in_dependencies(file: &Path, entries: &[Entry<'_>]) -> Vec<Violation> {
    let shipped = |e: &&Entry<'_>| matches!(dependency_table(e.table), Some((false, _)));
    let found = entries.iter().filter(shipped);
    found
        .filter(|e| is_test_fakes(e.value))
        .map(|e| violation(file, e.line, "test-fakes-dev-only", e.value))
        .collect()
}

/// `test-fakes` in `default`, directly or through other features of the crate.
fn fakes_in_default(file: &Path, entries: &[Entry<'_>]) -> Vec<Violation> {
    let mut out = Vec::new();
    // `default` and what it turns on, each walked once, so a cycle ends.
    let mut reached = vec!["default"];
    let mut at = 0;
    while let Some(&feature) = reached.get(at) {
        at += 1;
        let listed = |e: &&Entry<'_>| e.table == "features" && e.list == feature;
        for e in entries.iter().filter(listed) {
            if is_test_fakes(e.value) {
                out.push(violation(file, e.line, "test-fakes-not-default", e.value));
            } else if !reached.contains(&e.value) {
                reached.push(e.value);
            }
        }
    }
    out
}

/// `test-fakes`, or another crate's as `<crate>/test-fakes`.
fn is_test_fakes(feature: &str) -> bool {
    feature.rsplit('/').next() == Some("test-fakes")
}

/// Every line of a manifest with its number and the name of its table, comments cut off.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str, &str)> {
    let code = text.lines().map(|line| line.split('#').next());
    (1..).zip(code).scan("", |table, (n, line)| {
        let line = line.unwrap_or_default().trim();
        if let Some(header) = line.strip_prefix('[') {
            *table = header.trim_end_matches(']');
        }
        Some((n, *table, line))
    })
}

/// One string of a list that can turn features on.
struct Entry<'a> {
    line: usize,
    table: &'a str,
    /// The feature that lists it in `[features]`; `features` for a dependency.
    list: &'a str,
    value: &'a str,
}

/// The strings of every list in `[features]` and of every `features = [...]` of a dependency. A
/// list may run over several lines.
fn entries(text: &str) -> Vec<Entry<'_>> {
    let mut out = Vec::new();
    // The list that a line above opened and no `]` has closed.
    let mut open = None;
    for (line, table, code) in lines(text) {
        let started = open.map(|list| (list, code));
        let Some((list, rest)) = started.or_else(|| opened(table, code)) else {
            continue;
        };
        let closed = rest.split_once(']');
        let inside = closed.map_or(rest, |(inside, _)| inside);
        let values = inside.split(',').map(unquoted).filter(|v| !v.is_empty());
        out.extend(values.map(|value| Entry {
            line,
            table,
            list,
            value,
        }));
        open = closed.is_none().then_some(list);
    }
    out
}

/// The list that a line opens: its name and the text after the `[`.
fn opened<'a>(table: &str, line: &'a str) -> Option<(&'a str, &'a str)> {
    if table == "features" {
        let (name, value) = line.split_once('=')?;
        return Some((unquoted(name), value.trim_start().strip_prefix('[')?));
    }
    // A dependency's `features = [`, also in an inline table or as a dotted key.
    line.match_indices('[').find_map(|(at, _)| {
        let before = line[..at].trim_end().strip_suffix('=')?;
        let key = unquoted(before.rsplit(['{', ',', '.']).next()?);
        (key == "features").then(|| (key, &line[at + 1..]))
    })
}

/// `value` without the spaces and quotes around it.
fn unquoted(value: &str) -> &str {
    value.trim().trim_matches(['"', '\''])
}

/// For a table of dependencies: whether they are dev-dependencies, and the dependency that a
/// `[dependencies.<name>]` header names. Such a table may also sit below `target.<spec>.` or be
/// the workspace's.
fn dependency_table(table: &str) -> Option<(bool, Option<&str>)> {
    const KINDS: [&str; 3] = ["dependencies", "build-dependencies", "dev-dependencies"];
    let parts: Vec<&str> = table.split('.').map(unquoted).collect();
    let at = parts.iter().position(|part| KINDS.contains(part))?;
    (at == 0 || matches!(parts[0], "target" | "workspace"))
        .then(|| (parts[at] == "dev-dependencies", parts.get(at + 1).copied()))
}

/// The package that a line of a dependency table declares, `named` being the dependency of the
/// table's header.
fn declared<'a>(line: &'a str, named: Option<&'a str>) -> Option<&'a str> {
    let package = line.split(['{', ',', '}']).find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        // The key may be dotted: `<name>.package = "…"`.
        (unquoted(key).rsplit('.').next() == Some("package")).then(|| unquoted(value))
    });
    match named {
        // The header declares the dependency; a `package` line below it renames it.
        Some(name) if line.starts_with('[') => Some(name),
        Some(_) => package,
        None => package.or_else(|| line.split(['=', '.']).next().map(unquoted)),
    }
}

/// The text of `rel` below the real workspace root, empty when it cannot be read.
fn read(rel: &str) -> String {
    fs::read_to_string(workspace_root().join(rel)).unwrap_or_default()
}

/// The violations of a synthetic workspace with one crate per manifest: `x0`, `x1`, …
fn check(texts: &[&str]) -> io::Result<Vec<Violation>> {
    let dir = TempDir::new()?;
    for (n, text) in texts.iter().enumerate() {
        write(dir.path(), &format!("crates/x{n}/Cargo.toml"), text)?;
    }
    Ok(check_manifests(dir.path()))
}

#[test]
fn pos_root_lock_has_no_http_or_tls_client() {
    let lock = read("Cargo.lock");
    // An unreadable lock would pass with nothing to check.
    assert!(lock.contains("name = \"nika-host\""));
    let v = check_lock(&lock);
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_each_network_crate_in_a_lock_is_reported() {
    for name in NETWORK_CRATES {
        let lock = format!("[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\n");
        let v = check_lock(&lock);
        assert_eq!(rules_hit(&v), ["no-network-crate"], "{name}");
        assert_eq!((v[0].line, v[0].detail.as_str()), (2, *name));
    }
}

#[test]
fn pos_a_name_that_only_contains_a_listed_name_passes() {
    let lock = "[[package]]\nname = \"hyperlink\"\n[[package]]\nname = \"curly\"\n";
    let v = check_lock(lock);
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_fake_claude_as_a_normal_or_build_dependency() {
    let v = check(&[
        "[dependencies]\nfake-claude = { path = \"../fake-claude\" }\n",
        "[build-dependencies]\nfake-claude = { path = \"../fake-claude\" }\n",
    ])
    .unwrap();
    assert_eq!(rules_hit(&v), ["fake-claude-dev-only"; 2]);
}

#[test]
fn neg_every_form_of_a_fake_claude_dependency_outside_dev() {
    let forms = [
        "[dependencies]\n\"fake-claude\" = { path = \"../fake-claude\" }\n",
        "[dependencies] # shipped\nfake-claude.workspace = true\n",
        "[dependencies]\nrenamed = { package = \"fake-claude\", path = \"../fake-claude\" }\n",
        "[dependencies.fake-claude]\nworkspace = true\n",
        "[dependencies.renamed]\npackage = \"fake-claude\"\n",
        "[dependencies]\nrenamed.package = \"fake-claude\"\nrenamed.path = \"../fake-claude\"\n",
        "[build-dependencies.fake-claude]\nworkspace = true\n",
        "[target.'cfg(unix)'.dependencies]\nfake-claude = { workspace = true }\n",
        "[target.'thumbv8m.main-none-eabi'.build-dependencies.fake-claude]\nworkspace = true\n",
    ];
    for form in forms {
        let v = check(&[form]).unwrap();
        assert_eq!(rules_hit(&v), ["fake-claude-dev-only"], "{form}");
    }
}

#[test]
fn pos_fake_claude_in_dev_dependencies_passes() {
    let v = check(&[
        "[dev-dependencies]\nfake-claude.workspace = true\n",
        "[dev-dependencies.fake-claude]\nworkspace = true\n",
        "[target.'cfg(unix)'.dev-dependencies]\nfake-claude = { workspace = true }\n",
        "[target.'cfg(unix)'.dev-dependencies.fake-claude]\nworkspace = true\n",
        // Metadata is not a dependency table, whatever its last part is called.
        "[package.metadata.demo.dependencies]\nfake-claude = \"1\"\n",
        // Not the dependency: a crate's own name, a longer name and a feature of that name.
        "[package]\nname = \"fake-claude\"\n[dependencies]\nfake-claude-x = \"1\"\n\
         [features]\nfake-claude = []\n",
    ])
    .unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_test_fakes_in_default_features() {
    let v = check(&["[features]\ndefault = [\"test-fakes\"]\n"]).unwrap();
    assert_eq!(rules_hit(&v), ["test-fakes-not-default"]);
}

#[test]
fn neg_test_fakes_forwarded_on_a_later_line_of_default() {
    let manifest =
        "[features]\ndefault = [\n  \"fast\", # see [1]\n  \"nika-host/test-fakes\",\n]\n";
    let v = check(&[manifest]).unwrap();
    assert_eq!(rules_hit(&v), ["test-fakes-not-default"]);
    assert_eq!(v[0].line, 4);
}

#[test]
fn neg_test_fakes_reached_through_other_features() {
    let chains = [
        (
            "[features]\ndefault = [\"demo\"]\ndemo = [\"test-fakes\"]\n",
            3,
        ),
        // A cycle on the way is walked once.
        (
            "[features]\ndefault = [\"a\"]\na = [\"b\"]\nb = [\"a\", \"test-fakes\"]\n",
            4,
        ),
    ];
    for (manifest, line) in chains {
        let v = check(&[manifest]).unwrap();
        assert_eq!(rules_hit(&v), ["test-fakes-not-default"], "{manifest}");
        assert_eq!(v[0].line, line);
    }
}

/// A dependency entry that turns on another crate's fakes.
const WITH_FAKES: &str = "nika-platform = { workspace = true, features = [\"test-fakes\"] }\n";

#[test]
fn neg_test_fakes_on_a_normal_dependency() {
    let v = check(&[&format!("[dependencies]\n{WITH_FAKES}")]).unwrap();
    assert_eq!(rules_hit(&v), ["test-fakes-dev-only"]);
    assert_eq!(v[0].line, 2);
}

#[test]
fn neg_test_fakes_on_a_build_dependency() {
    let v = check(&[&format!("[build-dependencies]\n{WITH_FAKES}")]).unwrap();
    assert_eq!(rules_hit(&v), ["test-fakes-dev-only"]);
}

#[test]
fn neg_test_fakes_on_a_workspace_dependency() {
    let manifests = [
        format!("[workspace.dependencies]\n{WITH_FAKES}"),
        "[workspace.dependencies.nika-platform]\nfeatures = [\"test-fakes\"]\n".to_owned(),
    ];
    for manifest in manifests {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "Cargo.toml", &manifest).unwrap();
        let v = check_manifests(dir.path());
        assert_eq!(rules_hit(&v), ["test-fakes-dev-only"], "{manifest}");
        assert_eq!(
            (v[0].file.as_path(), v[0].line),
            (Path::new("Cargo.toml"), 2)
        );
    }
}

#[test]
fn neg_every_form_of_a_dependency_feature_outside_dev() {
    let forms = [
        "[dependencies.nika-platform]\nfeatures = [\n  \"test-fakes\",\n]\n",
        "[dependencies]\nnika-platform.features = [\"nika-kernel/test-fakes\"]\n",
        "[target.'cfg(unix)'.dependencies]\n\
         nika-platform = { workspace = true, features = [\"a\", \"test-fakes\"] }\n",
        "[dependencies]\n\
         nika-platform = { default-features = false, features = [\"test-fakes\"] }\n",
    ];
    for form in forms {
        let v = check(&[form]).unwrap();
        assert_eq!(rules_hit(&v), ["test-fakes-dev-only"], "{form}");
    }
}

#[test]
fn pos_test_fakes_on_a_dev_dependency_or_in_a_forwarding_feature_passes() {
    let forward = "[features]\ntest-fakes = [\"nika-platform/test-fakes\"]\n";
    let v = check(&[
        &format!("[dev-dependencies]\n{WITH_FAKES}{forward}"),
        "[target.'cfg(unix)'.dev-dependencies.nika-platform]\nfeatures = [\n  \"test-fakes\",\n]\n",
    ])
    .unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn pos_test_fakes_outside_default_passes() {
    let manifest = "[features]\ndefault = [\n  \"fast\",\n]\nfast = []\ntest-fakes = []\n\
                    demo = [\n  \"test-fakes\",\n]\n[dependencies]\n\
                    nika-host = { workspace = true, default-features = false }\n\
                    [dev-dependencies]\n\
                    nika-platform = { workspace = true, features = [\"test-fakes\"] }\n\
                    [package.metadata.demo]\ndefault = [\"test-fakes\"]\n";
    let v = check(&[manifest]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn pos_real_manifests_pass() {
    let root = workspace_root();
    // A wrong root would pass with nothing to check.
    assert!(manifests(&root).len() >= 8);
    let v = check_manifests(&root);
    assert!(v.is_empty(), "{v:#?}");
}
