//! The tests of the screen parser's rules: `vt100` without `std`, and release builds that unwind.

use super::{check, check_one, read};
use crate::rules::Violation;
use crate::supply_chain::{check_lock, check_manifests, check_profile};
use crate::{rules_hit, workspace_root, write};
use nika_platform::testing::TempDir;

/// The one line the root manifest may declare `vt100` with.
const ROOT_LINE: &str = "vt100 = { version = \"=0.18.1\", default-features = false }\n";

/// The violations of a synthetic workspace with a root manifest and one crate.
fn check_both(root: &str, member: &str) -> std::io::Result<Vec<Violation>> {
    let dir = TempDir::new()?;
    write(dir.path(), "Cargo.toml", root)?;
    write(dir.path(), "crates/x0/Cargo.toml", member)?;
    Ok(check_manifests(dir.path()))
}

#[test]
fn pos_release_builds_unwind() {
    let config = read(".cargo/config.toml");
    // An unreadable config would pass with nothing to check.
    assert!(config.contains("gate-test"));
    let v = check_profile(&read("Cargo.toml"), &config);
    assert!(v.is_empty(), "{v:#?}");
    // A panic in the screen parser must stay one agent's, so no other setting passes.
    for text in [
        "",
        "[profile.release]\npanic = \"abort\"\n",
        "[profile.dev]\npanic = \"unwind\"\n",
    ] {
        assert_eq!(
            rules_hit(&check_profile(text, "")),
            ["release-unwind"],
            "{text}"
        );
    }
}

/// A root manifest whose release builds unwind.
const UNWINDS: &str = "[profile.release]\npanic = \"unwind\"\n";

#[test]
fn neg_another_place_that_sets_panic_is_a_violation() {
    for config in [
        "[profile.release]\npanic = \"abort\"\n",
        "[profile.dist]\npanic = \"abort\"\n",
        "[profile]\nrelease = { panic = \"abort\" }\n",
        "profile.release.panic = \"abort\"\n",
    ] {
        let v = check_profile(UNWINDS, config);
        assert_eq!(rules_hit(&v), ["release-unwind"], "{config}");
    }
    for inheriting in [
        "[profile.dist]\ninherits = \"release\"\npanic = \"abort\"\n",
        "[profile.dist]\npanic = \"abort\"\ninherits = \"release\"\n",
        "[profile.a]\ninherits = \"release\"\n[profile.b]\ninherits = \"a\"\npanic = \"abort\"\n",
        "[profile]\ndist = { inherits = \"release\", panic = \"abort\" }\n",
    ] {
        let v = check_profile(&format!("{UNWINDS}{inheriting}"), "");
        assert_eq!(rules_hit(&v), ["release-unwind"], "{inheriting}");
    }
}

