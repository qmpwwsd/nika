//! The registry reader over a synthetic Claude folder.

use std::fs;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use nika_platform::user::{Owner, current_owner};
use serde_json::{Value, json};

use super::{JobId, Read, Registry, RegistryEntry, read_one, read_registry};
use crate::testing::{ClaudeFixture, S1};

fn me() -> Owner {
    current_owner().unwrap()
}

fn read(f: &ClaudeFixture) -> Registry {
    read_registry(&f.dir(), &me())
}

/// An entry that holds only what it must.
fn minimal(pid: u32) -> Value {
    json!({"pid": pid, "sessionId": S1})
}

/// The one entry read from a file that holds `minimal` with `key` set to `value`.
fn with_field(key: &str, value: &Value) -> RegistryEntry {
    let f = ClaudeFixture::new();
    let mut json = minimal(7);
    json[key] = value.clone();
    f.registry(7, &json);
    let registry = read(&f);
    assert_eq!(registry.skipped, 0, "{key} = {value}");
    let [entry] = <[RegistryEntry; 1]>::try_from(registry.entries).unwrap();
    entry
}

#[test]
fn pos_every_entry_is_read_with_its_fields() {
    let f = ClaudeFixture::new();
    f.registry(
        4242,
        &json!({"pid": 4242, "sessionId": S1, "cwd": "/work/demo", "name": "demo",
            "nameSource": "user", "status": "busy", "kind": "bg", "jobId": "job_1",
            "parkedJobId": "job-2", "version": "2.1.332", "startedAt": 1_765_800_000_000_u64,
            "updatedAt": 1_765_800_060_000_u64, "procStart": "Mon Dec 15 12:00:00 2025",
            "bridgeSessionId": "cse_abc"}),
    );
    let registry = read(&f);
    assert_eq!(registry.skipped, 0);
    assert!(registry.readable);
    assert_eq!(
        registry.entries,
        vec![RegistryEntry {
            pid: 4242,
            session: nika_kernel::ids::SessionId::parse(S1).unwrap(),
            cwd: Some("/work/demo".to_owned()),
            name: Some("demo".to_owned()),
            name_by_user: true,
            status: Some("busy".to_owned()),
            background: true,
            job: JobId::parse("job_1"),
            parked_job: JobId::parse("job-2"),
            version: Some("2.1.332".to_owned()),
            started_at: Some(1_765_800_000_000),
            updated_at: Some(1_765_800_060_000),
            proc_start: Some("Mon Dec 15 12:00:00 2025".to_owned()),
            bridge: Some("cse_abc".to_owned()),
        }]
    );
    assert!(registry.entries[0].job.is_some());
}

#[test]
fn pos_entries_come_in_the_order_of_their_file_names() {
    let f = ClaudeFixture::new();
    for pid in [9, 100, 11] {
        f.registry(pid, &minimal(pid));
    }
    let pids: Vec<u32> = read(&f).entries.iter().map(|e| e.pid).collect();
    assert_eq!(pids, [100, 11, 9]);
}

#[test]
fn pos_the_pid_is_the_one_in_the_file() {
    let f = ClaudeFixture::new();
    f.raw(
        "sessions/1.json",
        minimal(4_294_967_295).to_string().as_bytes(),
    );
    assert_eq!(read(&f).entries[0].pid, u32::MAX);
}

#[test]
fn pos_an_upper_case_session_id_is_stored_in_lower_case() {
    let upper = json!("AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA");
    let entry = with_field("sessionId", &upper);
    assert_eq!(
        entry.session.as_str(),
        "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
    );
}

#[test]
fn neg_a_file_that_is_no_entry_is_skipped_and_counted() {
    let f = ClaudeFixture::new();
    let mut huge = minimal(1).to_string();
    huge.push_str(&" ".repeat(65_537 - huge.len()));
    let bad = [
        "{".to_owned(),
        "[]".to_owned(),
        json!({"pid": 1, "sessionId": "x"}).to_string(),
        json!({"pid": 0, "sessionId": S1}).to_string(),
        json!({"pid": "7", "sessionId": S1}).to_string(),
        json!({"pid": 1.5, "sessionId": S1}).to_string(),
        huge,
    ];
    for (at, text) in bad.iter().enumerate() {
        f.raw(&format!("sessions/{at}.json"), text.as_bytes());
    }
    let registry = read(&f);
    assert_eq!(registry.entries, vec![]);
    assert_eq!(registry.skipped, 7);
    assert!(registry.readable);
}

#[test]
fn neg_files_past_the_first_1024_by_name_are_not_read_and_are_counted() {
    let f = ClaudeFixture::new();
    // Names of one width, so that the order by name is the order by pid.
    for pid in 1000..=2024 {
        f.registry(pid, &minimal(pid));
    }
    let registry = read(&f);
    assert_eq!((registry.entries.len(), registry.skipped), (1024, 1));
    assert_eq!(registry.entries.last().map(|e| e.pid), Some(2023));
}

#[test]
fn pos_a_file_of_exactly_the_size_limit_is_read() {
    let f = ClaudeFixture::new();
    let mut full = minimal(1).to_string();
    full.push_str(&" ".repeat(65_536 - full.len()));
    f.raw("sessions/1.json", full.as_bytes());
    let registry = read(&f);
    assert_eq!((registry.entries.len(), registry.skipped), (1, 0));
}

