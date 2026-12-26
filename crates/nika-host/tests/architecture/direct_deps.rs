//! The crates from outside the workspace that any manifest may name: a new one is the owner's
//! approval, so it fails here until it is added to the list on purpose.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use crate::manifest::{declared, dependency_table, lines};
use crate::workspace_root;

/// Every direct dependency from outside the workspace, for any target and kind.
const APPROVED: &[&str] = &[
    "getrandom",
    "libc",
    "objc2-foundation",
    "portable-pty",
    "serde",
    "serde_json",
    "sha2",
    "tauri",
    "tauri-build",
    "tauri-plugin-autostart",
    "tauri-plugin-dialog",
    "tauri-plugin-notification",
    "tauri-plugin-single-instance",
    "unicode-width",
    "vt100",
    "windows",
];

/// The packages that a manifest declares in any table of dependencies.
fn named_in(text: &str) -> impl Iterator<Item = &str> {
    lines(text).filter_map(|(_, table, code)| {
        let (_, named) = dependency_table(table)?;
        // A header declares only as `[…dependencies.<name>]`; a line without `=` is a part of a
        // list that runs over lines.
        let declares = if code.starts_with('[') {
            named.is_some()
        } else {
            code.contains('=')
        };
        declared(code, named).filter(|_| declares)
    })
}

/// The names that `root` and its members declare, without the members themselves.
fn outside(root: &Path) -> io::Result<BTreeSet<String>> {
    let mut manifests = vec![fs::read_to_string(root.join("Cargo.toml"))?];
    let mut members = BTreeSet::new();
    for entry in fs::read_dir(root.join("crates"))? {
        let entry = entry?;
        members.insert(entry.file_name().to_string_lossy().into_owned());
        manifests.push(fs::read_to_string(entry.path().join("Cargo.toml"))?);
    }
    Ok(manifests
        .iter()
        .flat_map(|text| named_in(text))
        .filter(|name| !members.contains(*name))
        .map(str::to_owned)
        .collect())
}

#[test]
fn pos_the_workspace_names_exactly_the_approved_crates() {
    let names = outside(&workspace_root()).map_err(|error| error.to_string());
    let approved = APPROVED.iter().map(|&name| name.to_owned()).collect();
    assert_eq!(names, Ok(approved));
}

#[test]
fn neg_a_new_crate_is_seen_in_every_form() {
    let text = r#"
[package]
name = "x"
[features]
fast = ["not-a-dependency"]
[dependencies]
plain = "1"
dotted.workspace = true
renamed = { package = "real-name", version = "1" }
listed = { version = "1", features = [
    "a",
    "b",
] }
[dev-dependencies]
for-tests = "1"
[build-dependencies.for-the-build]
version = "1"
[target.'cfg(unix)'.dependencies]
for-unix = "1"
[workspace.dependencies]
for-all = "1"
"#;
    let names: Vec<&str> = named_in(text).collect();
    assert_eq!(
        names,
        [
            "plain",
            "dotted",
            "real-name",
            "listed",
            "for-tests",
            "for-the-build",
            "for-unix",
            "for-all",
        ]
    );
}
