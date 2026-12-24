//! `usage.summary`: the answer while a refresh runs and after it, the records of nika's agents,
//! the groups it names and the arguments of the op.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nika_kernel::error::ErrorCode;
use nika_kernel::ids::KindName;
use nika_kernel::ops::OpName;
use nika_kernel::proto::Request;
use nika_kernel::view::{GroupKey, UsageGroup, UsagePeriod, UsageRow, UsageSummary};
use serde_json::{Value, from_value, json};

use super::super::domain::UsageRecords;
use super::super::domain::prices::PRICES_OF;
use super::super::domain::summary::AgentUse;
use super::super::register_usage;
use super::{HOUR_MS, Rig, S1, S2, demo, key, other, other_dir, rig, rig_with, session};
use crate::features::read::app::usage::BYTES_MAX;
use crate::shared::demo_project;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, RequestCtx};

/// The records of the agents a test names.
struct Records(Vec<AgentUse>);

impl UsageRecords for Records {
    fn agents(&self) -> Vec<AgentUse> {
        self.0.clone()
    }
}

/// `rig` with `agents` as nika's records.
fn recorded(rig: Rig, agents: Vec<AgentUse>) -> Rig {
    let service = Arc::into_inner(rig.service).unwrap();
    let service = Arc::new(service.with_records(Arc::new(Records(agents))));
    Rig { service, ..rig }
}

/// Every refresh runs inside the call that starts it.
fn at_once(rig: &Rig) {
    rig.service.start_with(Box::new(|job| {
        job();
        Ok(())
    }));
}

fn asked(rig: &Rig, by: UsageGroup) -> UsageSummary {
    rig.service.summary(UsagePeriod::Day, by)
}

fn row<'a>(summary: &'a UsageSummary, key: &str) -> &'a UsageRow {
    let found = summary.by.iter().find(|row| row.key == key);
    found.unwrap_or_else(|| panic!("no row {key}: {:?}", summary.by))
}

fn one_file() -> Rig {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[3]);
    rig
}

#[test]
fn pos_the_first_answer_comes_at_once_and_a_later_one_is_complete() {
    let rig = one_file();
    let waiting = Arc::new(Mutex::new(Vec::new()));
    let put = Arc::clone(&waiting);
    rig.service.start_with(Box::new(move |job| {
        put.lock().unwrap().push(job);
        Ok(())
    }));

    let first = asked(&rig, UsageGroup::Project);

    assert_eq!((first.as_of, first.complete), (None, false));
    assert_eq!((first.buckets.len(), first.by.len()), (24, 0));
    assert_eq!(first.prices_of, PRICES_OF);
    let job = waiting.lock().unwrap().pop().unwrap();
    job();

    let later = asked(&rig, UsageGroup::Project);

    assert_eq!((later.as_of, later.complete), (Some(rig.now()), true));
    let demo = row(&later, demo_project::key().as_str());
    assert_eq!((demo.label.as_str(), demo.input), ("demo", 3));
    assert!(demo.cost_complete && demo.cost_est.is_some(), "{demo:?}");
    let summed: u64 = later.buckets.iter().map(|bucket| bucket.input).sum();
    assert_eq!(summed, 3);
}

#[test]
fn pos_kinds_come_from_the_records_port() {
    let rig = one_file();
    at_once(&rig);
    let without = asked(&rig, UsageGroup::Kind);
    assert_eq!(without.by.len(), 1);
    let none = row(&without, "_none");
    assert_eq!(
        (none.input, none.agent_hours.to_bits()),
        (3, 0.0_f64.to_bits())
    );

    let rig = one_file();
    let agent = AgentUse {
        session: session(S1),
        group: demo(),
        model: None,
        kind: Some(KindName::parse("reviewer").unwrap()),
        from: rig.now() - 5 * HOUR_MS / 2,
        to: None,
    };
    let rig = recorded(rig, vec![agent]);
    at_once(&rig);

    let summary = asked(&rig, UsageGroup::Kind);

    assert_eq!(summary.by.len(), 1);
    let reviewer = row(&summary, "reviewer");
    assert_eq!(reviewer.agent_hours.to_bits(), 2.5_f64.to_bits());
    assert_eq!((reviewer.input, reviewer.sessions), (3, 1));
}

#[test]
fn neg_a_group_whose_ledger_did_not_load_keeps_its_name() {
    let rig = one_file();
    rig.ledgers.fail_load_of(&other(), true);
    let agent = AgentUse {
        session: session(S2),
        group: other(),
        model: None,
        kind: None,
        from: rig.now() - HOUR_MS,
        to: None,
    };
    let rig = recorded(rig, vec![agent]);
    at_once(&rig);

    let summary = asked(&rig, UsageGroup::Project);

    assert!(!summary.complete);
    let GroupKey::Project(other) = other() else {
        panic!("a project");
    };
    assert_eq!(row(&summary, other.as_str()).label, "other");
}

/// Two listed projects, each with a session: S1 in the demo project, S2 in the other one.
fn two_groups() -> Rig {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.session(S2, &other_dir().0);
    rig.file(key(S1), 0, &[1]);
    rig
}

