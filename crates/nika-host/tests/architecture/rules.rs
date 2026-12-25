//! The rules (11.2, S21). Each function returns what it finds; [`check_workspace`] runs them in a
//! fixed order.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{manifest, scan};

mod typing;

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

/// The text that names the test hook of `nika _host`.
const TEST_HOOK: &str = "test-config";

/// The attribute that keeps a module out of a release build.
const FAKES_GATE: &str = r#"#[cfg(feature = "test-fakes")]"#;

/// The attributes that keep a module out of every build but a test's, as their line begins.
const TEST_GATES: [&str; 2] = ["#[cfg(test)]", "#[cfg(all(test"];

/// The name of the modules that hold the adapters only a test build has.
const FAKES_MODULE: &str = "fakes";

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
    (
        "nika-cli",
        &["nika-kernel", "nika-platform", "nika-host", "fake-claude"],
    ),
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
        test_fakes_only(root, &sources),
        typing::typing(root, &sources),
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

/// The OS parts of `std`, by their full paths: the environment, files, the network, processes,
/// threads, the standard streams and the hasher's random seed. The rest of `std::io` (`Read`,
/// `Write`, `ErrorKind`, `Cursor`, …) is free everywhere. [`reaches_os`] also finds the streams and
/// the seed behind a module import, by their last segments.
const OS_PATHS: [&str; 10] = [
    "std::env",
    "std::fs",
    "std::os",
    "std::net",
    "std::process",
    "std::thread",
    "std::io::stdin",
    "std::io::stdout",
    "std::io::stderr",
    "std::hash::RandomState",
];

/// What a domain may not use on top of [`OS_PATHS`]: the platform and Claude crates and the I/O
/// parts of `shared`. The config store reads and writes a file, so a domain gets values from the
/// app layer and never the store.
const DOMAIN_NEVER: [&str; 6] = [
    "crate::shared::config_doc",
    "nika_platform",
    "nika_claude",
    "crate::shared::server",
    "crate::shared::log",
    "crate::shared::instance",
];

/// `path` reads the clock, `Instant::now` or `SystemTime::now`, however it is imported.
fn reads_clock(path: &str) -> bool {
    let clock = |w: &[&str]| matches!(w, ["SystemTime" | "Instant", "now"]);
    segments(path).windows(2).any(clock)
}

/// `path` names a standard stream (`io::stdin`, `io::stdout`, `io::stderr`) or the hasher's
/// `RandomState` by its last segments, whatever module it is imported through: `use std::io;`
/// and `use std::collections::hash_map;` are free, so the full paths of [`OS_PATHS`] would miss
/// `io::stdout()` and `hash_map::RandomState::new()`.
fn reads_stream_or_seed(path: &str) -> bool {
    let stream = |w: &[&str]| matches!(w, ["io", "stdin" | "stdout" | "stderr"]);
    let names = segments(path);
    names.windows(2).any(stream) || names.contains(&"RandomState")
}

/// `path` reaches the OS: one of [`OS_PATHS`], the clock, a standard stream or the random seed.
fn reaches_os(path: &str) -> bool {
    under_any(path, &OS_PATHS) || reads_clock(path) || reads_stream_or_seed(path)
}

