//! The rules (11.2, S21). Each function returns what it finds; [`check_workspace`] runs them in a
//! fixed order.

use std::fs;
use std::path::{Path, PathBuf};

use crate::scan;

/// One broken rule.
#[derive(Debug)]
pub(crate) struct Violation {
    /// The file, from the workspace root.
    pub(crate) file: PathBuf,
    /// The line, from 1.
    pub(crate) line: usize,
    /// The rule's name.
    pub(crate) rule: &'static str,
    /// What broke it.
    pub(crate) detail: String,
}

/// The features in the order of the 11.2 table; a feature may use only the ones before it.
pub(crate) const FEATURE_ORDER: [&str; 15] = [
    "sessions",
    "projects",
    "settings",
    "index",
    "hooks",
    "answers",
    "attachments",
    "control",
    "read",
    "hidden",
    "rules",
    "extensions",
    "agents",
    "workflows",
    "host",
];

/// The only folders of shipped code that may use `std::net` (S21).
pub(crate) const STD_NET_ALLOWED: [&str; 2] = [
    "crates/nika-host/src/features/hooks/infra/h1/",
    "crates/nika-platform/src/channel/",
];

/// The layer folders of a feature.
const LAYERS: [&str; 4] = ["domain", "app", "infra", "api"];

/// The internal crates each crate may depend on (E1 overview, "Crates and their internal edges").
const EDGES: [(&str, &[&str]); 8] = [
    ("nika-kernel", &[]),
    ("nika-screen", &["nika-kernel"]),
    ("nika-platform", &["nika-kernel"]),
    ("nika-claude", &["nika-kernel", "nika-platform"]),
    (
        "nika-host",
        &["nika-kernel", "nika-screen", "nika-platform", "nika-claude"],
    ),
    ("nika-cli", &["nika-kernel", "nika-platform", "nika-host"]),
    ("nika-app", &["nika-kernel", "nika-platform"]),
    ("fake-claude", &[]),
];

/// A source file of a crate's `src/`.
struct Source {
    /// From the workspace root.
    file: PathBuf,
    krate: String,
    /// The path below `src/`, without `.rs`.
    parts: Vec<String>,
    /// The code without comments and literals.
    code: String,
    /// Every path of the code with its line, in line order.
    paths: Vec<(usize, String)>,
}

impl Source {
    /// The first folder or module below `src/`.
    fn top(&self) -> &str {
        self.parts.first().map_or("", String::as_str)
    }

    /// The `nika-host` feature the source belongs to.
    fn feature(&self) -> Option<&str> {
        let name = self.parts.get(1).filter(|name| *name != "mod")?;
        (self.krate == "nika-host" && self.top() == "features").then_some(name)
    }

    /// The first of `domain`, `app`, `infra` and `api` below the feature folder.
    fn layer(&self) -> Option<&str> {
        self.feature()?;
        let below = self.parts.iter().skip(2).map(String::as_str);
        below.into_iter().find(|part| LAYERS.contains(part))
    }
}

