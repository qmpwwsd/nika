//! Supply-chain checks (S21): no HTTP or TLS client crate in the lock, `fake-claude` only as a
//! dev-dependency or as the optional dependency of `nika-cli` that only `test-fakes` turns on, and
//! `test-fakes` neither a default feature nor turned on by a shipped dependency. Release builds
//! unwind, and the screen parser is built without `std`.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::manifest::{Entry, declared, dependency_table, entries, lines, unquoted};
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

/// `fake-claude` stays out of shipped builds and `test-fakes` too, in the workspace's manifest and
/// in every crate's below `root`.
pub(crate) fn check_manifests(root: &Path) -> Vec<Violation> {
    // Any crate may take a shared dependency of the workspace, with the features it turns on.
    let workspace = fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    let mut out = fakes_in_dependencies(Path::new("Cargo.toml"), &entries(&workspace));
    out.extend(std_in_screen_parser(Path::new("Cargo.toml"), &workspace));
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
    // The line of the one dependency that may carry `fake-claude` outside dev-dependencies.
    let mut optional = None;
    for (line, table, code) in lines(text) {
        if let Some((false, named)) = dependency_table(table)
            && declared(code, named) == Some("fake-claude")
        {
            if is_cli(file) && is_optional_line(table, code) {
                optional = Some(line);
            } else {
                out.push(violation(file, line, "fake-claude-dev-only", code));
            }
        }
    }
    let entries = entries(text);
    out.extend(fake_claude_features(file, optional, &entries));
    out.extend(fakes_in_dependencies(file, &entries));
    out.extend(fakes_in_default(file, &entries));
    out.extend(std_in_screen_parser(file, text));
    out
}

/// The root manifest must make release builds unwind: a panic in a screen parser is caught and
/// marks one agent only.
pub(crate) fn check_profile(text: &str) -> Vec<Violation> {
    let unwinds = lines(text).any(|(_, table, code)| {
        table == "profile.release" && code.replace(' ', "") == "panic=\"unwind\""
    });
    if unwinds {
        return Vec::new();
    }
    let detail = "no `panic = \"unwind\"` in [profile.release]";
    vec![violation(
        Path::new("Cargo.toml"),
        1,
        "release-unwind",
        detail,
    )]
}

/// One dependency as a manifest declares it: a line, or the whole of a `[dependencies.<name>]`
/// table.
struct Declaration<'a> {
    line: usize,
    table: &'a str,
    name: &'a str,
    /// Its lines, without spaces.
    code: String,
}

/// Every dependency declaration of a manifest.
fn declarations(text: &str) -> Vec<Declaration<'_>> {
    let mut out: Vec<Declaration<'_>> = Vec::new();
    for (line, table, code) in lines(text) {
        let Some((_, named)) = dependency_table(table) else {
            continue;
        };
        let compact = code.replace(' ', "");
        let package = declared(code, named);
        match out
            .last_mut()
            .filter(|d| named.is_some() && d.table == table)
        {
            Some(last) => {
                last.name = package
                    .filter(|_| !code.starts_with('['))
                    .unwrap_or(last.name);
                last.code.push_str(&compact);
            }
            None => out.extend(package.map(|name| Declaration {
                line,
                table,
                name,
                code: compact,
            })),
        }
    }
    out
}

/// `vt100` with its defaults or a feature, and `vte` by name. With `std`, `vte` keeps an OSC that
/// never ends in memory without a limit. Only `vt100` brings `vte` in, so the manifests decide.
fn std_in_screen_parser(file: &Path, text: &str) -> Vec<Violation> {
    let without_std = |code: &str| {
        let inherited = code.contains("workspace=true");
        let off = code.contains("default-features=false");
        let on = code.contains("default-features=true");
        let features = code.replace("default-features", "").contains("features");
        (inherited || off) && !on && !features
    };
    let declared = declarations(text)
        .into_iter()
        .filter(|d| d.name == "vte" || (d.name == "vt100" && !without_std(&d.code)))
        .map(|d| (d.line, d.name));
    let turned_on = entries(text)
        .into_iter()
        .filter(|e| e.table == "features")
        .filter(|e| {
            e.value.split_once('/').is_some_and(|(package, _)| {
                matches!(package.trim_end_matches('?'), "vt100" | "vte")
            })
        })
        .map(|e| (e.line, e.value));
    declared
        .chain(turned_on)
        .map(|(line, detail)| violation(file, line, "vt100-no-std", detail))
        .collect()
}

/// The manifest is `nika-cli`'s, the only crate that may carry `fake-claude` as an optional
/// dependency.
fn is_cli(file: &Path) -> bool {
    file.parent().and_then(Path::file_name) == Some(OsStr::new("nika-cli"))
}

/// A line of `[dependencies]` that is `fake-claude = { …, optional = true }` under its own name:
/// the one form that is allowed. A table of its own, a rename and a target table are not.
fn is_optional_line(table: &str, code: &str) -> bool {
    let key = code.split('=').next().map(unquoted);
    let compact = code.replace(' ', "");
    table == "dependencies"
        && key == Some("fake-claude")
        && compact.contains("optional=true")
        && !compact.contains("package=")
}

/// The feature entries that turn on `fake-claude`: only `dep:fake-claude` in `test-fakes`, and
/// only for the optional dependency of `nika-cli`. Without any `dep:` entry cargo adds an implicit
/// feature `fake-claude`, which `--features` could turn on in a shipped build.
fn fake_claude_features(
    file: &Path,
    optional: Option<usize>,
    entries: &[Entry<'_>],
) -> Vec<Violation> {
    let named = |e: &&Entry<'_>| e.table == "features" && names_fake_claude(e.value);
    let allowed = |e: &Entry<'_>| {
        optional.is_some() && e.list == "test-fakes" && e.value == "dep:fake-claude"
    };
    let mut out: Vec<Violation> = entries
        .iter()
        .filter(named)
        .filter(|e| !allowed(e))
        .map(|e| violation(file, e.line, "fake-claude-dev-only", e.value))
        .collect();
    let has_dep = entries
        .iter()
        .any(|e| e.table == "features" && e.value == "dep:fake-claude");
    if let Some(line) = optional.filter(|_| !has_dep) {
        let detail = "no `dep:fake-claude` in `test-fakes`: cargo adds a feature `fake-claude`";
        out.push(violation(file, line, "fake-claude-dev-only", detail));
    }
    out
}

/// A feature entry that is `fake-claude`, as `dep:fake-claude`, `fake-claude/<feature>` or
/// `fake-claude?/<feature>`.
fn names_fake_claude(value: &str) -> bool {
    let value = value.strip_prefix("dep:").unwrap_or(value);
    let package = value.split('/').next().unwrap_or_default();
    package.strip_suffix('?').unwrap_or(package) == "fake-claude"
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
