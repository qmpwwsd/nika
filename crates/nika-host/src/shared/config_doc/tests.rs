use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_platform::paths::Paths;
#[cfg(unix)]
use nika_platform::private_fs::FsError;
use nika_platform::private_fs::ensure_private_dir;
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;
use serde_json::{Map, Value, json};

use super::*;
use crate::shared::clock::FakeClock;

const NOT_AN_OBJECT: &str = "config.json is not a JSON object; defaults are used and nothing is \
                             saved until you fix or remove the file";
#[cfg(unix)]
const NOT_SAFE: &str = "config.json could not be read safely; defaults are used and nothing is \
                        saved until you fix or remove the file";
const TOO_BIG: &str = "config.json is over 256 KiB; defaults are used and nothing is saved until \
                       you fix or remove the file";
const BAD_VERSION: &str = "config.json has a version this nika does not know; defaults are used \
                           and nothing is saved until you fix or remove the file";

/// Owns `n`, an integer from 0 to 9, default 1. It drops `old`.
struct Num;

impl Section for Num {
    fn keys(&self) -> &'static [&'static str] {
        &["n"]
    }

    fn normalize(
        &self,
        doc: &Map<String, Value>,
        warnings: &mut Vec<String>,
        dropped: &mut Vec<&'static str>,
    ) -> Map<String, Value> {
        if doc.contains_key("old") {
            dropped.push("old");
        }
        let n = match doc.get("n") {
            None => 1,
            Some(v) => v.as_u64().filter(|n| *n <= 9).unwrap_or_else(|| {
                warnings.push("n: must be an integer from 0 to 9; default used".to_owned());
                1
            }),
        };
        Map::from_iter([("n".to_owned(), json!(n))])
    }
}

/// Owns `t`, any string, default `"a"`. It reads the legacy key `u`.
struct Txt;

impl Section for Txt {
    fn keys(&self) -> &'static [&'static str] {
        &["t"]
    }

    fn legacy(&self) -> &'static [&'static str] {
        &["u"]
    }

    fn normalize(
        &self,
        doc: &Map<String, Value>,
        _warnings: &mut Vec<String>,
        _dropped: &mut Vec<&'static str>,
    ) -> Map<String, Value> {
        let t = doc.get("t").and_then(Value::as_str).unwrap_or("a");
        Map::from_iter([("t".to_owned(), json!(t))])
    }
}

/// Owns `l`, strings, default `[]`.
struct List;

impl Section for List {
    fn keys(&self) -> &'static [&'static str] {
        &["l"]
    }

    fn normalize(
        &self,
        doc: &Map<String, Value>,
        _warnings: &mut Vec<String>,
        _dropped: &mut Vec<&'static str>,
    ) -> Map<String, Value> {
        let l = doc.get("l").cloned().unwrap_or_else(|| json!([]));
        Map::from_iter([("l".to_owned(), l)])
    }
}

struct Setup {
    /// Holds the folder of the test for as long as the store is used.
    _tmp: TempDir,
    paths: Paths,
    store: ConfigStore,
}

impl Setup {
    /// A store in a temp folder whose config folder is private and empty.
    fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        let state = tmp.path().join("s");
        let paths = Paths {
            config: tmp.path().join("c"),
            run: state.join("run"),
            state,
        };
        let owner = current_owner().unwrap();
        ensure_private_dir(&paths.config, &owner).unwrap();
        let store = ConfigStore::new(
            &paths,
            owner,
            vec![Arc::new(Num), Arc::new(Txt), Arc::new(List)],
            Arc::new(FakeClock::new()),
        );
        Self {
            _tmp: tmp,
            paths,
            store,
        }
    }

    fn file(&self) -> PathBuf {
        self.paths.config_file()
    }

    fn write(&self, text: &str) {
        fs::write(self.file(), text).unwrap();
    }

    fn text(&self) -> String {
        fs::read_to_string(self.file()).unwrap()
    }

    fn set(&self, key: &str, value: &Value) -> Result<Map<String, Value>, ErrorBody> {
        self.store.update(&|d| {
            d.insert(key.to_owned(), value.clone());
            Ok(())
        })
    }

    /// The length of the file written with an empty `t`.
    fn len_with_empty_t(&self) -> usize {
        self.set("t", &json!("")).unwrap();
        self.text().len()
    }
}

fn defaults() -> Value {
    json!({"n": 1, "t": "a", "l": []})
}

#[test]
fn pos_missing_file_gives_defaults_and_no_warning() {
    let s = Setup::new();
    let l = s.store.load();
    assert_eq!(Value::Object(l.doc), defaults());
    assert_eq!(l.warnings, Vec::<String>::new());
    assert_eq!(l.state, FileState::Missing);
}