/// Every rule over the workspace at `root`; violations come by rule, then file, then line.
pub(crate) fn check_workspace(root: &Path) -> Vec<Violation> {
    let crates = crate_names(root);
    let sources = sources(root, &crates);
    [
        domain_purity(&sources),
        layer_direction(&sources),
        feature_order(&sources),
        facade_only(&sources),
        shared_below_features(&sources),
        kernel_screen_purity(&sources),
        std_net_allow_list(&sources),
        std_alias(&sources),
        crate_lints(root, &crates),
        forbid_unsafe(&sources, &crates),
        crate_edges(root, &crates),
        lf_only(root),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The folders below `crates/`, sorted.
fn crate_names(root: &Path) -> Vec<String> {
    let entries = fs::read_dir(root.join("crates")).into_iter().flatten();
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn sources(root: &Path, crates: &[String]) -> Vec<Source> {
    let mut out = Vec::new();
    for krate in crates {
        let src = Path::new("crates").join(krate).join("src");
        for path in scan::rust_files(&root.join(&src)) {
            let Ok(below) = path.strip_prefix(root.join(&src)) else {
                continue;
            };
            // A file that is not readable UTF-8 does not compile either.
            let code = scan::code_only(&fs::read_to_string(&path).unwrap_or_default());
            let parts: Vec<String> = below
                .with_extension("")
                .iter()
                .map(|part| part.to_string_lossy().into_owned())
                .collect();
            let module = module(&parts);
            let mut paths = scan::use_paths(&code, &module);
            paths.extend(scan::qualified_paths(&code, &module));
            paths.sort_by_key(|&(line, _)| line);
            out.push(Source {
                file: src.join(below),
                krate: krate.clone(),
                parts,
                code,
                paths,
            });
        }
    }
    out
}

/// The file's module path: `a/b.rs` is `crate::a::b`, a `mod.rs` file is its folder's module and a
/// crate root is `crate`.
fn module(parts: &[String]) -> Vec<&str> {
    let below_crate = match parts {
        [root] if root == "lib" || root == "main" => &[],
        [folder @ .., last] if last == "mod" => folder,
        all => all,
    };
    std::iter::once("crate")
        .chain(below_crate.iter().map(String::as_str))
        .collect()
}

/// The segments of a path, without its alias.
fn segments(path: &str) -> Vec<&str> {
    let path = path.split(' ').next().unwrap_or_default();
    path.split("::").collect()
}

/// `path` is `prefix` or lies below it, segment by segment.
fn under(path: &str, prefix: &str) -> bool {
    segments(path).starts_with(&segments(prefix))
}

fn under_any(path: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| under(path, prefix))
}

pub(crate) fn violation(
    file: &Path,
    line: usize,
    rule: &'static str,
    detail: impl Into<String>,
) -> Violation {
    Violation {
        file: file.to_path_buf(),
        line,
        rule,
        detail: detail.into(),
    }
}

/// One violation for every path that `bad` rejects.
fn paths_where(
    sources: &[Source],
    rule: &'static str,
    bad: impl Fn(&Source, &str) -> bool,
) -> Vec<Violation> {
    let mut out = Vec::new();
    for s in sources {
        let found = s.paths.iter().filter(|(_, path)| bad(s, path));
        out.extend(found.map(|(line, path)| violation(&s.file, *line, rule, path.as_str())));
    }
    out
}

/// A domain does no I/O: no OS part of `std`, no clock, no platform or Claude crate, and none of
/// the I/O parts of `shared`.
fn domain_purity(sources: &[Source]) -> Vec<Violation> {
    const NEVER: [&str; 11] = [
        "std::env",
        "std::fs",
        "std::os",
        "std::net",
        "std::process",
        "std::thread",
        "nika_platform",
        "nika_claude",
        "crate::shared::server",
        "crate::shared::log",
        "crate::shared::instance",
    ];
    paths_where(sources, "domain-purity", |s, path| {
        let clock = |w: &[&str]| matches!(w, ["SystemTime" | "Instant", "now"]);
        s.layer() == Some("domain")
            && (under_any(path, &NEVER) || segments(path).windows(2).any(clock))
    })
}

/// The layers of its own feature that `layer` may use.
fn may_use(layer: &str) -> &'static [&'static str] {
    match layer {
        "api" => &["app", "domain"],
        "app" | "infra" => &["domain"],
        _ => &[],
    }
}

fn layer_direction(sources: &[Source]) -> Vec<Violation> {
    paths_where(sources, "layer-direction", |s, path| {
        let (Some(feature), Some(layer)) = (s.feature(), s.layer()) else {
            return false;
        };
        let inward = matches!(
            segments(path).as_slice(),
            ["crate", "features", owner, other, ..]
                if *owner == feature && LAYERS.contains(other)
                    && *other != layer && !may_use(layer).contains(other)
        );
        let outer = ["nika_platform", "nika_claude", "nika_screen"];
        inward || (matches!(layer, "app" | "api") && under_any(path, &outer))
    })
}

fn position(feature: &str) -> Option<usize> {
    FEATURE_ORDER.iter().position(|name| *name == feature)
}

/// One violation per feature folder that [`FEATURE_ORDER`] does not name.
fn unknown_features(sources: &[Source]) -> Vec<Violation> {
    let mut out: Vec<Violation> = Vec::new();
    for s in sources {
        let Some(name) = s.feature().filter(|name| position(name).is_none()) else {
            continue;
        };
        let detail = format!("unknown feature `{name}`");
        if !out.iter().any(|v| v.detail == detail) {
            out.push(violation(&s.file, 1, "feature-order", detail));
        }
    }
    out
}

fn feature_order(sources: &[Source]) -> Vec<Violation> {
    let mut out = unknown_features(sources);
    out.extend(paths_where(sources, "feature-order", |s, path| {
        let Some(own) = s.feature().and_then(position) else {
            return false;
        };
        match segments(path).as_slice() {
            ["crate", "features", other, ..] => position(other).is_none_or(|at| at > own),
            _ => false,
        }
    }));
    out
}

/// Another feature is used through its facade only. `compose.rs` and `lib.rs` wire features
/// together, and `shared/` may use none at all.
fn facade_only(sources: &[Source]) -> Vec<Violation> {
    paths_where(sources, "facade-only", |s, path| {
        s.krate == "nika-host"
            && !matches!(s.top(), "compose" | "lib" | "shared")
            && matches!(
                segments(path).as_slice(),
                ["crate", "features", other, layer, ..]
                    if LAYERS.contains(layer) && s.feature() != Some(*other)
            )
    })
}

fn shared_below_features(sources: &[Source]) -> Vec<Violation> {
    paths_where(sources, "shared-below-features", |s, path| {
        s.krate == "nika-host" && s.top() == "shared" && under(path, "crate::features")
    })
}

fn kernel_screen_purity(sources: &[Source]) -> Vec<Violation> {
    paths_where(sources, "kernel-screen-purity", |s, path| {
        matches!(s.krate.as_str(), "nika-kernel" | "nika-screen")
            && under_any(path, &["std::fs", "std::net", "std::process"])
    })
}

/// S21. `fake-claude` is dev-only; tests, benches and examples are not shipped and not read.
fn std_net_allow_list(sources: &[Source]) -> Vec<Violation> {
    paths_where(sources, "std-net-allow-list", |s, path| {
        s.krate != "fake-claude"
            && under(path, "std::net")
            && !STD_NET_ALLOWED.iter().any(|dir| s.file.starts_with(dir))
    })
}

/// Another name for `std` would hide its paths from every rule above.
fn std_alias(sources: &[Source]) -> Vec<Violation> {
    paths_where(sources, "std-alias", |_, path| path.starts_with("std as "))
}

fn manifest_path(krate: &str) -> PathBuf {
    Path::new("crates").join(krate).join("Cargo.toml")
}

/// Every line of a crate's manifest, with its number and the name of its table.
fn manifest(root: &Path, krate: &str) -> Vec<(usize, String, String)> {
    // A manifest that cannot be read has no lints table, which `crate_lints` reports.
    let text = fs::read_to_string(root.join(manifest_path(krate))).unwrap_or_default();
    let mut table = String::new();
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if let Some(name) = line.strip_prefix('[') {
            name.trim_end_matches(']').clone_into(&mut table);
        }
        out.push((n + 1, table.clone(), line.to_owned()));
    }
    out
}

