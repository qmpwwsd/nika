//! The tests of the crate-edge, crate-lints and crate-root rules, on synthetic manifests and trees.

use std::io;

use nika_platform::testing::TempDir;

use crate::rules::{self, Violation};
use crate::{check, spot, spots, write};

/// The head of a manifest that inherits the workspace lints; the body starts on line 3.
const LINTS: &str = "[lints]\nworkspace = true\n";

const KERNEL_MANIFEST: &str = "crates/nika-kernel/Cargo.toml";

/// The violations of a `nika-kernel` whose manifest is [`LINTS`] and `body`.
fn kernel_edges(body: &str) -> io::Result<Vec<Violation>> {
    check(&[(KERNEL_MANIFEST, &format!("{LINTS}{body}"))])
}

#[test]
fn neg_build_dependency_on_a_forbidden_crate_is_reported() {
    let body = "[build-dependencies]\nnika-host = { path = \"../nika-host\" }\n\
                [build-dependencies.nika-screen]\nworkspace = true\n";
    let v = kernel_edges(body).unwrap();
    let at = |line| spot(KERNEL_MANIFEST, line, "crate-edges");
    assert_eq!(spots(&v), [at(4), at(5)]);
}

#[test]
fn neg_target_build_dependency_is_reported() {
    let body = "[target.'cfg(unix)'.build-dependencies]\nnika-host.workspace = true\n\
                [target.'cfg(windows)'.build-dependencies.nika-cli]\nworkspace = true\n";
    let v = kernel_edges(body).unwrap();
    let at = |line| spot(KERNEL_MANIFEST, line, "crate-edges");
    assert_eq!(spots(&v), [at(4), at(5)]);
}

#[test]
fn neg_dotted_package_key_is_reported() {
    let body = "[dependencies]\nhost.path = \"../nika-host\"\nhost.package = \"nika-host\"\n";
    let v = kernel_edges(body).unwrap();
    assert_eq!(spots(&v), [spot(KERNEL_MANIFEST, 5, "crate-edges")]);
    assert_eq!(v[0].detail, "`nika-kernel` must not depend on `nika-host`");
}

#[test]
fn neg_spaced_dependencies_header_is_read() {
    let v = kernel_edges("[ dependencies ]\nnika-host.workspace = true\n").unwrap();
    assert_eq!(spots(&v), [spot(KERNEL_MANIFEST, 4, "crate-edges")]);
}

#[test]
fn pos_spaced_lints_header_is_read() {
    let v = check(&[(KERNEL_MANIFEST, "[ lints ]\nworkspace = true\n")]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn pos_dev_dependency_on_any_crate_passes() {
    let body = "[dev-dependencies]\nnika-host.workspace = true\n\
                renamed = { package = \"nika-cli\", path = \"../nika-cli\" }\n\
                alias.package = \"nika-claude\"\n\
                [target.'cfg(unix)'.dev-dependencies]\nnika-app = { workspace = true }\n\
                [dev-dependencies.nika-platform]\nworkspace = true\n\
                [target.'cfg(unix)'.dev-dependencies.other]\npackage = \"nika-cli\"\n";
    let v = kernel_edges(body).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_forbidden_edge_names_its_file_and_line() {
    let v = kernel_edges("[dependencies]\nnika-host.workspace = true\n").unwrap();
    assert_eq!(spots(&v), [spot(KERNEL_MANIFEST, 4, "crate-edges")]);
    assert_eq!(v[0].detail, "`nika-kernel` must not depend on `nika-host`");
    // A crate that the table does not name is reported at the first line of its manifest.
    let v = check(&[("crates/nika-new/Cargo.toml", LINTS)]).unwrap();
    assert_eq!(
        spots(&v),
        [spot("crates/nika-new/Cargo.toml", 1, "crate-edges")]
    );
    assert_eq!(v[0].detail, "`nika-new` is not in the crate table");
}

#[test]
fn neg_crate_without_a_root_is_reported() {
    // `check` always gives a crate a root, so the tree is built by hand: a module without a root,
    // and a crate with a manifest only.
    let dir = TempDir::new().unwrap();
    write(dir.path(), "crates/nika-kernel/Cargo.toml", LINTS).unwrap();
    write(dir.path(), "crates/nika-kernel/src/util.rs", "//! x\n").unwrap();
    write(dir.path(), "crates/nika-screen/Cargo.toml", LINTS).unwrap();
    let v = rules::check_workspace(dir.path());
    assert_eq!(
        spots(&v),
        [
            spot("crates/nika-kernel/src/lib.rs", 1, "forbid-unsafe"),
            spot("crates/nika-screen/src/lib.rs", 1, "forbid-unsafe"),
        ]
    );
    assert_eq!(v[0].detail, "no crate root");
}

#[test]
fn pos_only_nika_cli_may_depend_on_fake_claude() {
    let optional = "[dependencies]\nfake-claude = { workspace = true, optional = true }\n";
    let manifest = |krate: &str| format!("crates/{krate}/Cargo.toml");
    let cli = format!("{LINTS}{optional}");
    let v = check(&[(&manifest("nika-cli"), &cli)]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
    // `fake-claude` itself depends on no internal crate, and no other crate may depend on it.
    for krate in ["nika-host", "nika-kernel", "nika-platform", "nika-app"] {
        let file = manifest(krate);
        let v = check(&[(&file, &cli)]).unwrap();
        assert_eq!(spots(&v), [spot(&file, 4, "crate-edges")], "{krate}");
        assert_eq!(
            v[0].detail,
            format!("`{krate}` must not depend on `fake-claude`")
        );
    }
    let fake = format!("{LINTS}[dependencies]\nnika-kernel.workspace = true\n");
    let file = manifest("fake-claude");
    let v = check(&[(&file, &fake)]).unwrap();
    assert_eq!(spots(&v), [spot(&file, 4, "crate-edges")]);
}

#[test]
fn pos_binary_crate_root_counts() {
    let root = "//! x\n#![forbid(unsafe_code)]\n";
    let v = check(&[("crates/nika-cli/src/main.rs", root)]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}