#[test]
fn neg_a_transcript_listed_by_two_groups_counts_once() {
    // Of equal times the later group.
    let tie = two_groups();
    tie.files.twin(key(S1), session(S2), tie.now());
    tie.refresh();
    assert_eq!(
        (tie.total(&demo(), &key(S1)), tie.total(&other(), &key(S1))),
        (0, 1)
    );
    assert_eq!(tie.opened(), [key(S1)], "read once");

    // Else the group that lists it with the newer time.
    let newer = two_groups();
    newer.files.twin(key(S1), session(S2), newer.now() - 5);
    newer.refresh();
    assert_eq!(
        (
            newer.total(&demo(), &key(S1)),
            newer.total(&other(), &key(S1))
        ),
        (1, 0)
    );
}

/// What `state().complete` was at each scan from here on.
pub(super) fn seen_at_scans(rig: &Rig) -> Arc<Mutex<Vec<bool>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (put, service) = (Arc::clone(&seen), Arc::downgrade(&rig.service));
    rig.files.on_scan(Box::new(move || {
        let service = service.upgrade().unwrap();
        put.lock().unwrap().push(service.state().complete);
    }));
    seen
}

/// After a complete refresh, S1 moves from the demo project to the other one.
fn moved() -> Rig {
    let rig = two_groups();
    assert!(rig.refresh().complete);
    let mut transcripts = rig.source.transcripts.lock().unwrap();
    transcripts[0].facts.cwd = Some(other_dir().0);
    drop(transcripts);
    // The index keeps what it read for a short time.
    rig.clock.advance(Duration::from_secs(60));
    rig
}

#[test]
fn neg_complete_is_false_while_a_refresh_has_taken_entries_out() {
    let rig = moved();
    let seen = seen_at_scans(&rig);

    assert!(rig.refresh().complete);

    assert_eq!(*seen.lock().unwrap(), [false]);
    assert!(rig.service.state().complete);
}

#[test]
fn pos_a_refresh_that_takes_nothing_out_keeps_complete_until_its_end() {
    let rig = two_groups();
    rig.refresh();
    rig.file(key(S1), 0, &[1, 2]);
    let seen = seen_at_scans(&rig);

    rig.refresh();

    assert_eq!(*seen.lock().unwrap(), [true]);
}

#[test]
fn neg_a_refresh_that_panics_after_taking_out_leaves_complete_false() {
    let rig = moved();
    rig.files.on_scan(Box::new(|| panic!("a broken scan")));

    let failed = catch_unwind(AssertUnwindSafe(|| rig.refresh()));

    assert!(failed.is_err());
    assert!(!rig.service.state().complete);
}

#[test]
fn neg_complete_is_false_while_a_rewritten_transcript_is_read_only_in_part() {
    let rig = two_groups();
    rig.file(key(S1), 0, &[1, 2]);
    rig.file(key(S2), 0, &[4]);
    assert!(rig.refresh().complete);
    // Written anew with an older time: read again from the start, and the budget ends it early.
    let lines = vec![(10, Some(rig.entry(8))), (BYTES_MAX, Some(rig.entry(16)))];
    rig.files.put(key(S1), rig.now() - 1, lines);
    rig.file(key(S2), 2, &[4, 4]);
    let seen = seen_at_scans(&rig);

    rig.refresh();

    assert_eq!(rig.total(&demo(), &key(S1)), 8);
    // At the scan of S1 nothing is out yet; at that of S2 the part of S1 is published.
    assert_eq!(*seen.lock().unwrap(), [true, false]);
}

#[test]
fn neg_usage_arguments() {
    let rig = rig_with(&[]);
    let table = register_usage(OpTable::new(), &rig.service);
    let check = table.get(OpName::UsageSummary).unwrap().check;
    let refused: [(Value, Option<&str>); 9] = [
        (json!({}), Some("period")),
        (json!({"group": "project"}), Some("period")),
        (json!({"period": "1d", "group": "project"}), Some("period")),
        (json!({"period": null, "group": "project"}), Some("period")),
        (json!({"period": "24h"}), Some("group")),
        (json!({"period": "24h", "group": "agent"}), Some("group")),
        (json!({"period": "24h", "group": 1}), Some("group")),
        (json!({"period": "24h", "group": "kind", "x": 1}), None),
        (json!(["24h", "kind"]), None),
    ];

    for (args, field) in refused {
        let error = check(&args).expect_err(&args.to_string());
        assert_eq!(error.code, ErrorCode::Invalid, "{args}");
        let named = error.detail.as_ref().map(|detail| detail["field"].clone());
        assert_eq!(named, field.map(|field| json!(field)), "{args}");
    }
    assert_eq!(check(&json!({"period": "30d", "group": "model"})), Ok(()));
}

#[test]
fn pos_the_op_answers_the_summary_it_is_asked_for() {
    let rig = one_file();
    at_once(&rig);
    let table = register_usage(OpTable::new(), &rig.service);
    let mut ctx = RequestCtx::new(ConnInfo::test());
    let args = json!({"period": "7d", "group": "model"});
    ctx.req = Some(Request::new(1, "usage.summary", args));

    let answer = (table.get(OpName::UsageSummary).unwrap().run)(&ctx).unwrap();

    let summary: UsageSummary = from_value(answer).unwrap();
    assert_eq!(
        (summary.period, summary.buckets.len()),
        (UsagePeriod::Week, 7)
    );
    assert_eq!(row(&summary, "claude-opus-5-6").input, 3);
}
