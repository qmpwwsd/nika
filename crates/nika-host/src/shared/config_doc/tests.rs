use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_platform::paths::Paths;
use nika_platform::private_fs::ensure_private_dir;
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;
use serde_json::{Map, Value, json};

use super::*;
use crate::shared::clock::FakeClock;
use crate::shared::log::{HostLog, write_failures};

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
        let store = Self::store_over(&paths, vec![Arc::new(Num), Arc::new(Txt), Arc::new(List)]);
        Self {
            _tmp: tmp,
            paths,
            store,
        }
    }

    fn store_over(paths: &Paths, sections: Vec<Arc<dyn Section>>) -> ConfigStore {
        let owner = current_owner().unwrap();
        ConfigStore::new(
            paths,
            owner,
            sections,
            Arc::new(FakeClock::new()),
            Arc::new(|_, _| {}),
        )
    }

    /// A store that writes its failed writes to the host's log, as the host's does.
    fn logging(&self) -> ConfigStore {
        let log = Arc::new(HostLog::open(&self.paths).unwrap());
        ConfigStore::new(
            &self.paths,
            current_owner().unwrap(),
            vec![Arc::new(Num), Arc::new(Txt), Arc::new(List)],
            Arc::new(FakeClock::new()),
            write_failures(log),
        )
    }

    /// The lines of the log that say a write failed, without their time.
    fn write_failed_lines(&self) -> Vec<String> {
        let text = fs::read_to_string(self.paths.state.join("logs").join("host.log")).unwrap();
        text.lines()
            .filter_map(|line| line.split_once(' ').map(|(_, rest)| rest.to_owned()))
            .filter(|line| line.starts_with("write_failed"))
            .collect()
    }

    fn notice(&self) -> PathBuf {
        self.paths.migration_dir().join("notice.json")
    }

    /// The store of the next start of the host, over the same folders.
    fn next_start(&self) -> ConfigStore {
        Self::store_over(
            &self.paths,
            vec![Arc::new(Num), Arc::new(Txt), Arc::new(List)],
        )
    }

    /// The names of the backup folders of the migration: everything there but the notice.
    fn sets(&self) -> Vec<String> {
        let dir = self.paths.migration_dir();
        if !dir.is_dir() {
            return Vec::new();
        }
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != "notice.json")
            .collect();
        names.sort();
        names
    }

    /// Puts a file where the folder of the copies belongs, so that no copy can be made.
    fn block_the_copies(&self) {
        let owner = current_owner().unwrap();
        ensure_private_dir(&self.paths.state, &owner).unwrap();
        fs::write(self.paths.migration_dir(), "in the way").unwrap();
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
    assert_eq!(l.state, FileState::Unreadable);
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

// --- the migration of a file with no version ---------------------------------------------------

const NOTICE: &str = "Your nika 0.x settings were carried over. Fit and pane placement no longer \
                      exist and were removed.";
const NOT_MIGRATED: &str = "config.json from nika 0.x could not be copied or rewritten; it was \
                            left as it is, and nothing is saved until nika starts again and \
                            carries it over";

/// A 0.x file: no version, `old` is a setting that no longer exists.
const OLD_FILE: &str = r#"{"n":4,"t":"b","old":true}"#;

const MIGRATED_TEXT: &str = "{\n  \"version\": 2,\n  \"n\": 4,\n  \"t\": \"b\",\n  \"l\": []\n}\n";

/// What a load that migrated left out.
fn migrated(state: FileState) -> Vec<&'static str> {
    match state {
        FileState::Migrated { dropped } => dropped,
        other => panic!("not migrated: {other:?}"),
    }
}

/// The copy in the migration folder `set` of `s`.
fn copy_in(s: &Setup, set: &str) -> PathBuf {
    s.paths.migration_dir().join(set).join("config.json")
}

/// Owns nothing and drops `aa` and `old`, whatever the file holds.
struct Older;

impl Section for Older {
    fn keys(&self) -> &'static [&'static str] {
        &[]
    }

    fn normalize(
        &self,
        _doc: &Map<String, Value>,
        _warnings: &mut Vec<String>,
        dropped: &mut Vec<&'static str>,
    ) -> Map<String, Value> {
        dropped.extend(["aa", "old"]);
        Map::new()
    }
}