#[test]
fn pos_update_writes_version_2_pretty_with_a_newline() {
    let s = Setup::new();
    s.set("n", &json!(5)).unwrap();
    assert_eq!(
        s.text(),
        "{\n  \"version\": 2,\n  \"n\": 5,\n  \"t\": \"a\",\n  \"l\": []\n}\n"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode(&s.file()), 0o600);
        assert_eq!(mode(&s.paths.config), 0o700);
    }
}

#[test]
fn neg_garbage_falls_back_to_defaults_with_one_warning() {
    for text in ["", "nul", "[]", "{", "\"x\"", "3"] {
        let s = Setup::new();
        s.write(text);
        let l = s.store.load();
        assert_eq!(Value::Object(l.doc), defaults(), "{text:?}");
        assert_eq!(l.state, FileState::Garbage, "{text:?}");
        assert_eq!(l.warnings, [NOT_AN_OBJECT], "{text:?}");
        let error = s.set("n", &json!(2)).unwrap_err();
        assert_eq!(error.code, ErrorCode::Unavailable, "{text:?}");
        assert_eq!(s.text(), text);
    }
}

#[test]
fn neg_garbage_config_refuses_every_write() {
    let s = Setup::new();
    s.write("{");
    let same = s.store.update(&|_| Ok(()));
    let changed = s.set("n", &json!(2));
    let failing = s.store.update(&|_| Err(refusal(ErrorCode::NotFound)));
    for result in [same, changed, failing] {
        assert_eq!(result.unwrap_err().code, ErrorCode::Unavailable);
    }
    assert_eq!(s.text(), "{");
    // Removing the file is the way out.
    fs::remove_file(s.file()).unwrap();
    s.set("n", &json!(2)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&s.text()).unwrap()["n"], 2);
}

#[test]
fn pos_a_change_that_changes_nothing_writes_nothing() {
    let s = Setup::new();
    let compact = r#"{"version":2,"n":4}"#;
    s.write(compact);
    let doc = s.store.update(&|_| Ok(())).unwrap();
    assert_eq!(doc["n"], 4);
    assert_eq!(s.text(), compact);
}

#[test]
fn neg_a_bad_value_falls_back_and_an_unknown_key_is_dropped() {
    let s = Setup::new();
    s.write("{\"version\":2,\"n\":\"x\",\"t\":\"b\",\"zz\":1,\"a\\u001b[31mb\":2}");
    let l = s.store.load();
    assert_eq!(
        l.warnings,
        [
            "n: must be an integer from 0 to 9; default used",
            "unknown key ab dropped",
            "unknown key zz dropped"
        ]
    );
    assert_eq!(l.doc["t"], json!("b"));
    assert_eq!(l.state, FileState::Read);
}

#[test]
fn neg_an_unknown_key_that_cleans_to_nothing_is_named_with_a_question_mark() {
    let s = Setup::new();
    s.write("{\"version\":2,\"\\u001b\":1}");
    assert_eq!(s.store.load().warnings, ["unknown key ? dropped"]);
}

