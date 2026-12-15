//! Supply-chain checks (S21): no HTTP or TLS client crate in the lock, `fake-claude` only as a
//! dev-dependency, and `test-fakes` neither a default feature nor turned on by a shipped
//! dependency.

use std::fs;
use std::path::{Path, PathBuf};

use crate::manifest::{Entry, declared, dependency_table, entries, lines};
use crate::rules::{Violation, violation};
use crate::scan;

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
pub(crate) fn manifests(root: &Path) -> Vec<PathBuf> {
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
