use nika_kernel::ids::{ModelId, SessionId, SubagentId};
use serde_json::Value;

use super::*;

const SESSION: &str = "11111111-1111-4111-8111-111111111111";
const OPUS: &str = "claude-opus-5-6";
const SONNET: &str = "claude-sonnet-5-6";
/// An hour of the usage clock: Unix milliseconds / 3,600,000.
const HOUR: u64 = 490_000;

fn model(id: &str) -> ModelId {
    ModelId::parse(id).unwrap()
}

fn key(agent: Option<&str>) -> UsageKey {
    UsageKey {
        session: SessionId::parse(SESSION).unwrap(),
        agent: agent.map(|agent| SubagentId::parse(agent).unwrap()),
    }
}

fn tokens(input: u64, output: u64, cache_read: u64, cache_write: u64) -> Tokens {
    Tokens {
        input,
        output,
        cache_read,
        cache_write,
    }
}

/// A ledger of one file, last read at time 50.
fn read_once(size: u64, offset: u64) -> Ledger {
    let file = FileUsage {
        size,
        mtime_ms: 50,
        offset,
        ..FileUsage::default()
    };
    Ledger {
        files: [(key(None), file)].into(),
    }
}

fn small() -> Ledger {
    let main = FileUsage {
        size: 900,
        mtime_ms: 1_700,
        offset: 800,
        last: Some(Entry {
            hour: HOUR,
            model: model(SONNET),
            tokens: tokens(5, 6, 7, 8),
        }),
        hours: [
            ((HOUR, model(SONNET)), tokens(5, 6, 7, 8)),
            ((HOUR, model(OPUS)), tokens(1, 2, 3, 4)),
        ]
        .into(),
    };
    let agent = FileUsage {
        size: 10,
        mtime_ms: 20,
        offset: 10,
        last: None,
        hours: [((HOUR - 1, model(OPUS)), tokens(9, 0, 0, 0))].into(),
    };
    Ledger {
        files: [(key(None), main), (key(Some("a1")), agent)].into(),
    }
}

#[test]
fn pos_a_ledger_round_trips() {
    let bytes = small().encode();

    let pinned = format!(
        concat!(
            r#"{{"v":1,"files":{{"{s}":{{"size":900,"mtime":1700,"offset":800,"#,
            r#""last":[490000,"{so}",5,6,7,8],"#,
            r#""hours":[[490000,"{op}",1,2,3,4],[490000,"{so}",5,6,7,8]]}},"#,
            r#""{s}/a1":{{"size":10,"mtime":20,"offset":10,"last":null,"#,
            r#""hours":[[489999,"{op}",9,0,0,0]]}}}}}}"#,
        ),
        s = SESSION,
        so = SONNET,
        op = OPUS,
    );
    assert_eq!(String::from_utf8(bytes.clone()).unwrap(), pinned);
    assert_eq!(Ledger::parse(&bytes), Some(small()));
}

#[test]
fn pos_rows_of_the_same_hour_and_model_add_up_and_stop_at_the_largest() {
    let text = format!(
        concat!(
            r#"{{"v":1,"files":{{"{s}":{{"size":1,"mtime":1,"offset":1,"last":null,"#,
            r#""hours":[[1,"{op}",{max},1,1,1],[1,"{op}",5,2,3,4]]}}}}}}"#,
        ),
        s = SESSION,
        op = OPUS,
        max = u64::MAX,
    );

    let ledger = Ledger::parse(text.as_bytes()).unwrap();

    let sum = ledger.files[&key(None)].hours[&(1, model(OPUS))];
    assert_eq!(sum, tokens(u64::MAX, 3, 4, 5));
}