#[test]
fn pos_a_file_with_no_version_is_copied_byte_for_byte_and_written_as_version_2() {
    let s = Setup::new();
    s.write(OLD_FILE);
    assert_eq!(s.store.notices(), [] as [&str; 0]);

    let l = s.store.load();

    assert_eq!(migrated(l.state), ["old"]);
    let sets = s.sets();
    assert_eq!(sets.len(), 1);
    let copy = copy_in(&s, &sets[0]);
    assert_eq!(fs::read_to_string(&copy).unwrap(), OLD_FILE);
    assert_eq!(l.warnings, Vec::<String>::new());
    assert_eq!(l.doc["n"], json!(4));
    assert_eq!(s.text(), MIGRATED_TEXT);
    assert_eq!(s.store.notices(), [NOTICE]);
    assert_eq!(MIGRATION_NOTICE, NOTICE);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode(&copy), 0o600);
        assert_eq!(mode(copy.parent().unwrap()), 0o700);
        assert_eq!(mode(&s.paths.migration_dir()), 0o700);
        assert_eq!(mode(&s.file()), 0o600);
    }
}

#[test]
fn neg_a_second_load_and_a_second_start_migrate_nothing() {
    let s = Setup::new();
    s.write(OLD_FILE);
    s.store.load();
    assert_eq!(s.store.load().state, FileState::Read);

    let again = s.next_start();
    assert_eq!(again.load().state, FileState::Read);
    // Nothing is migrated, and the first migration is still to be shown.
    assert_eq!(again.notices(), [NOTICE]);
    assert_eq!(s.text(), MIGRATED_TEXT);
    assert_eq!(s.sets().len(), 1);
}

