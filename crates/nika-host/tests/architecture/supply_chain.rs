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

/// One violation for every package of a `Cargo.lock` text that [`NETWORK_CRATES`] names, and one
/// for every package but `vt100` that depends on `vte`: the manifests only rule how `vt100` takes
/// it.
pub(crate) fn check_lock(lock_text: &str) -> Vec<Violation> {
    let file = Path::new("Cargo.lock");
    let mut out = Vec::new();
    let mut package = "";
    for (n, line) in lock_text.lines().enumerate() {
        let quoted = line.strip_prefix("name = \"");
        if let Some(name) = quoted.and_then(|rest| rest.strip_suffix('"')) {
            package = name;
            if NETWORK_CRATES.contains(&name) {
                out.push(violation(file, n + 1, "no-network-crate", name));
            }
        }
        // An entry of a `dependencies` list: `"vte",` or `"vte 0.15.0",`.
        let entry = line
            .strip_prefix(" \"")
            .and_then(|e| e.split(['"', ' ']).next());
        if entry == Some("vte") && package != "vt100" {
            let detail = format!("{package} depends on vte");
            out.push(violation(file, n + 1, "vt100-no-std", &detail));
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
/// marks one agent only. Neither `.cargo/config.toml` nor a profile that inherits `release` may
/// set `panic` again.
pub(crate) fn check_profile(manifest: &str, cargo_config: &str) -> Vec<Violation> {
    let root = Path::new("Cargo.toml");
    let unwinds = lines(manifest).any(|(_, table, code)| {
        table == "profile.release" && code.replace(' ', "") == "panic=\"unwind\""
    });
    let mut out = Vec::new();
    if !unwinds {
        let detail = "no `panic = \"unwind\"` in [profile.release]";
        out.push(violation(root, 1, "release-unwind", detail));
    }
    let config = Path::new(".cargo/config.toml");
    out.extend(
        lines(cargo_config)
            .filter(|&(_, _, code)| sets_panic(code))
            .map(|(line, _, code)| violation(config, line, "release-unwind", code)),
    );
    let heirs = release_heirs(manifest);
    out.extend(
        lines(manifest)
            .filter(|&(_, table, code)| {
                let heir = profile_of(table).is_some_and(|p| p != "release" && heirs.contains(&p));
                // A dotted key or an inline table outside a profile's own table fails closed.
                (heir || matches!(table, "" | "profile")) && sets_panic(code)
            })
            .map(|(line, _, code)| violation(root, line, "release-unwind", code)),
    );
    out
}

/// A line with a `panic` key: plain, dotted or in an inline table.
fn sets_panic(code: &str) -> bool {
    code.split(['{', ',', '}'])
        .filter_map(|pair| pair.split_once('='))
        .any(|(key, _)| unquoted(key).rsplit('.').next().map(unquoted) == Some("panic"))
}

/// The profile that a table such as `profile.dist` belongs to.
fn profile_of(table: &str) -> Option<&str> {
    let mut parts = table.split('.').map(unquoted);
    (parts.next() == Some("profile"))
        .then(|| parts.next())
        .flatten()
}

/// `release` and every profile that inherits it, directly or through another one.
fn release_heirs(manifest: &str) -> Vec<&str> {
    let inherits: Vec<(&str, &str)> = lines(manifest)
        .filter_map(|(_, table, code)| {
            let (key, value) = code.split_once('=')?;
            (unquoted(key) == "inherits").then_some((profile_of(table)?, unquoted(value)))
        })
        .collect();
    let mut heirs = vec!["release"];
    let mut at = 0;
    while let Some(&parent) = heirs.get(at) {
        at += 1;
        for &(name, from) in &inherits {
            if from == parent && !heirs.contains(&name) {
                heirs.push(name);
            }
        }
    }
    heirs
}

/// The only form the root may declare `vt100` in, without white space and quotes.
const ROOT_FORM: &str = "vt100={version==0.18.1,default-features=false}";

/// The only forms a crate may take `vt100` in, without white space and quotes.
const MEMBER_FORMS: [&str; 2] = ["vt100={workspace=true}", "vt100.workspace=true"];

/// One dependency as a manifest declares it: a line with all that its braces hold, or the whole of
/// a `[dependencies.<name>]` table.
struct Declaration<'a> {
    line: usize,
    table: &'a str,
    /// Its lines, one below the other.
    code: String,
}

/// A line without its comment, and how many braces and brackets it opens and closes. A `#`, a brace
/// or a bracket inside a string is text.
fn outside_strings(line: &str) -> (&str, usize, usize) {
    let mut quote = None;
    let (mut opened, mut closed) = (0, 0);
    for (at, c) in line.char_indices() {
        if let Some(q) = quote {
            quote = (c != q).then_some(q);
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '#' => return (&line[..at], opened, closed),
            '{' | '[' => opened += 1,
            '}' | ']' => closed += 1,
            _ => {}
        }
    }
    (line, opened, closed)
}

/// Every dependency declaration of a manifest.
fn declarations(text: &str) -> Vec<Declaration<'_>> {
    let mut out: Vec<Declaration<'_>> = Vec::new();
    // How many braces and brackets the last declaration has left open.
    let mut open = 0_usize;
    for ((line, table, _), raw) in lines(text).zip(text.lines()) {
        let (code, opened, closed) = outside_strings(raw.trim());
        let code = code.trim_end();
        let found = dependency_table(table);
        let goes_on = open > 0 || found.is_some_and(|(_, named)| named.is_some());
        match out
            .last_mut()
            .filter(|d| goes_on && (open > 0 || d.table == table))
        {
            Some(last) => {
                last.code.push('\n');
                last.code.push_str(code);
            }
            None => match found {
                Some(_) if !code.is_empty() => out.push(Declaration {
                    line,
                    table,
                    code: code.to_owned(),
                }),
                _ => continue,
            },
        }
        open = (open + opened).saturating_sub(closed);
    }
    out
}

/// `vt100`, or the parser it brings.
fn is_screen_parser(name: &str) -> bool {
    matches!(name, "vt100" | "vte")
}

/// Whether a declaration holds `vt100` or `vte` as a word anywhere: as its key, its header, its
/// package, or on a line that was read as part of it. A false report is possible; a form that is
/// not known fails closed.
fn names_screen_parser(d: &Declaration<'_>) -> bool {
    d.code
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
        .any(is_screen_parser)
}

/// Every declaration that names the screen parser and is not one of the known forms, and every
/// feature that names it. With `std`, `vte` keeps an OSC that never ends in memory without a
/// limit, so what is not known fails.
fn std_in_screen_parser(file: &Path, text: &str) -> Vec<Violation> {
    let root = file == Path::new("Cargo.toml");
    let known = |code: &str| {
        let bare: String = code
            .chars()
            .filter(|c| !c.is_whitespace() && !matches!(c, '"' | '\''))
            .collect();
        if root {
            bare == ROOT_FORM
        } else {
            MEMBER_FORMS.contains(&bare.as_str())
        }
    };
    let declared = declarations(text)
        .into_iter()
        .filter(|d| names_screen_parser(d) && !known(&d.code))
        .map(|d| violation(file, d.line, "vt100-no-std", &d.code));
    let turned_on = entries(text)
        .into_iter()
        .filter(|e| e.table == "features" && is_screen_parser(feature_package(e.value)))
        .map(|e| violation(file, e.line, "vt100-no-std", e.value));
    declared.chain(turned_on).collect()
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
    feature_package(value) == "fake-claude"
}

/// The package that a feature entry names: `dep:<name>`, `<name>/<feature>` or
/// `<name>?/<feature>`.
fn feature_package(value: &str) -> &str {
    let value = value.strip_prefix("dep:").unwrap_or(value);
    let package = value.split('/').next().unwrap_or_default();
    package.strip_suffix('?').unwrap_or(package)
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