#[test]
fn neg_a_pid_over_32_bits_and_a_missing_field_are_skipped() {
    let f = ClaudeFixture::new();
    f.registry(1, &json!({"pid": 4_294_967_296_u64, "sessionId": S1}));
    f.registry(2, &json!({"sessionId": S1}));
    f.registry(3, &json!({"pid": 3}));
    let registry = read(&f);
    assert_eq!((registry.entries.len(), registry.skipped), (0, 3));
}

#[test]
fn neg_a_file_gone_since_the_listing_is_not_counted() {
    let f = ClaudeFixture::new();
    let gone = f.dir().sessions().join("5.json");
    assert!(matches!(read_one(&gone, &me()), Read::Gone));
}

/// Makes `path` something that would block or fail if it were opened as a file.
fn make_trap(path: &std::path::Path) {
    #[cfg(unix)]
    assert!(
        std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
    #[cfg(windows)]
    fs::create_dir(path).unwrap();
}

/// Reads `f` on a thread of its own: a reader that blocks fails the test after 5 seconds.
fn read_bounded_in_time(f: &ClaudeFixture) -> Registry {
    let (send, receive) = mpsc::channel();
    let dir = f.dir();
    thread::spawn(move || send.send(read_registry(&dir, &me())));
    receive
        .recv_timeout(Duration::from_secs(5))
        .expect("the registry read blocked")
}

#[test]
fn neg_other_names_are_never_opened() {
    let f = ClaudeFixture::new();
    fs::create_dir(f.dir().sessions()).unwrap();
    for name in [
        "4242.key",
        "a.json",
        "42.json.bak",
        "42",
        ".json",
        "4a.json",
    ] {
        make_trap(&f.dir().sessions().join(name));
    }
    let registry = read_bounded_in_time(&f);
    assert_eq!((registry.entries.len(), registry.skipped), (0, 0));
}

#[test]
fn neg_a_job_id_outside_its_alphabet_is_none_and_the_entry_stays() {
    for bad in [
        json!("a/b"),
        json!("a b"),
        json!("a.b"),
        json!(""),
        json!("a".repeat(65)),
        json!(7),
    ] {
        assert_eq!(with_field("jobId", &bad).job, None, "{bad}");
        assert_eq!(with_field("parkedJobId", &bad).parked_job, None, "{bad}");
    }
    assert!(with_field("jobId", &json!("a".repeat(64))).job.is_some());
}

#[test]
fn neg_a_time_outside_the_calendar_is_none() {
    for bad in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!(8_640_000_000_000_000_u64),
        json!("1"),
    ] {
        assert_eq!(with_field("startedAt", &bad).started_at, None, "{bad}");
        assert_eq!(with_field("updatedAt", &bad).updated_at, None, "{bad}");
    }
    let last = json!(8_639_999_999_999_999_u64);
    assert_eq!(
        with_field("startedAt", &last).started_at,
        Some(8_639_999_999_999_999)
    );
}

#[test]
fn neg_a_field_of_another_type_is_none_or_false() {
    for key in [
        "cwd",
        "name",
        "status",
        "version",
        "procStart",
        "bridgeSessionId",
    ] {
        for bad in [json!(7), json!(""), json!([]), json!(null)] {
            let entry = with_field(key, &bad);
            assert_eq!(
                (
                    entry.cwd,
                    entry.name,
                    entry.status,
                    entry.version,
                    entry.proc_start,
                    entry.bridge
                ),
                (None, None, None, None, None, None),
                "{key} = {bad}"
            );
        }
    }
    assert!(!with_field("kind", &json!("interactive")).background);
    assert!(!with_field("nameSource", &json!("auto")).name_by_user);
}

#[test]
fn neg_a_link_a_hard_link_and_a_fifo_are_skipped() {
    let f = ClaudeFixture::new();
    // Valid entries, so that only the kind of file can make the reader refuse them.
    let linked = f.raw("linked", minimal(1).to_string().as_bytes());
    let twice = f.raw("twice", minimal(2).to_string().as_bytes());
    let sessions = f.dir().sessions();
    fs::create_dir(&sessions).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&linked, sessions.join("1.json")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(&linked, sessions.join("1.json")).unwrap();
    fs::hard_link(&twice, sessions.join("2.json")).unwrap();
    #[cfg(unix)]
    make_trap(&sessions.join("3.json"));
    let registry = read_bounded_in_time(&f);
    assert_eq!(registry.entries, vec![]);
    assert_eq!(registry.skipped, if cfg!(unix) { 3 } else { 2 });
}

#[test]
fn neg_a_missing_sessions_folder_is_empty_and_not_readable() {
    let f = ClaudeFixture::new();
    let registry = read(&f);
    assert_eq!((registry.entries.len(), registry.skipped), (0, 0));
    assert!(!registry.readable);
    // A file in the folder's place is no folder either.
    f.raw("sessions", b"x");
    assert!(!read(&f).readable);
}

#[cfg(unix)]
#[test]
fn neg_a_sessions_folder_that_is_a_link_is_not_read() {
    let f = ClaudeFixture::new();
    f.raw("elsewhere/1.json", minimal(1).to_string().as_bytes());
    let elsewhere = f.dir().root().join("elsewhere");
    std::os::unix::fs::symlink(elsewhere, f.dir().sessions()).unwrap();
    let registry = read(&f);
    assert_eq!((registry.entries.len(), registry.readable), (0, false));
}