fn crate_lints(root: &Path, crates: &[String]) -> Vec<Violation> {
    let inherits = |krate: &&String| {
        manifest(root, krate)
            .iter()
            .any(|(_, table, line)| table == "lints" && line.replace(' ', "") == "workspace=true")
    };
    let without = crates.iter().filter(|krate| !inherits(krate));
    let report = |krate: &String| {
        let detail = "no `[lints] workspace = true`";
        violation(&manifest_path(krate), 1, "crate-lints", detail)
    };
    without.map(report).collect()
}

fn forbid_unsafe(sources: &[Source], crates: &[String]) -> Vec<Violation> {
    let mut out = Vec::new();
    // `nika-platform` is the one crate with `unsafe` code.
    for krate in crates.iter().filter(|krate| *krate != "nika-platform") {
        let is_root =
            |s: &&Source| s.krate == *krate && matches!(s.parts.join("/").as_str(), "lib" | "main");
        let roots: Vec<&Source> = sources.iter().filter(is_root).collect();
        if roots.is_empty() {
            let file = Path::new("crates").join(krate).join("src/lib.rs");
            out.push(violation(&file, 1, "forbid-unsafe", "no crate root"));
        }
        let open = roots
            .iter()
            .filter(|s| !s.code.contains("#![forbid(unsafe_code)]"));
        let detail = "no `#![forbid(unsafe_code)]`";
        out.extend(open.map(|s| violation(&s.file, 1, "forbid-unsafe", detail)));
    }
    out
}

