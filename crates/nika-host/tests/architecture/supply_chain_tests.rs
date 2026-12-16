//! The tests of the supply-chain rules, on the real lock and manifests and on synthetic ones.

use std::fs;
use std::io;
use std::path::Path;

use nika_platform::testing::TempDir;

use crate::rules::Violation;
use crate::supply_chain::{NETWORK_CRATES, check_lock, check_manifests, manifests};
use crate::{rules_hit, spot, spots, workspace_root, write};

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

#[test]
fn neg_spaced_features_header_is_read() {
    let v = check(&["[ features ]\ndefault = [\"test-fakes\"]\n"]).unwrap();
    assert_eq!(
        spots(&v),
        [spot("crates/x0/Cargo.toml", 2, "test-fakes-not-default")]
    );
}

#[test]
fn neg_spaced_dependency_header_is_read() {
    let forms = [
        "[ dependencies ]\nfake-claude.workspace = true\n",
        "[  build-dependencies  ] # shipped\nfake-claude.workspace = true\n",
    ];
    for form in forms {
        let v = check(&[form]).unwrap();
        let at = spot("crates/x0/Cargo.toml", 2, "fake-claude-dev-only");
        assert_eq!(spots(&v), [at], "{form}");
    }
}

#[test]
fn pos_spaced_dev_dependency_header_passes() {
    let v = check(&["[ dev-dependencies ]\nfake-claude.workspace = true\n"]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_multi_line_inline_features_are_read() {
    let manifest = "[dependencies]\nnika-host = { path = \"../nika-host\", features = [\n  \"test-fakes\",\n] }\n";
    let v = check(&[manifest]).unwrap();
    assert_eq!(
        spots(&v),
        [spot("crates/x0/Cargo.toml", 3, "test-fakes-dev-only")]
    );
}