/// A domain does no I/O: nothing of the OS, no platform or Claude crate, and none of the I/O parts
/// of `shared`.
fn domain_purity(sources: &[Source]) -> Vec<Violation> {
    paths_where(sources, "domain-purity", |s, path| {
        s.layer() == Some("domain") && (reaches_os(path) || under_any(path, &DOMAIN_NEVER))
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

/// `path` goes to `feature`'s own facade (`crate::features::<feature>` or something of it that is
/// not a layer). The facade may re-export any layer, so it would hide the direction.
fn own_facade(feature: &str, path: &str) -> bool {
    match segments(path).as_slice() {
        ["crate", "features", owner] => *owner == feature,
        ["crate", "features", owner, name, ..] => *owner == feature && !LAYERS.contains(name),
        _ => false,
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
        inward
            || own_facade(feature, path)
            || (matches!(layer, "app" | "api") && under_any(path, &outer))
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

/// The kernel and the screen are as pure as a domain: nothing of the OS.
fn kernel_screen_purity(sources: &[Source]) -> Vec<Violation> {
    paths_where(sources, "kernel-screen-purity", |s, path| {
        matches!(s.krate.as_str(), "nika-kernel" | "nika-screen") && reaches_os(path)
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

/// The text of a crate's manifest.
fn manifest_text(root: &Path, krate: &str) -> String {
    // A manifest that cannot be read has no lints table, which `crate_lints` reports.
    fs::read_to_string(root.join(manifest_path(krate))).unwrap_or_default()
}

fn crate_lints(root: &Path, crates: &[String]) -> Vec<Violation> {
    let inherits = |krate: &&String| {
        let text = manifest_text(root, krate);
        let mut lines = manifest::lines(&text);
        lines.any(|(_, table, line)| table == "lints" && line.replace(' ', "") == "workspace=true")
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

/// The internal dependencies of each crate against [`EDGES`]: `[dependencies]` and
/// `[build-dependencies]`, below `target.<spec>.` too, as a line, as a table of their own or
/// renamed with `package`. Dev-dependencies are free.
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
        let text = manifest_text(root, krate);
        for (n, table, line) in manifest::lines(&text) {
            let Some((false, named)) = manifest::dependency_table(table) else {
                continue;
            };
            let dep = manifest::declared(line, named);
            if let Some(dep) = dep.filter(|dep| internal(dep) && !allowed.contains(dep)) {
                let detail = format!("`{krate}` must not depend on `{dep}`");
                out.push(violation(&file, n, "crate-edges", detail));
            }
        }
    }
    out
}

/// The text of the test hook, comments included, only below a module declared behind
/// [`FAKES_GATE`]: a release build then holds no trace of the hook. And every `mod fakes;` stands
/// behind the same gate, so the adapters that only a test build has are never compiled into a
/// release build.
fn test_fakes_only(root: &Path, sources: &[Source]) -> Vec<Violation> {
    let mut out = Vec::new();
    let shipped = |s: &&Source| !is_gated(root, sources, s, &[FAKES_GATE]);
    for source in sources.iter().filter(shipped) {
        let text = fs::read_to_string(root.join(&source.file)).unwrap_or_default();
        let named = text.lines().enumerate();
        for (n, _) in named.filter(|(_, line)| line.contains(TEST_HOOK)) {
            let detail = "the test hook outside a `test-fakes` module";
            out.push(violation(&source.file, n + 1, "test-fakes-only", detail));
        }
    }
    out.extend(ungated_fakes_modules(root, sources));
    out
}

/// Each `mod fakes;` that [`FAKES_GATE`] does not stand on.
fn ungated_fakes_modules(root: &Path, sources: &[Source]) -> Vec<Violation> {
    let mut out = Vec::new();
    for parent in sources {
        let open = declarations_at(root, parent, FAKES_MODULE, &[FAKES_GATE])
            .into_iter()
            .filter(|(_, gated)| !gated);
        for (i, _) in open {
            let detail = "a `fakes` module that is not behind the `test-fakes` gate";
            out.push(violation(&parent.file, i + 1, "test-fakes-only", detail));
        }
    }
    out
}

/// Whether the source is a module, or lies below one, that every declaration puts behind one of
/// `gates`. A crate root is never gated.
fn is_gated(root: &Path, sources: &[Source], source: &Source, gates: &[&str]) -> bool {
    let path = module(&source.parts);
    (1..path.len()).any(|depth| {
        let found: Vec<bool> = sources
            .iter()
            .filter(|s| s.krate == source.krate && module(&s.parts) == path[..depth])
            .flat_map(|s| declarations_at(root, s, path[depth], gates))
            .map(|(_, gated)| gated)
            .collect();
        !found.is_empty() && found.iter().all(|gated| *gated)
    })
}

/// One entry for each `mod name;` of `parent`: the index (from 0) of its line, and whether one of
/// `gates` stands on it.
fn declarations_at(root: &Path, parent: &Source, name: &str, gates: &[&str]) -> Vec<(usize, bool)> {
    let text = fs::read_to_string(root.join(&parent.file)).unwrap_or_default();
    let raw: Vec<&str> = text.lines().map(str::trim).collect();
    let code: Vec<&str> = parent.code.lines().map(str::trim).collect();
    let is_attribute = |i: usize| code[i].is_empty() || code[i].starts_with("#[");
    (0..code.len())
        .filter(|&i| declares(code[i], name))
        .map(|i| {
            let above = (0..i).rev().take_while(|&j| is_attribute(j));
            let on = |line: &&str| gates.iter().any(|gate| line.starts_with(gate));
            let found = std::iter::once(i)
                .chain(above)
                .any(|j| raw.get(j).is_some_and(on));
            (i, found)
        })
        .collect()
}

/// `line` declares the module `name` of another file.
fn declares(line: &str, name: &str) -> bool {
    let Some(before) = line.strip_suffix(&format!("mod {name};")) else {
        return false;
    };
    let before = before.trim_end();
    let visibility = ["pub(crate)", "pub(super)", "pub"];
    let before = visibility
        .iter()
        .find_map(|word| before.strip_suffix(word))
        .unwrap_or(before)
        .trim_end();
    before.is_empty() || before.ends_with(']')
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