/// The `package = "…"` of a dependency line.
fn renamed(line: &str) -> Option<&str> {
    line.split(['{', ',']).find_map(|pair| {
        let value = pair.trim().strip_prefix("package")?.trim_start();
        value.strip_prefix('=')?.split('"').nth(1)
    })
}

/// The package a manifest line declares as a dependency of shipped code.
fn dependency<'a>(table: &'a str, line: &'a str) -> Option<&'a str> {
    // `[dependencies.name]`, also below `[target.….`.
    let own_table = table
        .strip_prefix("dependencies.")
        .or_else(|| table.split_once(".dependencies.").map(|(_, name)| name));
    let listed = table == "dependencies" || table.ends_with(".dependencies");
    if own_table.is_none() && !listed {
        return None;
    }
    if let Some(package) = renamed(line) {
        return Some(package);
    }
    match own_table {
        Some(name) => line.starts_with('[').then_some(name),
        None => line
            .split(['=', '.'])
            .next()
            .map(|key| key.trim().trim_matches('"')),
    }
}

/// The internal dependencies of each crate against [`EDGES`]; dev-dependencies are free.
fn crate_edges(root: &Path, crates: &[String]) -> Vec<Violation> {
    let internal = |name: &str| EDGES.iter().any(|(krate, _)| *krate == name);
    let mut out = Vec::new();
    for krate in crates {
        let file = manifest_path(krate);
        let Some((_, allowed)) = EDGES.iter().find(|(name, _)| name == krate) else {
            let detail = format!("`{krate}` is not in the crate table");
            out.push(violation(&file, 1, "crate-edges", detail));
            continue;
        };
        for (n, table, line) in manifest(root, krate) {
            let dep = dependency(&table, &line);
            if let Some(dep) = dep.filter(|dep| internal(dep) && !allowed.contains(dep)) {
                let detail = format!("`{krate}` must not depend on `{dep}`");
                out.push(violation(&file, n, "crate-edges", detail));
            }
        }
    }
    out
}

/// Every text file under `crates/` and `ui/`; a file with a NUL or bad UTF-8 is binary.
fn lf_only(root: &Path) -> Vec<Violation> {
    let mut out = Vec::new();
    for path in ["crates", "ui"]
        .iter()
        .flat_map(|dir| scan::files(&root.join(dir)))
    {
        let text = fs::read_to_string(&path)
            .ok()
            .filter(|text| !text.contains('\0'));
        let Some(text) = text else {
            continue;
        };
        if let Some(n) = text.split('\n').position(|line| line.contains('\r')) {
            let file = path.strip_prefix(root).unwrap_or(&path);
            out.push(violation(file, n + 1, "lf-only", "a carriage return"));
        }
    }
    out
}
