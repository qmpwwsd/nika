//! Architecture test (11.2, S21): crate edges, layer direction, feature order, purity rules, the
//! `std::net` allow-list and line endings, checked by reading the sources. The synthetic workspaces
//! in temp folders show that each rule fires.
#![forbid(unsafe_code)]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use nika_platform::testing::TempDir;
use rules::Violation;

mod direct_deps;
mod edges_tests;
mod fakes_tests;
mod lock_tests;
mod manifest;
mod paths_tests;
mod purity_tests;
mod rules;
mod scan;
mod supply_chain;
mod supply_chain_tests;
mod typing_tests;

/// The root of the real workspace.
pub(crate) fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// The rule name of every violation, in report order.
pub(crate) fn rules_hit(v: &[Violation]) -> Vec<&'static str> {
    v.iter().map(|x| x.rule).collect()
}

/// Where each violation is: its file, line and rule, in report order.
pub(crate) fn spots(v: &[Violation]) -> Vec<(&Path, usize, &'static str)> {
    v.iter()
        .map(|x| (x.file.as_path(), x.line, x.rule))
        .collect()
}

/// The place `spots` reports for a violation of `rule` at `line` of `file`.
pub(crate) fn spot<'a>(
    file: &'a str,
    line: usize,
    rule: &'static str,
) -> (&'a Path, usize, &'static str) {
    (Path::new(file), line, rule)
}

/// A domain file of a feature.
const DOMAIN: &str = "crates/nika-host/src/features/sessions/domain/x.rs";

fn write(root: &Path, path: &str, text: &str) -> io::Result<()> {
    let to = root.join(path);
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(to, text)
}

/// Gives `krate` a clean manifest and crate root, unless the tree holds its own.
fn default_crate(root: &Path, krate: &str) -> io::Result<()> {
    let base = root.join("crates").join(krate);
    if !base.join("Cargo.toml").exists() {
        let manifest = format!("[package]\nname = \"{krate}\"\n\n[lints]\nworkspace = true\n");
        write(&base, "Cargo.toml", &manifest)?;
    }
    if !base.join("src/lib.rs").exists() && !base.join("src/main.rs").exists() {
        write(
            &base,
            "src/lib.rs",
            "//! Synthetic.\n#![forbid(unsafe_code)]\n",
        )?;
    }
    Ok(())
}

/// The violations of a synthetic workspace holding `files` (paths from its root).
fn check(files: &[(&str, &str)]) -> io::Result<Vec<Violation>> {
    let dir = TempDir::new()?;
    for &(path, text) in files {
        write(dir.path(), path, text)?;
    }
    let crates = files
        .iter()
        .filter_map(|(path, _)| path.strip_prefix("crates/"));
    for krate in crates.filter_map(|path| path.split('/').next()) {
        default_crate(dir.path(), krate)?;
    }
    Ok(rules::check_workspace(dir.path()))
}

#[test]
fn pos_real_workspace_has_no_violations() {
    let root = workspace_root();
    // A wrong root would pass with nothing to check.
    let sources = scan::rust_files(&root.join("crates"));
    assert!(sources.len() >= 8, "{sources:#?}");
    let v = rules::check_workspace(&root);
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_domain_uses_forbidden_std_or_platform() {
    let text = r"
use std::fs;
use nika_platform::paths;
use crate::shared::server;
fn f() {
    std::thread::spawn(|| ());
    let _ = Instant::now();
    let _ = SystemTime::now();
}
";
    let v = check(&[(DOMAIN, text)]).unwrap();
    assert_eq!(rules_hit(&v), ["domain-purity"; 6]);
    let lines: Vec<usize> = v.iter().map(|x| x.line).collect();
    assert_eq!(lines, [2, 3, 4, 6, 7, 8]);
    assert_eq!(v[0].detail, "std::fs");
    assert_eq!(v[0].file, Path::new(DOMAIN));
}

#[test]
fn neg_domain_reaches_forbidden_paths_without_a_use() {
    let text = r"
fn f<'a>(x: &'a u8) -> impl Sized + use<'a> {
    nika_platform::paths::home();
    nika_claude::registry::read();
    crate::shared::log::info();
    crate::shared::instance::claim();
    std::time::Instant::now();
    x
}
";
    let v = check(&[(DOMAIN, text)]).unwrap();
    // A full clock path counts once.
    assert_eq!(rules_hit(&v), ["domain-purity"; 5]);
}

