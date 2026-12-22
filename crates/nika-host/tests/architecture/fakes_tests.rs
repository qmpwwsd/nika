//! The rule `test-fakes-only`: the text of `nika _host`'s test hook is named only below a module
//! that a release build does not compile, and a module named `fakes` is declared only behind the
//! same gate, so the adapters of a test build never reach a release build.

use crate::{check, rules_hit, spot, spots};

const COMMANDS: &str = "crates/nika-cli/src/cmd/mod.rs";
const STATUS: &str = "crates/nika-cli/src/cmd/status.rs";
const FAKES: &str = "crates/nika-cli/src/cmd/host_fakes.rs";

/// A line of code that names the hook.
const NAMES: &str = "const FLAG: &str = \"--test-config\";\n";

/// The declarations of a `cmd` module whose `host_fakes` is gated.
const GATED: &str =
    "//! Commands.\nmod status;\n#[cfg(feature = \"test-fakes\")]\npub(crate) mod host_fakes;\n";

#[test]
fn neg_test_config_outside_its_cfg_module() {
    let v = check(&[(COMMANDS, GATED), (STATUS, NAMES), (FAKES, NAMES)]).unwrap();
    assert_eq!(spots(&v), [spot(STATUS, 1, "test-fakes-only")]);
}

#[test]
fn pos_test_config_in_a_module_gated_on_one_line() {
    let declared = "#[cfg(feature = \"test-fakes\")] mod host_fakes;\n";
    let v = check(&[(COMMANDS, declared), (FAKES, NAMES)]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_test_config_in_a_module_without_the_gate() {
    let undeclared = check(&[(FAKES, NAMES)]).unwrap();
    assert_eq!(rules_hit(&undeclared), ["test-fakes-only"]);
    for declared in [
        "mod host_fakes;\n",
        "#[cfg(feature = \"other\")]\nmod host_fakes;\n",
        "#[cfg(not(feature = \"test-fakes\"))]\nmod host_fakes;\n",
        "#[cfg(feature = \"test-fakes\")]\nmod status;\nmod host_fakes;\n",
    ] {
        let v = check(&[(COMMANDS, declared), (FAKES, NAMES)]).unwrap();
        assert_eq!(rules_hit(&v), ["test-fakes-only"], "{declared}");
    }
}

#[test]
fn neg_a_comment_names_the_test_config_too() {
    let text = "//! Reads `--test-config`.\nfn f() {}\n// test-config\n";
    let v = check(&[(STATUS, text)]).unwrap();
    assert_eq!(
        spots(&v),
        [
            spot(STATUS, 1, "test-fakes-only"),
            spot(STATUS, 3, "test-fakes-only")
        ]
    );
}

#[test]
fn neg_a_fakes_module_declared_without_the_gate() {
    for declared in [
        "mod fakes;\n",
        "pub(crate) mod fakes;\n",
        "pub mod fakes;\n",
        "#[cfg(feature = \"other\")]\npub(crate) mod fakes;\n",
        "#[cfg(not(feature = \"test-fakes\"))]\nmod fakes;\n",
        "#[cfg(test)]\npub(crate) mod fakes;\n",
        "#[cfg(feature = \"test-fakes\")]\nmod status;\nmod fakes;\n",
    ] {
        let v = check(&[(COMMANDS, declared)]).unwrap();
        assert_eq!(rules_hit(&v), ["test-fakes-only"], "{declared}");
    }
}

#[test]
fn neg_an_ungated_fakes_module_is_named_by_its_line() {
    let declared =
        "//! Commands.\nmod status;\n#[cfg(feature = \"other\")]\npub(crate) mod fakes;\n";
    let v = check(&[(COMMANDS, declared)]).unwrap();
    assert_eq!(spots(&v), [spot(COMMANDS, 4, "test-fakes-only")]);
}

#[test]
fn neg_each_ungated_fakes_declaration_is_named_even_when_another_is_gated() {
    let gated = "#[cfg(feature = \"test-fakes\")]\nmod fakes;\n";
    let ungated = "mod fakes;\n";
    let v = check(&[
        (COMMANDS, gated),
        ("crates/nika-cli/src/other/mod.rs", ungated),
    ])
    .unwrap();
    assert_eq!(
        spots(&v),
        [spot(
            "crates/nika-cli/src/other/mod.rs",
            1,
            "test-fakes-only"
        )]
    );
}

#[test]
fn pos_a_fakes_module_declared_behind_the_gate() {
    for declared in [
        "#[cfg(feature = \"test-fakes\")]\nmod fakes;\n",
        "#[cfg(feature = \"test-fakes\")]\npub(crate) mod fakes;\n",
        "#[cfg(feature = \"test-fakes\")] pub(crate) mod fakes;\n",
        "#[cfg(feature = \"test-fakes\")]\n#[allow(dead_code, reason = \"x\")]\npub mod fakes;\n",
    ] {
        let v = check(&[(COMMANDS, declared)]).unwrap();
        assert!(v.is_empty(), "{declared}: {v:#?}");
    }
}

#[test]
fn pos_modules_with_other_names_are_not_the_fakes_rule() {
    let declared = "mod fake;\nmod fakes_tests;\nmod host_fakes;\n#[cfg(test)]\nmod fakeset;\n";
    let v = check(&[(COMMANDS, declared)]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn pos_test_config_below_a_gated_module_passes() {
    let root =
        "//! Synthetic.\n#![forbid(unsafe_code)]\n#[cfg(feature = \"test-fakes\")]\nmod fakes;\n";
    let v = check(&[
        ("crates/nika-cli/src/main.rs", root),
        ("crates/nika-cli/src/fakes/mod.rs", "mod hook;\n"),
        ("crates/nika-cli/src/fakes/hook.rs", NAMES),
    ])
    .unwrap();
    assert!(v.is_empty(), "{v:#?}");
}