#[test]
fn pos_a_0x_file_with_nothing_to_drop_gives_no_notice() {
    let s = Setup::new();
    s.write(r#"{"n":4}"#);
    assert_eq!(migrated(s.store.load().state), [] as [&str; 0]);
    assert_eq!(s.store.notices(), [] as [&str; 0]);
}

#[test]
fn pos_dropped_names_are_each_once_in_the_order_first_seen() {
    let s = Setup::new();
    s.write(r#"{"old":1}"#);
    let store = Setup::store_over(&s.paths, vec![Arc::new(Num), Arc::new(Older)]);
    let l = store.load();
    assert_eq!(migrated(l.state), ["old", "aa"]);
    assert_eq!(l.warnings, Vec::<String>::new());
}

#[test]
fn pos_a_0x_file_saved_after_a_migration_is_migrated_again() {
    let s = Setup::new();
    s.write(OLD_FILE);
    s.store.load();

    s.write(r#"{"n":7}"#);
    let l = s.store.load();

    assert_eq!(migrated(l.state), [] as [&str; 0]);
    let sets = s.sets();
    assert_eq!(sets.len(), 2);
    // The clock stands still, so the second folder of a stamp sorts after the first.
    assert_eq!(
        fs::read_to_string(copy_in(&s, &sets[1])).unwrap(),
        r#"{"n":7}"#
    );
    // What the first migration dropped is still said.
    assert_eq!(s.store.notices(), [NOTICE]);
}

#[test]
fn pos_update_over_a_0x_file_migrates_first_and_then_changes() {
    let s = Setup::new();
    s.write(OLD_FILE);

    let doc = s.set("n", &json!(5)).unwrap();

    assert_eq!((&doc["n"], &doc["t"]), (&json!(5), &json!("b")));
    let written: Value = serde_json::from_str(&s.text()).unwrap();
    assert_eq!((&written["version"], &written["n"]), (&json!(2), &json!(5)));
    let sets = s.sets();
    assert_eq!(sets.len(), 1);
    let copy = s.paths.migration_dir().join(&sets[0]).join("config.json");
    assert_eq!(fs::read_to_string(copy).unwrap(), OLD_FILE);
    assert_eq!(s.store.notices(), [NOTICE]);
}

#[test]
fn pos_loads_from_ten_threads_migrate_once() {
    let s = Setup::new();
    s.write(OLD_FILE);
    let states: Vec<FileState> = thread::scope(|scope| {
        let loads: Vec<_> = (0..10)
            .map(|_| scope.spawn(|| s.store.load().state))
            .collect();
        loads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let done = states
        .iter()
        .filter(|state| matches!(state, FileState::Migrated { .. }))
        .count();
    assert_eq!(done, 1, "{states:?}");
    assert_eq!(s.sets().len(), 1);
}

#[test]
fn neg_a_failed_copy_leaves_the_0x_file_and_refuses_writes() {
    let s = Setup::new();
    s.write(OLD_FILE);
    s.block_the_copies();

    let l = s.store.load();

    assert_eq!(l.state, FileState::MigrationFailed);
    assert_eq!(l.warnings, [NOT_MIGRATED]);
    assert_eq!((&l.doc["n"], &l.doc["t"]), (&json!(4), &json!("b")));
    assert_eq!(s.text(), OLD_FILE);
    assert_eq!(s.store.notices(), [] as [&str; 0]);
    assert_eq!(
        s.set("n", &json!(2)).unwrap_err().code,
        ErrorCode::Unavailable
    );
    assert_eq!(s.text(), OLD_FILE);
    // The failure is remembered until the process ends; the next start tries again.
    fs::remove_file(s.paths.migration_dir()).unwrap();
    assert_eq!(s.store.load().state, FileState::MigrationFailed);
    assert_eq!(s.sets(), Vec::<String>::new());
    migrated(s.next_start().load().state);
    assert_eq!(s.text(), MIGRATED_TEXT);
}

/// A compact 0.x file of exactly the cap: the copy fits, the version 2 text does not.
#[test]
fn neg_a_failed_rewrite_makes_one_copy_however_often_it_is_loaded() {
    let s = Setup::new();
    let empty = r#"{"t":""}"#;
    let text = format!(r#"{{"t":"{}"}}"#, "a".repeat(262_144 - empty.len()));
    assert_eq!(text.len(), 262_144);
    s.write(&text);

    for _ in 0..2 {
        let l = s.store.load();
        assert_eq!(l.state, FileState::MigrationFailed);
        assert_eq!(l.warnings, [NOT_MIGRATED]);
    }
    assert_eq!(
        s.set("n", &json!(2)).unwrap_err().code,
        ErrorCode::Unavailable
    );

    assert_eq!(s.sets().len(), 1);
    assert_eq!(s.text(), text);
}

/// A store that has just failed to carry [`OLD_FILE`] over.
fn after_a_failed_migration() -> Setup {
    let s = Setup::new();
    s.write(OLD_FILE);
    s.block_the_copies();
    assert_eq!(s.store.load().state, FileState::MigrationFailed);
    s
}

#[test]
fn pos_after_a_failed_migration_a_later_version_2_file_is_read_and_written() {
    let s = after_a_failed_migration();
    s.write(r#"{"version":2,"n":6}"#);

    let l = s.store.load();
    assert_eq!(l.state, FileState::Read);
    assert_eq!(l.warnings, Vec::<String>::new());
    assert_eq!(l.doc["n"], json!(6));

    s.set("n", &json!(2)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&s.text()).unwrap()["n"], 2);
}

#[test]
fn pos_after_a_failed_migration_a_removed_file_is_missing_and_can_be_written() {
    let s = after_a_failed_migration();
    fs::remove_file(s.file()).unwrap();

    let l = s.store.load();
    assert_eq!(l.state, FileState::Missing);
    assert_eq!(l.warnings, Vec::<String>::new());

    s.set("n", &json!(2)).unwrap();
    let written: Value = serde_json::from_str(&s.text()).unwrap();
    assert_eq!((&written["version"], &written["n"]), (&json!(2), &json!(2)));
}

#[test]
fn neg_after_a_failed_migration_an_oversize_file_is_named_as_oversize() {
    let s = after_a_failed_migration();
    let text = "a".repeat(262_145);
    s.write(&text);

    let l = s.store.load();
    assert_eq!(l.state, FileState::Oversize);
    assert_eq!(l.warnings, [TOO_BIG]);

    let e = s.set("n", &json!(2)).unwrap_err();
    assert_eq!(
        (e.code, e.reason.as_deref()),
        (ErrorCode::Conflict, Some("config-full"))
    );
    assert_eq!(s.text(), text);
}

#[test]
fn neg_after_a_failed_migration_a_0x_file_that_turns_up_again_is_not_tried() {
    let s = after_a_failed_migration();
    s.write(r#"{"version":2,"n":6}"#);
    assert_eq!(s.store.load().state, FileState::Read);
    // A copy would work now.
    fs::remove_file(s.paths.migration_dir()).unwrap();
    s.write(OLD_FILE);

    assert_eq!(s.store.load().state, FileState::MigrationFailed);
    assert_eq!(
        s.set("n", &json!(2)).unwrap_err().code,
        ErrorCode::Unavailable
    );
    assert_eq!(s.sets(), Vec::<String>::new());
    assert_eq!(s.text(), OLD_FILE);
}

// --- the cap of the warnings --------------------------------------------------------------------

/// A version 2 file with `count` keys no section knows.
fn unknown_keys(count: usize) -> String {
    let mut object = Map::new();
    object.insert("version".to_owned(), json!(2));
    for i in 0..count {
        object.insert(format!("k{i:04}"), json!(1));
    }
    Value::Object(object).to_string()
}

#[test]
fn pos_50_warnings_are_all_given() {
    let s = Setup::new();
    s.write(&unknown_keys(50));
    let warnings = s.store.load().warnings;
    assert_eq!(warnings.len(), 50);
    assert_eq!(warnings[49], "unknown key k0049 dropped");
}

#[test]
fn neg_more_than_50_warnings_are_counted_in_one_last_line() {
    for (count, last) in [
        (51, "and 1 more problems in config.json"),
        (5000, "and 4950 more problems in config.json"),
    ] {
        let s = Setup::new();
        s.write(&unknown_keys(count));
        let warnings = s.store.load().warnings;
        assert_eq!(warnings.len(), 51, "{count}");
        assert_eq!(warnings[49], "unknown key k0049 dropped", "{count}");
        assert_eq!(warnings[50], last, "{count}");
    }
}

#[test]
fn neg_the_warning_of_the_file_is_among_the_lines_shown() {
    let s = Setup::new();
    let mut object = Map::new();
    for i in 0..60 {
        object.insert(format!("k{i:04}"), json!(1));
    }
    s.write(&Value::Object(object).to_string());
    s.block_the_copies();

    let warnings = s.store.load().warnings;

    assert_eq!(warnings.len(), 51);
    assert_eq!(warnings[0], NOT_MIGRATED);
    assert_eq!(warnings[50], "and 11 more problems in config.json");
}

#[test]
fn neg_the_warnings_of_a_refused_change_are_capped_too() {
    let s = Setup::new();
    let e = s
        .store
        .update(&|d| {
            for i in 0..60 {
                d.insert(format!("k{i:04}"), json!(1));
            }
            Ok(())
        })
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Invalid);
    let warnings = e.detail.unwrap()["warnings"].as_array().unwrap().clone();
    assert_eq!(warnings.len(), 51);
    assert_eq!(warnings[50], json!("and 10 more problems in config.json"));
}

/// A 0.x file whose `n` cannot be carried over, with nothing to drop.
const LOSSY_FILE: &str = r#"{"n":99}"#;

const LOST: &str = "n: must be an integer from 0 to 9; default used";

const LOSS_NOTICE: &str = "Some nika 0.x settings could not be carried over; the warnings name \
                           them. The old file is kept in the migration folder of nika's state \
                           folder.";

#[test]
fn pos_the_warnings_of_a_migration_are_given_by_every_later_load() {
    let s = Setup::new();
    s.write(LOSSY_FILE);

    let first = s.store.load();

    assert!(matches!(first.state, FileState::Migrated { .. }));
    assert_eq!(first.warnings, [LOST]);
    let later = s.store.load();
    assert_eq!(later.state, FileState::Read);
    assert_eq!(later.warnings, [LOST]);
    assert_eq!(s.store.load().warnings, [LOST]);
    // A new start of the host is told as well, as long as the app has not shown it.
    assert_eq!(s.next_start().load().warnings, [LOST]);
}

#[test]
fn pos_the_remembered_warnings_come_before_the_files_own() {
    let s = Setup::new();
    s.write(LOSSY_FILE);
    s.store.load();

    s.write(r#"{"version":2,"zz":1}"#);
    assert_eq!(s.store.load().warnings, [LOST, "unknown key zz dropped"]);
    s.write("not json");
    assert_eq!(s.store.load().warnings, [LOST, NOT_AN_OBJECT]);
}

#[test]
fn neg_the_remembered_warnings_never_refuse_an_update() {
    let s = Setup::new();
    s.write(LOSSY_FILE);

    let doc = s.set("n", &json!(5)).unwrap();

    assert_eq!(doc["n"], json!(5));
    assert_eq!(s.set("n", &json!(6)).unwrap()["n"], json!(6));
    assert_eq!(s.store.load().warnings, [LOST]);
}

#[test]
fn pos_a_lossy_migration_gives_the_second_notice() {
    let s = Setup::new();
    s.write(LOSSY_FILE);
    s.store.load();
    assert_eq!(s.store.notices(), [LOSS_NOTICE]);

    // With a dropped setting too, the notice of the drop comes first.
    let both = Setup::new();
    both.write(r#"{"n":99,"old":true}"#);
    both.store.load();
    assert_eq!(both.store.notices(), [NOTICE, LOSS_NOTICE]);
}

#[test]
fn neg_a_second_migration_replaces_the_remembered_warnings() {
    let s = Setup::new();
    s.write(LOSSY_FILE);
    s.store.load();

    s.write(r#"{"t":"c","zz":1}"#);
    assert_eq!(s.store.load().warnings, ["unknown key zz dropped"]);
    assert_eq!(s.store.load().warnings, ["unknown key zz dropped"]);
    assert_eq!(s.store.notices(), [LOSS_NOTICE]);

    s.write(r#"{"n":3}"#);
    assert_eq!(s.store.load().warnings, Vec::<String>::new());
    assert_eq!(s.store.load().warnings, Vec::<String>::new());
    assert_eq!(s.store.notices(), [] as [&str; 0]);
}

#[test]
fn neg_a_failed_migration_remembers_nothing() {
    let s = Setup::new();
    s.write(LOSSY_FILE);
    s.block_the_copies();

    assert_eq!(s.store.load().warnings, [NOT_MIGRATED, LOST]);
    assert_eq!(s.store.load().warnings, [NOT_MIGRATED, LOST]);
    assert_eq!(s.store.notices(), [] as [&str; 0]);
}

#[test]
fn neg_the_remembered_warnings_are_capped_apart_from_the_files_own() {
    let s = Setup::new();
    let mut old = Map::new();
    for i in 0..60 {
        old.insert(format!("k{i:04}"), json!(1));
    }
    s.write(&Value::Object(old).to_string());
    assert_eq!(s.store.load().warnings.len(), 51);

    s.write(&unknown_keys(52));
    let warnings = s.store.load().warnings;

    assert_eq!(warnings.len(), 102);
    assert_eq!(warnings[50], "and 10 more problems in config.json");
    assert_eq!(warnings[51], "unknown key k0000 dropped");
    assert_eq!(warnings[101], "and 2 more problems in config.json");
}

// --- the migration notice that outlives the host ------------------------------------------------

/// A 0.x file that drops a setting and cannot carry another one over.
const BOTH_FILE: &str = r#"{"n":99,"old":true}"#;

/// The notice file of a host that migrated [`BOTH_FILE`] and stopped.
fn after_a_migration() -> Setup {
    let s = Setup::new();
    s.write(BOTH_FILE);
    s.store.load();
    s
}

#[test]
fn pos_the_next_host_still_tells_the_migration() {
    let s = after_a_migration();

    let next = s.next_start();

    assert_eq!(next.load().warnings, [LOST]);
    assert_eq!(next.notices(), [NOTICE, LOSS_NOTICE]);
    // And the one after it.
    assert_eq!(s.next_start().notices(), [NOTICE, LOSS_NOTICE]);
}

#[test]
fn pos_the_notice_file_is_private_and_of_version_1() {
    let s = after_a_migration();

    let file: Value = serde_json::from_slice(&fs::read(s.notice()).unwrap()).unwrap();

    assert_eq!(file, json!({"v": 1, "dropped": true, "warnings": [LOST]}));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(s.notice()).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn neg_a_migration_with_nothing_to_tell_writes_no_notice_file() {
    let s = Setup::new();
    s.write(r#"{"n":3}"#);

    s.store.load();

    assert!(!s.notice().exists());
    assert_eq!(s.next_start().notices(), [] as [&str; 0]);
}

#[test]
fn pos_seen_ends_it_for_every_later_host() {
    let s = after_a_migration();
    let next = s.next_start();

    next.notices_seen().unwrap();

    assert!(!s.notice().exists());
    for store in [&next, &s.next_start()] {
        assert_eq!(store.notices(), [] as [&str; 0]);
        assert_eq!(store.load().warnings, Vec::<String>::new());
    }
    // The host that migrated says no more either.
    assert_eq!(s.store.notices(), [] as [&str; 0]);
}

#[test]
fn pos_seen_twice_is_fine() {
    let s = after_a_migration();
    s.store.notices_seen().unwrap();

    assert_eq!(s.store.notices_seen(), Ok(()));
    // Where there never was a migration, too.
    assert_eq!(Setup::new().store.notices_seen(), Ok(()));
}

#[test]
fn neg_a_command_that_reads_settings_does_not_end_it() {
    let s = after_a_migration();
    let next = s.next_start();

    next.load();
    next.notices();
    next.update(&|_| Ok(())).unwrap();
    next.update(&|d| {
        d.insert("n".to_owned(), json!(5));
        Ok(())
    })
    .unwrap();

    assert_eq!(s.next_start().notices(), [NOTICE, LOSS_NOTICE]);
}

#[test]
fn pos_a_later_migration_keeps_what_was_dropped_and_replaces_the_warnings() {
    let s = after_a_migration();
    s.write(r#"{"t":"c","zz":1}"#);

    let next = s.next_start();

    assert_eq!(next.load().warnings, ["unknown key zz dropped"]);
    assert_eq!(s.next_start().notices(), [NOTICE, LOSS_NOTICE]);
}

#[test]
fn neg_a_broken_notice_file_gives_the_general_notice() {
    let lines = vec!["x"; 52];
    let broken = [
        "not json".to_owned(),
        "[]".to_owned(),
        json!({"v": 2, "dropped": false, "warnings": []}).to_string(),
        json!({"v": 1, "dropped": "no", "warnings": []}).to_string(),
        json!({"v": 1, "dropped": false, "warnings": [1]}).to_string(),
        json!({"v": 1, "dropped": false, "warnings": lines}).to_string(),
        json!({"v": 1, "dropped": false, "warnings": ["a".repeat(65_536)]}).to_string(),
    ];
    for text in broken {
        let s = after_a_migration();
        fs::write(s.notice(), &text).unwrap();
        let next = s.next_start();

        assert_eq!(next.notices(), [NOTICE], "{text:.80}");
        assert_eq!(next.load().warnings, Vec::<String>::new(), "{text:.80}");
        // It is a regular file of the user, so seeing it removes it.
        next.notices_seen().unwrap();
        assert!(!s.notice().exists(), "{text:.80}");
    }
}

#[cfg(unix)]
#[test]
fn neg_a_linked_notice_file_is_never_followed_or_removed() {
    let s = after_a_migration();
    let other = s.paths.config.with_file_name("other.json");
    let text = json!({"v": 1, "dropped": false, "warnings": ["from the other file"]}).to_string();
    fs::write(&other, &text).unwrap();
    fs::remove_file(s.notice()).unwrap();
    std::os::unix::fs::symlink(&other, s.notice()).unwrap();
    let next = s.next_start();

    assert_eq!(next.notices(), [NOTICE]);
    assert_eq!(next.load().warnings, Vec::<String>::new());
    assert_eq!(
        next.notices_seen().unwrap_err().code,
        ErrorCode::Unavailable
    );
    assert!(fs::symlink_metadata(s.notice()).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&other).unwrap(), text);
    assert_eq!(next.notices(), [NOTICE]);
}

#[test]
fn neg_a_notice_with_a_second_link_is_not_read_or_removed() {
    let s = after_a_migration();
    let other = s.paths.config.with_file_name("other.json");
    fs::hard_link(s.notice(), &other).unwrap();
    let next = s.next_start();

    assert_eq!(next.load().warnings, Vec::<String>::new());
    assert_eq!(next.notices(), [NOTICE]);
    assert_eq!(
        next.notices_seen().unwrap_err().code,
        ErrorCode::Unavailable
    );
    assert!(s.notice().exists() && other.exists());
}

#[test]
fn neg_a_folder_where_the_notice_belongs_is_not_removed() {
    let s = after_a_migration();
    fs::remove_file(s.notice()).unwrap();
    fs::create_dir(s.notice()).unwrap();
    let next = s.next_start();

    assert_eq!(next.notices(), [NOTICE]);
    assert_eq!(
        next.notices_seen().unwrap_err().code,
        ErrorCode::Unavailable
    );
    assert!(s.notice().is_dir());
}

#[test]
fn neg_a_hostile_key_of_the_old_file_is_cleaned() {
    let s = Setup::new();
    s.write("{\"\\u001b[31mk\\u202e\":1}");
    s.store.load();

    let file = fs::read_to_string(s.notice()).unwrap();
    let next = s.next_start();

    assert_eq!(next.load().warnings, ["unknown key k dropped"]);
    assert!(
        !file.contains('\u{202e}') && !file.contains("\\u001b"),
        "{file}"
    );
}

#[test]
fn neg_hostile_text_put_into_the_notice_file_is_cleaned() {
    let s = after_a_migration();
    let lines = ["a\u{1b}[31mb\u{202e}\nc", "\u{1b}"];
    let text = json!({"v": 1, "dropped": false, "warnings": lines}).to_string();
    fs::write(s.notice(), text).unwrap();

    assert_eq!(s.next_start().load().warnings, ["ab c"]);
}

#[test]
fn neg_a_notice_that_cannot_be_written_is_given_from_memory_and_logged() {
    let s = Setup::new();
    s.write(BOTH_FILE);
    let owner = current_owner().unwrap();
    ensure_private_dir(&s.paths.state, &owner).unwrap();
    ensure_private_dir(&s.paths.migration_dir(), &owner).unwrap();
    fs::create_dir(s.notice()).unwrap();
    let store = s.logging();

    assert!(matches!(store.load().state, FileState::Migrated { .. }));

    assert_eq!(store.notices(), [NOTICE, LOSS_NOTICE]);
    assert_eq!(store.load().warnings, [LOST]);
    assert_eq!(
        s.write_failed_lines(),
        ["write_failed file=notice.json why=not-regular"]
    );
}

#[test]
fn pos_a_failed_config_write_is_one_log_line() {
    let s = Setup::new();
    let store = s.logging();

    // A folder where the file belongs, put there between the read and the write.
    let error = store
        .update(&|d| {
            fs::create_dir(s.file()).unwrap();
            d.insert("n".to_owned(), json!(2));
            Ok(())
        })
        .unwrap_err();

    assert_eq!(error.code, ErrorCode::Unavailable);
    assert_eq!(
        s.write_failed_lines(),
        ["write_failed file=config.json why=not-regular"]
    );
    let log = fs::read_to_string(s.paths.state.join("logs").join("host.log")).unwrap();
    let folder = s.paths.config.parent().unwrap();
    assert!(!log.contains(folder.to_str().unwrap()), "{log}");
}

#[test]
fn neg_a_refused_change_writes_no_line() {
    let s = Setup::new();
    let store = s.logging();
    let invalid = store.update(&|d| {
        d.insert("zz".to_owned(), json!(1));
        Ok(())
    });
    let full = store.update(&|d| {
        d.insert("t".to_owned(), json!("a".repeat(262_144)));
        Ok(())
    });
    s.write("{");
    let unusable = store.update(&|_| Ok(()));

    for result in [invalid, full, unusable] {
        assert!(result.is_err());
    }
    assert_eq!(s.write_failed_lines(), [] as [&str; 0]);
}
