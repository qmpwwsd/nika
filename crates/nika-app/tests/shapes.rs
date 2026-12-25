//! The fake host's fixtures have the shapes of the kernel's types, so the page is built against
//! what a host will send. Also the CI step that keeps HTTP and TLS crates out of the builds.

use std::fs;
use std::path::Path;

use nika_kernel::ops::OpName;
use nika_kernel::proto::{HelloReply, StatusData, Topic};
use nika_kernel::view::Snapshot;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn read(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(file);
    let text = fs::read_to_string(path);
    assert!(text.is_ok(), "{file}");
    text.unwrap_or_default()
}

fn json_of(file: &str) -> Value {
    let value = serde_json::from_str(&read(file));
    assert!(value.is_ok(), "{file}");
    value.unwrap_or_default()
}

fn fixture(name: &str) -> Value {
    json_of(&format!("ui/dev/fixtures/{name}"))
}

fn ops() -> Value {
    json_of("ui/dev/ops.json")
}

/// The fixture read into the kernel's type and written out again.
fn survives<T: DeserializeOwned + Serialize>(value: &Value) -> Result<Value, String> {
    let typed: T = serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
    serde_json::to_value(typed).map_err(|error| error.to_string())
}

fn through(kind: &str, value: &Value) -> Result<Value, String> {
    match kind {
        "HelloReply" => survives::<HelloReply>(value),
        "StatusData" => survives::<StatusData>(value),
        "Snapshot" => survives::<Snapshot>(value),
        other => Err(format!("no kernel type {other}")),
    }
}

/// The names and entries of one list of `ops.json`, never empty.
fn listed(list: &str) -> Vec<(String, Value)> {
    let entries: Vec<(String, Value)> = ops()[list]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, entry)| (name.clone(), entry.clone()))
        .collect();
    assert!(!entries.is_empty(), "{list}");
    entries
}

#[test]
fn pos_each_kernel_fixture_survives_the_kernel_type() {
    let mut cases: Vec<(String, String)> = listed("kernel")
        .into_iter()
        .map(|(_, entry)| {
            let text = |field: &str| entry[field].as_str().unwrap_or_default().to_owned();
            (text("fixture"), text("type"))
        })
        .collect();
    for snapshot in ["snapshot-empty.json", "snapshot-many.json"] {
        cases.push((snapshot.to_owned(), "Snapshot".to_owned()));
    }
    for (file, kind) in cases {
        let value = fixture(&file);
        assert_eq!(through(&kind, &value), Ok(value), "{file}");
    }
}

#[test]
fn neg_a_fixture_with_an_extra_field_fails() {
    let mut value = fixture("snapshot-busy.json");
    let row = &mut value["groups"][0]["sessions"][0];
    assert!(row.is_object());
    row["x"] = json!(1);
    assert_ne!(through("Snapshot", &value), Ok(value.clone()));
}

#[test]
fn neg_a_spec_only_op_is_not_in_the_kernel_yet() {
    let ops = ops();
    let names = ops["spec_only"].as_array().cloned().unwrap_or_default();
    assert_ne!(names, Vec::<Value>::new());
    for name in names {
        let name = name.as_str().unwrap_or_default().to_owned();
        assert_eq!(
            OpName::parse(&name),
            None,
            "{name} is a kernel op now: move it to `kernel` or `host_wire` in ui/dev/ops.json"
        );
    }
}

#[test]
fn pos_every_listed_op_is_a_kernel_op() {
    for list in ["kernel", "host_wire"] {
        for (name, entry) in listed(list) {
            if entry["event"] == true {
                assert!(Topic::ALL.iter().any(|topic| json!(topic) == name.as_str()));
            } else {
                assert!(OpName::parse(&name).is_some(), "{name}");
            }
        }
    }
}

/// The names between `start` and `end` in `text`, without quotes and commas.
fn names_between<'a>(text: &'a str, start: &str, end: &str) -> Vec<&'a str> {
    let list = text
        .split_once(start)
        .and_then(|(_, rest)| rest.split_once(end))
        .map_or("", |(list, _)| list);
    list.split([' ', ',', '\n', '|'])
        .map(|name| name.trim_matches('"'))
        .filter(|name| !name.is_empty())
        .collect()
}

#[test]
fn pos_the_ci_step_reads_the_tree_with_every_feature_for_each_target() {
    let workflow = read(".github/workflows/ci.yml");
    assert_eq!(
        names_between(&workflow, "for target in ", "; do"),
        [
            "aarch64-apple-darwin",
            "x86_64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
            "x86_64-pc-windows-msvc",
        ]
    );
    let command = "cargo tree --locked --workspace --all-features --prefix none -e normal,build --target \"$target\"";
    assert!(workflow.contains(command));
}

#[test]
fn pos_the_ci_step_looks_for_the_network_crates_of_the_architecture_test() {
    let test = read("crates/nika-host/tests/architecture/supply_chain.rs");
    let constant = names_between(&test, "const NETWORK_CRATES: &[&str] = &[", "];");
    let workflow = read(".github/workflows/ci.yml");
    let step = names_between(&workflow, "network_crates='", "'");
    assert!(constant.len() > 10);
    assert_eq!(step, constant);
}