#[test]
fn neg_a_key_a_section_dropped_from_a_v2_file_is_warned_once() {
    let s = Setup::new();
    s.write(r#"{"version":2,"old":1}"#);
    assert_eq!(s.store.load().warnings, ["unknown key old dropped"]);
}

#[test]
fn pos_a_legacy_key_gives_no_warning() {
    let s = Setup::new();
    s.write(r#"{"version":2,"u":1}"#);
    assert_eq!(s.store.load().warnings, Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn neg_a_linked_config_is_not_read_and_never_replaced() {
    let s = Setup::new();
    // Outside the config folder, in the test's temp folder.
    let other = s.paths.config.with_file_name("other.json");
    let text = r#"{"version":2,"n":7}"#;
    fs::write(&other, text).unwrap();
    std::os::unix::fs::symlink(&other, s.file()).unwrap();
    let l = s.store.load();
    assert_eq!(l.warnings, [NOT_SAFE]);
    assert_eq!(l.state, FileState::Unreadable(FsError::Link));
    assert_eq!(l.doc["n"], json!(1));
    let error = s.store.update(&|_| Ok(())).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
    assert!(fs::symlink_metadata(s.file()).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&other).unwrap(), text);
}

#[test]
fn neg_an_unknown_version_is_never_replaced() {
    for version in [json!(1), json!(3), json!("2"), json!(null)] {
        let s = Setup::new();
        let text = json!({"version": version, "n": 2}).to_string();
        s.write(&text);
        let l = s.store.load();
        assert_eq!(l.warnings, [BAD_VERSION], "{text}");
        assert_eq!(l.state, FileState::UnknownVersion, "{text}");
        assert_eq!(l.doc["n"], json!(1), "{text}");
        let error = s.set("n", &json!(3)).unwrap_err();
        assert_eq!(error.code, ErrorCode::Unavailable, "{text}");
        assert_eq!(s.text(), text);
    }
}

#[test]
fn pos_a_file_of_exactly_the_cap_is_written_and_loads_back() {
    let s = Setup::new();
    let t = "a".repeat(262_144 - s.len_with_empty_t());
    s.set("t", &json!(t)).unwrap();
    assert_eq!(s.text().len(), 262_144);
    let l = s.store.load();
    assert_eq!(l.state, FileState::Read);
    assert_eq!(l.doc["t"], json!(t));
}

#[test]
fn neg_one_byte_over_the_cap_is_config_full_and_the_file_stays() {
    let s = Setup::new();
    let t = "a".repeat(262_145 - s.len_with_empty_t());
    let before = s.text();
    let e = s.set("t", &json!(t)).unwrap_err();
    assert_eq!(
        (e.code, e.reason.as_deref()),
        (ErrorCode::Conflict, Some("config-full"))
    );
    assert_eq!(e.detail, Some(json!({"max": 262_144})));
    assert_eq!(s.text(), before);
}

#[test]
fn neg_an_oversize_file_is_never_replaced() {
    let s = Setup::new();
    let text = "a".repeat(262_145);
    s.write(&text);
    let l = s.store.load();
    assert_eq!(l.warnings, [TOO_BIG]);
    assert_eq!(l.state, FileState::Oversize);
    let e = s.set("n", &json!(2)).unwrap_err();
    assert_eq!(
        (e.code, e.reason.as_deref()),
        (ErrorCode::Conflict, Some("config-full"))
    );
    assert_eq!(s.text(), text);
}

#[test]
fn neg_a_change_that_leaves_an_invalid_value_is_refused() {
    let s = Setup::new();
    s.set("n", &json!(4)).unwrap();
    let before = s.text();
    let e = s.set("n", &json!("x")).unwrap_err();
    assert_eq!(e.code, ErrorCode::Invalid);
    assert_eq!(
        e.detail,
        Some(json!({"warnings": ["n: must be an integer from 0 to 9; default used"]}))
    );
    assert_eq!(s.text(), before);
}

#[test]
fn neg_a_change_that_adds_an_unknown_key_is_refused() {
    let s = Setup::new();
    let e = s.set("zz", &json!(1)).unwrap_err();
    assert_eq!(e.code, ErrorCode::Invalid);
    assert!(!s.file().exists());
}

#[test]
fn neg_a_refused_change_does_not_block_or_lose_the_next() {
    let s = Setup::new();
    let e = s
        .store
        .update(&|_| Err(refusal(ErrorCode::NotFound)))
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    s.set("n", &json!(3)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&s.text()).unwrap()["n"], 3);
}

#[test]
fn neg_a_write_that_fails_is_unavailable() {
    let s = Setup::new();
    fs::remove_dir(&s.paths.config).unwrap();
    let e = s.set("n", &json!(3)).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unavailable);
    assert!(!s.paths.config.exists());
}

#[test]
fn pos_a_lock_poisoned_by_a_panic_is_taken_over() {
    let s = Setup::new();
    let panicked = thread::scope(|scope| {
        scope
            .spawn(|| s.store.update(&|_| panic!("a change that panics")))
            .join()
            .is_err()
    });
    assert!(panicked);
    s.set("n", &json!(3)).unwrap();
    assert_eq!(s.store.load().doc["n"], json!(3));
}

#[test]
fn pos_updates_from_ten_threads_all_land() {
    let s = Setup::new();
    thread::scope(|scope| {
        for i in 0..10 {
            let store = &s.store;
            scope.spawn(move || {
                store
                    .update(&|d| {
                        let l = d.get_mut("l").and_then(Value::as_array_mut).unwrap();
                        l.push(json!(i));
                        Ok(())
                    })
                    .unwrap();
            });
        }
    });
    let mut got: Vec<u64> = serde_json::from_value(s.store.load().doc["l"].clone()).unwrap();
    got.sort_unstable();
    assert_eq!(got, (0..10).collect::<Vec<u64>>());
}

#[test]
fn pos_update_reads_the_file_again_first() {
    let s = Setup::new();
    s.write(r#"{"version":2,"n":4}"#);
    s.set("t", &json!("z")).unwrap();
    let written: Value = serde_json::from_str(&s.text()).unwrap();
    assert_eq!((&written["n"], &written["t"]), (&json!(4), &json!("z")));
}