#[test]
fn pos_a_profile_that_keeps_unwinding_passes() {
    let manifest = format!(
        "{UNWINDS}[profile.dist]\ninherits = \"release\"\nlto = true\n\
         [profile.quick]\ninherits = \"dev\"\npanic = \"abort\"\n"
    );
    let v = check_profile(&manifest, "[alias]\nx = \"check\"\n");
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn pos_the_screen_parser_is_built_without_std() {
    // A wrong root would pass with nothing to check.
    assert!(read("crates/nika-screen/Cargo.toml").contains("vt100"));
    let mut v = check_manifests(&workspace_root());
    v.retain(|x| x.rule == "vt100-no-std");
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_std_for_the_screen_parser_is_a_violation() {
    for form in [
        "[dependencies]\nvt100 = \"=0.18.1\"\n",
        "[dependencies]\nvt100 = { version = \"=0.18.1\", default-features = true }\n",
        "[dependencies]\nvt100 = { workspace = true, default-features = true }\n",
        "[dependencies]\nvt100 = { workspace = true, features = [\"std\"] }\n",
        "[dev-dependencies]\nvt100.version = \"=0.18.1\"\n",
        "[dependencies]\nterm = { package = \"vt100\", version = \"=0.18.1\" }\n",
        "[dependencies.vt100]\nversion = \"=0.18.1\"\n",
        "[dependencies.vt100]\nworkspace = true\nfeatures = [\n  \"std\",\n]\n",
        "[features]\nfast = [\"vt100/std\"]\n",
        "[features]\nfast = [\"vt100?/std\"]\n",
        "[features]\nfast = [\"vte/std\"]\n",
        "[features]\nfast = [\"dep:vt100\"]\n",
        "[dependencies]\nvte = { version = \"0.15\", default-features = false }\n",
        // An inline table over two lines, the feature on the second.
        "[dependencies]\nvt100 = { workspace = true,\n  features = [\"std\"] }\n",
        // A quoted key.
        "[dependencies]\nvt100 = { workspace = true, \"default-features\" = true }\n",
        // A tab before `=`.
        "[dependencies]\nvt100 = { workspace = true, default-features\t= true }\n",
        // A rename of the key to another crate, and a table form that is off.
        "[dependencies]\nvt100 = { package = \"other\", version = \"1\" }\n",
        "[dependencies.vt100]\nversion = \"=0.18.1\"\ndefault-features = false\n",
        // A `#`, a `{` or a `[` inside a string neither starts a comment nor opens anything.
        "[dependencies]\nfoo = { git = \"https://x/y#z\" }\nvt100 = { workspace = true, features = [\"std\"] }\n",
        "[dependencies]\nfoo = { path = \"a{b\" }\nvt100 = { workspace = true, features = [\"std\"] }\n",
        "[dependencies]\nterm = { git = \"https://x/y#z\", package = \"vt100\" }\n",
        // Only the root may write the version line.
        "[dependencies]\nvt100 = { version = \"=0.18.1\", default-features = false }\n",
    ] {
        let v = check(&[form]).unwrap();
        assert_eq!(rules_hit(&v), ["vt100-no-std"], "{form}");
    }
    let root = "[workspace.dependencies]\nvt100 = \"=0.18.1\"\n";
    let v = check_one("Cargo.toml", root).unwrap();
    assert_eq!(rules_hit(&v), ["vt100-no-std"]);
}

/// Forms that the tables of dependencies do not show: dotted and inline keys, a header that holds
/// a `#` in a string, and an escaped quote before one.
#[test]
fn neg_the_screen_parser_outside_a_known_line_is_a_violation() {
    const HASH: &str = "[target.'cfg(feature = \"#\")'.dependencies";
    let std = "{ workspace = true, features = [\"std\"] }";
    let mut cases: Vec<(&str, String)> = Vec::new();
    for value in [std, "\"=0.18.1\""] {
        for text in [
            format!("dependencies.vt100 = {value}\n"),
            format!("dependencies = {{ vt100 = {value} }}\n"),
            format!("[target.'cfg(unix)']\ndependencies.vt100 = {value}\n"),
            format!("{HASH}]\nvt100 = {value}\n"),
        ] {
            cases.push(("crates/x0/Cargo.toml", text));
        }
        let root = format!("[workspace]\ndependencies.vt100 = {value}\n");
        cases.push(("Cargo.toml", root));
    }
    for text in [
        format!("{HASH}.vt100]\nworkspace = true\n"),
        "[dependencies]\nterm = { git = \"a\\\"#\", package = \"vt100\" }\n".to_owned(),
        // A string of three quotes holds quotes and may run over lines.
        "[dependencies]\nterm = { git = \"\"\"a\"b#c\"\"\", package = \"vt100\" }\n".to_owned(),
        "[dependencies]\nterm = { git = \"\"\"\n# \"\"\", package = \"vt100\" }\n".to_owned(),
        "[dependencies]\nterm = { git = '''a'b#c''', package = \"vt100\" }\n".to_owned(),
        "[dependencies]\nterm = { git = '''\n# ''', package = \"vt100\" }\n".to_owned(),
    ] {
        cases.push(("crates/x0/Cargo.toml", text));
    }
    let missed: Vec<String> = cases
        .iter()
        .filter(|(file, text)| rules_hit(&check_one(file, text).unwrap()) != ["vt100-no-std"])
        .map(|(file, text)| format!("{file}: {text:?}"))
        .collect();
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn pos_a_comment_another_name_and_a_hash_in_a_header_pass() {
    for form in [
        "# vt100 with std\n[dependencies] # vte\nvt100.workspace = true # not vte\n",
        "[dependencies]\nvt100-x = \"1\"\nvte_x = \"1\"\n",
        "[target.'cfg(feature = \"#\")'.dependencies]\nvt100.workspace = true\n",
    ] {
        let v = check(&[form]).unwrap();
        assert!(v.is_empty(), "{form}: {v:#?}");
    }
}

#[test]
fn neg_a_manifest_with_a_string_that_can_hide_a_name_is_a_violation() {
    for hidden in [
        "[package]\ndescription = \"\\u0076t100\"\n",
        "[package]\ndescription = \"\\U00000076t100\"\n",
        "[package]\ndescription = \"\\x76t100\"\n",
        "[package]\ndescription = \"\"\"a\"\"\"\n",
        "[package]\ndescription = '''a'''\n",
    ] {
        for file in ["Cargo.toml", "crates/x0/Cargo.toml"] {
            let v = check_one(file, hidden).unwrap();
            assert_eq!(rules_hit(&v), ["vt100-no-std"], "{file}: {hidden:?}");
        }
    }
}

#[test]
fn pos_a_manifest_with_plain_strings_passes() {
    let text = "[package]\ndescription = \"a \\\"quoted\\\" word\\n\"\nname = 'x'\n";
    let v = check_one("crates/x0/Cargo.toml", text).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_a_root_rename_of_the_screen_parser_is_a_violation() {
    let root = "[workspace.dependencies]\n\
                term = { package = \"vt100\", version = \"=0.18.1\", default-features = false }\n";
    // Behind the rename a crate's `std` no longer names `vt100`, so the rename itself is refused.
    for member in [
        "[dependencies]\nterm = { workspace = true, features = [\"std\"] }\n",
        "[features]\nx = [\"term/std\"]\n",
    ] {
        let v = check_both(root, member).unwrap();
        assert_eq!(rules_hit(&v), ["vt100-no-std"], "{member}");
    }
}

#[test]
fn pos_the_screen_parser_without_its_defaults_passes() {
    for form in [
        "[dependencies]\nvt100.workspace = true\n",
        "[dependencies]\nvt100 = { workspace = true }\n",
    ] {
        let v = check(&[form]).unwrap();
        assert!(v.is_empty(), "{form}: {v:#?}");
    }
    let root = format!("[workspace.dependencies]\n{ROOT_LINE}");
    let v = check_both(&root, "[dependencies]\nvt100.workspace = true\n").unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_a_second_user_of_vte_in_the_lock_is_a_violation() {
    let lock = "[[package]]\nname = \"vt100\"\ndependencies = [\n \"vte\",\n]\n\
                [[package]]\nname = \"other\"\ndependencies = [\n \"itoa\",\n \"vte 0.15.0\",\n]\n";
    let v = check_lock(lock);
    assert_eq!(rules_hit(&v), ["vt100-no-std"]);
    assert_eq!(v[0].detail, "other depends on vte");
}