#[test]
fn neg_one_bad_value_refuses_the_whole_ledger() {
    let good = String::from_utf8(small().encode()).unwrap();
    for (from, to) in [
        (r#""v":1"#, r#""v":2"#),
        (r#""v":1,"#, ""),
        (SESSION, "x"),
        ("/a1", "/a b"),
        (",9,0,0,0]", ",-9,0,0,0]"),
        (",9,0,0,0]", ",9.5,0,0,0]"),
        (",9,0,0,0]", ",9,0,0]"),
        (r#"489999,"claude-opus-5-6""#, r#"489999,"gpt-4""#),
        (r#""size":900"#, r#""size":-1"#),
    ] {
        let bad = good.replacen(from, to, 1);
        assert_ne!(bad, good, "{from}");
        assert_eq!(Ledger::parse(bad.as_bytes()), None, "{to}");
    }
    assert_eq!(Ledger::parse(b"{"), None);
}

#[test]
fn pos_what_to_read_next() {
    let whole = read_once(100, 100);
    let half = read_once(100, 80);
    let k = key(None);

    // The same file, read to its end.
    assert_eq!(whole.next(&k, 100, 50), Next::Skip);
    // A half line, or a stop of the budget.
    assert_eq!(half.next(&k, 100, 50), Next::From(80));
    // Grown, at a later or an equal time.
    assert_eq!(whole.next(&k, 120, 60), Next::From(100));
    assert_eq!(half.next(&k, 120, 50), Next::From(80));
    // Smaller, or the same size at another time, or grown back in time.
    assert_eq!(whole.next(&k, 90, 60), Next::Again);
    assert_eq!(whole.next(&k, 100, 60), Next::Again);
    assert_eq!(whole.next(&k, 100, 40), Next::Again);
    assert_eq!(whole.next(&k, 120, 40), Next::Again);
    // Unknown.
    assert_eq!(whole.next(&key(Some("a1")), 100, 50), Next::From(0));
}

#[test]
fn neg_a_file_smaller_than_the_stored_offset_is_read_again() {
    let ledger = read_once(100, 130);

    assert_eq!(ledger.next(&key(None), 100, 50), Next::Again);
    assert_eq!(ledger.next(&key(None), 120, 60), Next::Again);
}

#[test]
fn pos_old_hours_go_and_deleted_files_stay_until_then() {
    let now = HOUR;
    // An hour stays by the time of its file, a file by the clock.
    let file = |mtime_hour: u64, hours: &[u64]| FileUsage {
        mtime_ms: mtime_hour * 3_600_000,
        hours: (hours.iter())
            .map(|&hour| ((hour, model(OPUS)), tokens(1, 0, 0, 0)))
            .collect(),
        ..FileUsage::default()
    };
    let mut ledger = Ledger {
        files: [
            // The file is new enough, and keeps the hours up to 30 days before its time.
            (key(None), file(now - 720, &[now - 1441, now - 1440])),
            // The file is too old: it goes, with an hour that is not.
            (key(Some("old")), file(now - 721, &[now - 720])),
            // No hour that counts, but the file is new enough: it stays.
            (key(Some("new")), file(now - 720, &[now - 1441])),
        ]
        .into(),
    };

    ledger.prune(now);

    let left: Vec<_> = ledger.files.keys().cloned().collect();
    assert_eq!(left, [key(None), key(Some("new"))]);
    assert_eq!(
        ledger.files[&key(None)].hours.keys().collect::<Vec<_>>(),
        [&(now - 1440, model(OPUS))]
    );
    assert!(ledger.files[&key(Some("new"))].hours.is_empty());
}

#[test]
fn neg_hours_more_than_a_day_after_the_files_time_are_dropped() {
    let ahead = [HOUR, HOUR + 24, HOUR + 25, u64::MAX];
    let file = FileUsage {
        mtime_ms: HOUR * 3_600_000,
        hours: (ahead.iter())
            .map(|&hour| ((hour, model(OPUS)), tokens(1, 0, 0, 0)))
            .collect(),
        ..FileUsage::default()
    };
    let mut ledger = Ledger {
        files: [(key(None), file)].into(),
    };

    ledger.prune(HOUR);

    let kept: Vec<_> = ledger.files[&key(None)].hours.keys().collect();
    assert_eq!(kept, [&(HOUR, model(OPUS)), &(HOUR + 24, model(OPUS))]);
}

/// A ledger of one file changed at the hour `changed`, with a total at each of `hours`.
fn of_hours(changed: u64, hours: &[u64]) -> Ledger {
    let file = FileUsage {
        mtime_ms: changed * HOUR_MS,
        hours: (hours.iter())
            .map(|&hour| ((hour, model(OPUS)), tokens(1, 0, 0, 0)))
            .collect(),
        ..FileUsage::default()
    };
    Ledger {
        files: [(key(None), file)].into(),
    }
}

#[test]
fn pos_hours_far_from_the_files_time_and_an_old_file_are_something_to_drop() {
    assert!(of_hours(HOUR, &[HOUR - 721]).has_old(HOUR));
    assert!(of_hours(HOUR, &[HOUR + 25]).has_old(HOUR));
    assert!(of_hours(HOUR - 721, &[]).has_old(HOUR));
    assert!(of_hours(HOUR - 721, &[HOUR - 721]).has_old(HOUR));
}

#[test]
fn neg_hours_in_the_window_are_nothing_to_drop() {
    assert!(!of_hours(HOUR, &[HOUR - 720, HOUR + 24]).has_old(HOUR));
    assert!(!of_hours(HOUR - 720, &[HOUR - 1440]).has_old(HOUR));
    // A clock that is behind drops nothing.
    assert!(!of_hours(HOUR, &[HOUR]).has_old(HOUR - 800));
    assert!(!Ledger::default().has_old(HOUR));
}

#[test]
fn neg_only_32_models_are_named_and_the_rest_are_claude_other() {
    let other = model(OTHER_MODEL);
    let named: Vec<_> = (0..MODELS_MAX)
        .map(|n| model(&format!("claude-m{n:02}")))
        .collect();
    let mut limit = ModelLimit::of([&other]);

    for one in &named {
        assert_eq!(limit.file(one), *one);
    }
    assert_eq!(limit.file(&model(OPUS)), other);
    assert_eq!(limit.file(&named[0]), named[0], "a named one stays named");
    assert_eq!(limit.file(&other), other);
}

#[test]
fn neg_a_ledger_holds_no_path_and_no_text() {
    fn check(value: &Value) {
        const FIELDS: [&str; 7] = ["v", "files", "size", "mtime", "offset", "last", "hours"];
        match value {
            Value::Object(map) => {
                for (name, value) in map {
                    assert!(
                        FIELDS.contains(&name.as_str()) || UsageKey::parse(name).is_some(),
                        "{name}"
                    );
                    check(value);
                }
            }
            Value::Array(items) => items.iter().for_each(check),
            Value::String(text) => assert!(ModelId::parse(text).is_ok(), "{text}"),
            Value::Number(number) => assert!(number.is_u64(), "{number}"),
            Value::Null => {}
            Value::Bool(_) => panic!("a ledger holds no flag"),
        }
    }

    check(&serde_json::from_slice(&small().encode()).unwrap());
}