#[test]
fn neg_domain_uses_the_config_store() {
    let v = check(&[(DOMAIN, "use crate::shared::config_doc::ConfigStore;\n")]).unwrap();
    assert_eq!(rules_hit(&v), ["domain-purity"]);
}

#[test]
fn pos_domain_uses_the_shared_value_checks() {
    let v = check(&[(DOMAIN, "use crate::shared::fields;\n")]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_domain_uses_std_os() {
    let v = check(&[(DOMAIN, "use std::os::unix::fs::PermissionsExt;\n")]).unwrap();
    assert_eq!(rules_hit(&v), ["domain-purity"]);
}

#[test]
fn neg_domain_uses_std_env() {
    let v = check(&[(DOMAIN, "fn f() { let _ = std::env::var(\"X\"); }\n")]).unwrap();
    assert_eq!(rules_hit(&v), ["domain-purity"]);
}

#[test]
fn neg_super_path_reaches_another_layer() {
    let v = check(&[(DOMAIN, "use super::super::app::X;\n")]).unwrap();
    assert_eq!(rules_hit(&v), ["layer-direction"]);
}

#[test]
fn neg_relative_paths_resolve_from_the_module_they_are_in() {
    let nested = "mod a { mod b { use super::super::super::super::app::X; } }\n";
    let v = check(&[
        // A `mod.rs` file is its folder's module.
        (
            "crates/nika-host/src/features/sessions/domain/mod.rs",
            "use super::app::X;\n",
        ),
        ("crates/nika-host/src/features/sessions/domain/y.rs", nested),
        (
            "crates/nika-host/src/features/sessions/infra/z.rs",
            "fn f() { super::super::app::g(); }\n",
        ),
        (
            "crates/nika-host/src/features/hooks/app/w.rs",
            "use super::super::super::{sessions::domain::Status as S};\n",
        ),
        (
            "crates/nika-host/src/features/mod.rs",
            "use self::sessions::domain::Status;\n",
        ),
    ])
    .unwrap();
    assert_eq!(
        rules_hit(&v),
        [
            "layer-direction",
            "layer-direction",
            "layer-direction",
            "facade-only",
            "facade-only",
        ]
    );
}

#[test]
fn pos_relative_paths_inside_their_own_part_pass() {
    // In the inline `tests` module `super` is the facade itself, not the `features` folder.
    let facade = "pub use self::domain::Status;\nmod tests {\n    use super::*;\n}\n";
    let v = check(&[
        ("crates/nika-host/src/features/sessions/mod.rs", facade),
        (DOMAIN, "use super::Kind;\nfn f() { self::helpers::g(); }\n"),
    ])
    .unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_layer_imports_break_direction() {
    let app = "use crate::features::sessions::app::Service;\n";
    let infra = "use crate::features::sessions::infra::Store;\n";
    let v = check(&[
        (DOMAIN, app),
        ("crates/nika-host/src/features/sessions/app/a.rs", infra),
        ("crates/nika-host/src/features/sessions/api.rs", infra),
        ("crates/nika-host/src/features/sessions/infra/b.rs", app),
        (
            "crates/nika-host/src/features/sessions/app/c.rs",
            "use nika_platform::paths;\n",
        ),
    ])
    .unwrap();
    assert_eq!(rules_hit(&v), ["layer-direction"; 5]);
}

#[test]
fn neg_app_and_api_never_reach_claude_or_screen() {
    let v = check(&[
        (
            "crates/nika-host/src/features/sessions/app/a.rs",
            "use nika_claude::registry;\n",
        ),
        (
            "crates/nika-host/src/features/sessions/api/b.rs",
            "fn f() { nika_screen::sgr::clean(); }\n",
        ),
    ])
    .unwrap();
    assert_eq!(rules_hit(&v), ["layer-direction"; 2]);
}

#[test]
fn pos_layer_imports_in_direction() {
    let domain = "use crate::features::sessions::domain::Status;\n";
    let api = "use crate::features::sessions::{app::Service, domain::Status};\n";
    let v = check(&[
        (DOMAIN, "use crate::features::sessions::domain::y::Kind;\n"),
        ("crates/nika-host/src/features/sessions/app/a.rs", domain),
        ("crates/nika-host/src/features/sessions/infra/b.rs", domain),
        ("crates/nika-host/src/features/sessions/api/c.rs", api),
        (
            "crates/nika-host/src/features/sessions/infra/d.rs",
            "use nika_platform::paths;\n",
        ),
    ])
    .unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_feature_uses_later_feature_or_internals() {
    let v = check(&[
        (
            "crates/nika-host/src/features/sessions/app/x.rs",
            "use crate::features::hooks::HookRouter;\n",
        ),
        (
            "crates/nika-host/src/features/hooks/app/y.rs",
            "use crate::features::sessions::domain::Status;\n",
        ),
    ])
    .unwrap();
    assert_eq!(rules_hit(&v), ["feature-order", "facade-only"]);
}

#[test]
fn pos_feature_uses_earlier_facade_and_compose_uses_all() {
    let all = "use crate::features::{hooks::infra::h1, agents::app::Service};\n";
    let root = "//! x\n#![forbid(unsafe_code)]\npub use crate::features::agents::domain::Agent;\n";
    let v = check(&[
        (
            "crates/nika-host/src/features/hooks/app/y.rs",
            "use crate::features::sessions::Sessions;\n",
        ),
        ("crates/nika-host/src/compose.rs", all),
        ("crates/nika-host/src/lib.rs", root),
    ])
    .unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_unknown_feature_folder() {
    let v = check(&[
        ("crates/nika-host/src/features/session/mod.rs", ""),
        ("crates/nika-host/src/features/session/domain/x.rs", ""),
    ])
    .unwrap();
    assert_eq!(rules_hit(&v), ["feature-order"]);
}

#[test]
fn neg_shared_imports_a_feature() {
    let text = "use crate::features::sessions::Sessions;\n";
    let v = check(&[("crates/nika-host/src/shared/x.rs", text)]).unwrap();
    assert_eq!(rules_hit(&v), ["shared-below-features"]);
}

#[test]
fn neg_kernel_or_screen_uses_fs_net_or_process() {
    let kernel = "use std::fs;\nuse std::net::TcpStream;\n";
    let screen = "fn f() { std::process::abort(); }\n";
    let v = check(&[
        ("crates/nika-kernel/src/x.rs", kernel),
        ("crates/nika-screen/src/y.rs", screen),
    ])
    .unwrap();
    // Kernel and screen are shipped too, so their `std::net` also breaks the allow-list.
    let (purity, rest): (Vec<_>, Vec<_>) = v
        .into_iter()
        .partition(|x| x.rule == "kernel-screen-purity");
    assert_eq!(rules_hit(&purity), ["kernel-screen-purity"; 3]);
    assert_eq!(rules_hit(&rest), ["std-net-allow-list"]);
}

#[test]
fn neg_std_net_outside_h1_and_channel() {
    let file = "crates/nika-host/src/features/agents/infra/x.rs";
    let v = check(&[(file, "use std::net::TcpStream;\n")]).unwrap();
    assert_eq!(rules_hit(&v), ["std-net-allow-list"]);
}

#[test]
fn pos_std_net_in_h1_and_channel_and_unix_net_anywhere_in_platform() {
    let tcp = "use std::net::TcpStream;\n";
    let unix = "use std::os::unix::net::UnixStream;\n";
    let v = check(&[
        (
            "crates/nika-host/src/features/hooks/infra/h1/listener.rs",
            tcp,
        ),
        ("crates/nika-platform/src/channel/tcp.rs", tcp),
        ("crates/nika-platform/src/channel/unix.rs", unix),
        ("crates/nika-platform/src/process.rs", unix),
    ])
    .unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn pos_std_net_in_test_targets_is_not_shipped() {
    let tcp = "use std::net::TcpStream;\n";
    let v = check(&[
        ("crates/nika-host/tests/h1.rs", tcp),
        ("crates/nika-host/benches/b.rs", tcp),
        ("crates/nika-host/examples/e.rs", tcp),
        // fake-claude is dev-only.
        ("crates/fake-claude/src/net.rs", tcp),
    ])
    .unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_grouped_and_qualified_std_paths_are_found() {
    let text = r#"
use std::{fs, net::TcpStream};
use std as s;
// std::net in a comment
/* std::process in a block comment */
const T: &str = "std::thread in a string";
fn f() { let _ = ::std::process::Command::new("x"); }
"#;
    let v = check(&[(DOMAIN, text)]).unwrap();
    assert_eq!(
        rules_hit(&v),
        [
            "domain-purity",
            "domain-purity",
            "domain-purity",
            "std-net-allow-list",
            "std-alias",
        ]
    );
    let lines: Vec<usize> = v.iter().map(|x| x.line).collect();
    assert_eq!(lines, [2, 2, 7, 2, 3]);
}

#[test]
fn neg_every_form_of_std_alias_is_found() {
    let text = r"
use ::std as a;
use std::{self as b};
extern crate std as c;
pub use std as d;
";
    let v = check(&[("crates/nika-cli/src/x.rs", text)]).unwrap();
    assert_eq!(rules_hit(&v), ["std-alias"; 4]);
}

#[test]
fn neg_scanner_stays_in_step_after_literals_and_comments() {
    let text = r##"
/* outer /* std::fs */ std::fs */
const A: [char; 4] = ['"', '\'', '\\', '\u{22}'];
const B: (u8, u8) = (b'"', b'\'');
const C: &str = r#"a " std::fs "#;
const D: &[u8] = br"\";
const E: &core::ffi::CStr = c"\" std::fs";
const F: &str = "\\";
fn f<'a>(r#use: &'a str) { 'out: loop { break 'out; } }
use std::fs;
"##;
    let v = check(&[(DOMAIN, text)]).unwrap();
    assert_eq!(rules_hit(&v), ["domain-purity"]);
    assert_eq!(v[0].line, 10);
}

#[test]
fn neg_crate_without_workspace_lints_or_forbid() {
    let v = check(&[
        (
            "crates/nika-kernel/Cargo.toml",
            "[package]\nworkspace = true\n",
        ),
        (
            "crates/nika-kernel/src/lib.rs",
            "//! x\n// #![forbid(unsafe_code)]\n",
        ),
    ])
    .unwrap();
    assert_eq!(rules_hit(&v), ["crate-lints", "forbid-unsafe"]);
}

#[test]
fn pos_platform_needs_no_forbid() {
    let v = check(&[("crates/nika-platform/src/lib.rs", "//! x\n")]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_crate_edge_against_layers() {
    let manifest = "[lints]\nworkspace = true\n[dependencies]\nnika-platform.workspace = true\n";
    let v = check(&[("crates/nika-kernel/Cargo.toml", manifest)]).unwrap();
    assert_eq!(rules_hit(&v), ["crate-edges"]);
    assert!(v[0].detail.contains("nika-platform"), "{}", v[0].detail);
}

#[test]
fn neg_every_form_of_a_forbidden_edge_is_found() {
    let manifest = r#"
[lints]
workspace = true
[dependencies]
"nika-host" = { workspace = true }
renamed = { package = "nika-cli", path = "../nika-cli" }
[dependencies.nika-screen]
workspace = true
[target.'cfg(windows)'.dependencies]
nika-claude = { workspace = true }
[target.'cfg(unix)'.dependencies.other]
package = "nika-app"
"#;
    let v = check(&[
        ("crates/nika-kernel/Cargo.toml", manifest),
        ("crates/nika-new/src/lib.rs", "#![forbid(unsafe_code)]\n"),
    ])
    .unwrap();
    // Five edges, one in each form, and one for the crate that the table does not name.
    let kernel = "crates/nika-kernel/Cargo.toml";
    assert_eq!(
        spots(&v),
        [
            spot(kernel, 5, "crate-edges"),
            spot(kernel, 6, "crate-edges"),
            spot(kernel, 7, "crate-edges"),
            spot(kernel, 10, "crate-edges"),
            spot(kernel, 12, "crate-edges"),
            spot("crates/nika-new/Cargo.toml", 1, "crate-edges"),
        ]
    );
}

#[test]
fn pos_allowed_edges_and_dev_dependencies_pass() {
    let host = r#"
[lints]
workspace = true
[dependencies]
nika-kernel.workspace = true
nika-screen.workspace = true
nika-platform = { workspace = true, features = ["test-fakes"] }
nika-claude.workspace = true
serde.workspace = true
"#;
    let kernel = "[lints]\nworkspace = true\n[dev-dependencies]\nnika-platform.workspace = true\n";
    let v = check(&[
        ("crates/nika-host/Cargo.toml", host),
        ("crates/nika-kernel/Cargo.toml", kernel),
    ])
    .unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_crlf_in_crates_or_ui_is_reported() {
    let v = check(&[
        ("crates/nika-kernel/src/x.rs", "//! x\r\n"),
        ("ui/app.js", "let a = 1;\r\n"),
        ("ui/icon.png", "\0\r\n"),
    ])
    .unwrap();
    assert_eq!(rules_hit(&v), ["lf-only"; 2]);
}
