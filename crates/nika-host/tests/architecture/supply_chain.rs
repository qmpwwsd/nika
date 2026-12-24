//! Supply-chain checks (S21): no HTTP or TLS client crate in the lock but those of [`LOCK_ONLY`],
//! `fake-claude` only as a dev-dependency or as the optional dependency of `nika-cli` that only
//! `test-fakes` turns on, and `test-fakes` neither a default feature nor turned on by a shipped
//! dependency.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::manifest::{Entry, declared, dependency_table, entries, lines, unquoted};
use crate::rules::{Violation, violation};
use crate::scan;

/// HTTP clients and TLS stacks, by exact package name. None may be in the lock, except as
/// [`LOCK_ONLY`] says.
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

/// Crates that the lock may name because Tauri lists them for phones only (owner R-43), each with
/// the only packages that may depend on it, as a name or a name and version. A version pins the
/// parent, so a bump of it reopens the check. A parent counts only when it comes from
/// [`REGISTRY`]. That no shipped target builds them is not checked here.
pub(crate) const LOCK_ONLY: &[(&str, &[&str])] = &[
    ("reqwest", &["tauri 2.12.5"]),
    ("hyper", &["hyper-util", "reqwest"]),
    ("hyper-util", &["reqwest"]),
];

/// The source cargo writes for a crate of crates.io.
const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// One violation for every package of a `Cargo.lock` text that [`NETWORK_CRATES`] names and
/// [`LOCK_ONLY`] does not excuse, and for every package name with an escape, which cargo may read
/// as one of those names.
pub(crate) fn check_lock(lock_text: &str) -> Vec<Violation> {
    // A block that cannot be read could depend on anything, so then nothing is excused.
    let excused = packages(lock_text).map_or_else(Vec::new, |packages| excused(&packages));
    let reported = |name: &&str| NETWORK_CRATES.contains(name) && !excused.contains(name);
    let mut out = Vec::new();
    for (n, line) in lock_text.lines().enumerate() {
        let quoted = line.strip_prefix("name = \"");
        let name = quoted.and_then(|rest| rest.strip_suffix('"'));
        let escaped = line.starts_with("name = ") && line.contains('\\');
        let found = if escaped {
            Some(line)
        } else {
            name.filter(reported)
        };
        if let Some(found) = found {
            let file = Path::new("Cargo.lock");
            out.push(violation(file, n + 1, "no-network-crate", found));
        }
    }
    out
}

/// One `[[package]]` block of a lock. `dependencies` holds the names only.
#[derive(Default)]
struct Package<'a> {
    name: Option<&'a str>,
    version: Option<&'a str>,
    source: Option<&'a str>,
    dependencies: Option<Vec<&'a str>>,
}

/// The blocks of a lock, or `None` when any line is not in the form cargo writes or a block has no
/// name or no version.
fn packages(lock_text: &str) -> Option<Vec<Package<'_>>> {
    let mut lines = lock_text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    let mut out: Vec<Package<'_>> = Vec::new();
    while let Some(line) = lines.next() {
        if line == "[[package]]" {
            out.push(Package::default());
            continue;
        }
        let Some(package) = out.last_mut() else {
            // Before the first block stands only the version of the lock's own format.
            line.strip_prefix("version = ")?;
            continue;
        };
        let twice = if line == "dependencies = [" {
            let names = dependency_names(&mut lines)?;
            package.dependencies.replace(names).is_some()
        } else {
            let (key, value) = line.split_once(" = ")?;
            let value = string(value)?;
            match key {
                "name" => package.name.replace(value).is_some(),
                "version" => package.version.replace(value).is_some(),
                "source" => package.source.replace(value).is_some(),
                "checksum" => false,
                _ => return None,
            }
        };
        if twice {
            return None;
        }
    }
    let whole = |p: &Package<'_>| p.name.is_some() && p.version.is_some();
    out.iter().all(whole).then_some(out)
}

/// The names of a dependency list, read up to its `]`. An entry is `name`, `name version` or
/// `name version (source)`, one on a line.
fn dependency_names<'a>(lines: &mut impl Iterator<Item = &'a str>) -> Option<Vec<&'a str>> {
    let mut out = Vec::new();
    for line in lines {
        if line == "]" {
            return Some(out);
        }
        let entry = string(line.strip_prefix(' ')?.strip_suffix(',')?)?;
        let mut words = entry.split(' ');
        out.push(words.next().filter(|name| !name.is_empty())?);
        if words.count() > 2 {
            return None;
        }
    }
    None
}

/// The text of one quoted string, of printable ASCII with no quote and no backslash. Cargo reads
/// more than that, and a name it reads another way must not pass as some other name.
fn string(value: &str) -> Option<&str> {
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    let plain = |b: u8| (b' '..=b'~').contains(&b) && b != b'"' && b != b'\\';
    inner.bytes().all(plain).then_some(inner)
}

/// The names of [`LOCK_ONLY`] that are excused. A listed parent has to be excused first, so the
/// list grows until nothing more joins it.
fn excused(packages: &[Package<'_>]) -> Vec<&'static str> {
    let mut out = Vec::new();
    while let Some((name, _)) = LOCK_ONLY
        .iter()
        .find(|(name, parents)| !out.contains(name) && only_under(packages, name, parents, &out))
    {
        out.push(*name);
    }
    out
}

/// Some package depends on `name`, under any version, and each one that does is in `parents`, comes
/// from [`REGISTRY`] and, when it is a network crate itself, is excused.
fn only_under(packages: &[Package<'_>], name: &str, parents: &[&str], excused: &[&str]) -> bool {
    let depends = |p: &&Package<'_>| p.dependencies.iter().flatten().any(|&d| d == name);
    let allowed = |p: &Package<'_>| {
        let listed = parents.iter().any(|parent| {
            let mut words = parent.split(' ');
            words.next() == p.name && words.next().is_none_or(|v| p.version == Some(v))
        });
        let clean = |n: &str| !NETWORK_CRATES.contains(&n) || excused.contains(&n);
        listed && p.source == Some(REGISTRY) && p.name.is_some_and(clean)
    };
    let mut dependents = packages.iter().filter(depends).peekable();
    dependents.peek().is_some() && dependents.all(allowed)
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
    out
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
