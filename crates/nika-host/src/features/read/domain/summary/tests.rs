use std::collections::BTreeMap;
use std::sync::Arc;

use nika_kernel::ids::{KindName, ModelId, ProjectKey, SessionId, SubagentId};
use nika_kernel::view::{GroupKey, UsageGroup, UsagePeriod, UsageRow};

use super::*;
use crate::features::read::domain::ledger::{FileUsage, HOUR_MS, Ledger, Tokens, UsageKey};
use crate::features::read::domain::prices::Price;

mod edges;
mod records;
mod shipped;

const NOW_HOUR: u64 = 500_000;
const NOW: u64 = NOW_HOUR * HOUR_MS + HOUR_MS / 2;
const PRICES: &[Price] = &[Price {
    model: "claude-m-1",
    input: 1.0,
    output: 2.0,
    cache_read: 0.1,
    cache_write: 1.25,
}];
const A: char = '1';
const B: char = '2';

type Groups = Vec<(GroupKey, String, Arc<Ledger>)>;

fn session(digit: char) -> SessionId {
    let d = |count| digit.to_string().repeat(count);
    let text = format!("{}-{}-4{}-8{}-{}", d(8), d(4), d(3), d(3), d(12));
    SessionId::parse(&text).unwrap()
}

/// The model `claude-<name>`: a [`ModelId`] takes no other made-up id.
fn model(name: &str) -> ModelId {
    ModelId::parse(&format!("claude-{name}")).unwrap()
}

fn table() -> Vec<Price> {
    PRICES.to_vec()
}

fn project(digit: &str) -> GroupKey {
    GroupKey::Project(ProjectKey::parse(&digit.repeat(16)).unwrap())
}

fn tokens(number: u64) -> Tokens {
    Tokens {
        input: number,
        output: number,
        cache_read: number,
        cache_write: number,
    }
}

/// One transcript: of session `digit`, or of its subagent `agent`, with these hours ago.
fn file(digit: char, agent: Option<&str>, hours: &[(u64, &str, u64)]) -> (UsageKey, FileUsage) {
    let key = UsageKey {
        session: session(digit),
        agent: agent.map(|id| SubagentId::parse(id).unwrap()),
    };
    let hours: BTreeMap<_, _> = hours
        .iter()
        .map(|&(ago, name, number)| ((NOW_HOUR - ago, model(name)), tokens(number)))
        .collect();
    let usage = FileUsage {
        hours,
        ..FileUsage::default()
    };
    (key, usage)
}

fn group(
    key: GroupKey,
    name: &str,
    files: Vec<(UsageKey, FileUsage)>,
) -> (GroupKey, String, Arc<Ledger>) {
    let ledger = Ledger {
        files: files.into_iter().collect(),
    };
    (key, name.to_owned(), Arc::new(ledger))
}

fn one(files: Vec<(UsageKey, FileUsage)>) -> Groups {
    vec![group(GroupKey::General, "general", files)]
}

/// A record of General from `from` to `to` hours before now; `None` for one that runs.
fn record(digit: char, kind: Option<&str>, from: u64, to: Option<u64>) -> AgentUse {
    AgentUse {
        session: session(digit),
        group: GroupKey::General,
        model: None,
        kind: kind.map(|kind| KindName::parse(kind).unwrap()),
        from: NOW - from * HOUR_MS,
        to: to.map(|to| NOW - to * HOUR_MS),
    }
}

fn sum(groups: &Groups, agents: &[AgentUse], by: UsageGroup) -> Summed {
    summarize(groups, agents, &table(), UsagePeriod::Day, by, NOW)
}

fn keys(summed: &Summed) -> Vec<&str> {
    summed.by.iter().map(|row| row.key.as_str()).collect()
}

fn row<'a>(summed: &'a Summed, key: &str) -> &'a UsageRow {
    summed.by.iter().find(|row| row.key == key).unwrap()
}

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() < 1e-9
}

#[test]
fn pos_buckets_end_with_the_current_hour() {
    let groups = one(vec![file(
        A,
        None,
        &[
            (0, "m-1", 1),
            (23, "m-1", 2),
            (24, "m-1", 4),
            (167, "m-1", 8),
        ],
    )]);

    for (period, count, width, total) in [
        (UsagePeriod::Day, 24, 1, 3),
        (UsagePeriod::Week, 7, 24, 15),
        (UsagePeriod::Month, 30, 24, 15),
    ] {
        let summed = summarize(&groups, &[], &table(), period, UsageGroup::Project, NOW);

        assert_eq!(summed.buckets.len(), count, "{period:?}");
        let first = NOW_HOUR + 1 - count as u64 * width;
        for (place, bucket) in (0..).zip(&summed.buckets) {
            assert_eq!(
                bucket.start,
                (first + place * width) * HOUR_MS,
                "{period:?}"
            );
        }
        for of in [
            |b: &UsageBucket| b.input,
            |b: &UsageBucket| b.output,
            |b: &UsageBucket| b.cache_read,
            |b: &UsageBucket| b.cache_write,
        ] {
            assert_eq!(summed.buckets.iter().map(of).sum::<u64>(), total);
        }
        let rows = &summed.by;
        assert_eq!(rows.iter().map(|row| row.input).sum::<u64>(), total);
        assert_eq!(rows.iter().map(|row| row.cache_write).sum::<u64>(), total);
    }
}

#[test]
fn neg_hours_outside_the_window_leave_no_trace() {
    let mut late = file(A, None, &[(24, "m-1", 5)]);
    late.1.hours.insert((NOW_HOUR + 1, model("m-1")), tokens(7));

    let summed = sum(&one(vec![late]), &[], UsageGroup::Model);

    assert_eq!(summed.by, []);
    assert!(summed.buckets.iter().all(|bucket| bucket.input == 0));
}

#[test]
fn pos_rows_by_project_model_and_kind() {
    let groups = vec![
        group(project("2"), "two", vec![file(A, None, &[(0, "m-1", 30)])]),
        group(
            project("3"),
            "three",
            vec![file(B, None, &[(0, "m-2", 20)])],
        ),
        group(
            GroupKey::General,
            "general",
            vec![file('3', None, &[(0, "m-1", 10)])],
        ),
    ];
    let agents = [record(A, Some("coder"), 1, Some(0))];

    let by_project = sum(&groups, &[], UsageGroup::Project);
    assert_eq!(
        keys(&by_project),
        ["2222222222222222", "3333333333333333", "general"]
    );
    let labels: Vec<&str> = by_project.by.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(labels, ["two", "three", "general"]);

    let by_model = sum(&groups, &[], UsageGroup::Model);
    assert_eq!(keys(&by_model), ["claude-m-1", "claude-m-2"]);
    assert_eq!(row(&by_model, "claude-m-1").label, "claude-m-1");
    assert_eq!(row(&by_model, "claude-m-1").input, 40);

    let by_kind = sum(&groups, &agents, UsageGroup::Kind);
    // Equal tokens: the order of the keys.
    assert_eq!(keys(&by_kind), ["_none", "coder"]);
    assert_eq!(row(&by_kind, "coder").label, "coder");
    assert_eq!(row(&by_kind, "_none").label, "No kind recorded");
    assert_eq!(row(&by_kind, "_none").input, 30);
}

#[test]
fn pos_sessions_count_once_with_their_subagents() {
    let groups = one(vec![
        file(A, None, &[(0, "m-1", 1), (1, "m-1", 1)]),
        file(A, Some("a1"), &[(0, "m-1", 1)]),
        file(B, Some("a2"), &[(0, "m-1", 1)]),
        file('3', None, &[(30, "m-1", 1)]),
    ]);

    let summed = sum(
        &groups,
        &[record(A, Some("coder"), 1, None)],
        UsageGroup::Kind,
    );

    assert_eq!(row(&summed, "coder").sessions, 1);
    // The subagent of A takes the kind of A.
    assert_eq!(row(&summed, "coder").input, 3);
    assert_eq!(row(&summed, "_none").sessions, 1);
}

#[test]
fn pos_the_latest_record_of_a_session_gives_its_kind() {
    let groups = one(vec![file(A, None, &[(0, "m-1", 1)])]);
    let later = |first: &str, second: &str, from: u64| {
        [
            record(A, Some(first), 2, Some(1)),
            record(A, Some(second), from, Some(0)),
        ]
    };

    for (agents, kind) in [
        (later("coder", "scout", 3), "coder"),
        (later("coder", "scout", 1), "scout"),
        // Two that start together: the last one in the slice.
        (later("coder", "scout", 2), "scout"),
    ] {
        let summed = sum(&groups, &agents, UsageGroup::Kind);

        assert_eq!(row(&summed, kind).input, 1, "{kind}");
    }
}

#[test]
fn pos_cost_at_list_price() {
    let groups = one(vec![file(A, None, &[(0, "m-1", 1_000_000)])]);

    let summed = sum(&groups, &[], UsageGroup::Model);

    let row = row(&summed, "claude-m-1");
    assert!(close(row.cost_est.unwrap(), 4.35), "{:?}", row.cost_est);
    assert!(row.cost_complete);
}

#[test]
fn pos_a_cost_is_rounded_once_for_each_row() {
    // Each is 0.00435 dollars: rounded alone they would add to 0.0.
    let groups = one(vec![file(A, None, &[(0, "m-1", 1_000), (1, "m-1", 1_000)])]);

    let summed = sum(&groups, &[], UsageGroup::Project);

    let cost = summed.by[0].cost_est.unwrap();
    assert!(close(cost, 0.01), "{cost}");
}

#[test]
fn pos_a_model_without_a_price_keeps_its_tokens() {
    let mixed = one(vec![file(A, None, &[(0, "m-1", 1_000_000), (0, "m-x", 7)])]);
    let unknown = one(vec![file(A, None, &[(0, "m-x", 7)])]);

    let mixed = sum(&mixed, &[], UsageGroup::Project);
    let unknown = sum(&unknown, &[], UsageGroup::Project);

    assert_eq!(mixed.by[0].input, 1_000_007);
    assert!(close(mixed.by[0].cost_est.unwrap(), 4.35));
    assert!(!mixed.by[0].cost_complete);
    assert_eq!(unknown.by[0].input, 7);
    assert_eq!(unknown.by[0].cost_est, None);
    assert!(!unknown.by[0].cost_complete);
}

#[test]
fn pos_no_tokens_of_a_model_without_a_price_miss_nothing() {
    let groups = one(vec![file(A, None, &[(0, "m-x", 0)])]);

    let summed = sum(&groups, &[], UsageGroup::Model);

    assert_eq!(summed.by[0].cost_est, None);
    assert!(summed.by[0].cost_complete);
}

/// 105 models of one token more each; only the smallest, `claude-m000`, has a price.
fn many() -> Summed {
    let names: Vec<String> = (0..105).map(|place| format!("m{place:03}")).collect();
    let hours: Vec<(u64, &str, u64)> = (1..)
        .zip(&names)
        .map(|(number, name)| (0, name.as_str(), number))
        .collect();
    let mut prices = table();
    prices.push(Price {
        model: "claude-m000",
        ..PRICES[0]
    });
    let groups = one(vec![file(A, None, &hours)]);
    let agents = [AgentUse {
        model: Some(model("m001")),
        ..record(B, None, 1, Some(0))
    }];
    let by = UsageGroup::Model;
    summarize(&groups, &agents, &prices, UsagePeriod::Day, by, NOW)
}

#[test]
fn pos_the_rest_is_one_row() {
    let summed = many();

    assert_eq!(summed.by.len(), 101);
    assert_eq!(summed.by[0].key, "claude-m104");
    assert_eq!(summed.by[99].key, "claude-m005");
    let other = &summed.by[100];
    assert_eq!(
        (other.key.as_str(), other.label.as_str()),
        ("_other", "Other")
    );
    assert_eq!(other.input, 1 + 2 + 3 + 4 + 5);
    assert_eq!(other.sessions, 1);
    assert_eq!(other.agent_hours, 1.0);
    // Of the five only m000 has a price: 4.35 dollars for a million, for one token each.
    assert_eq!(other.cost_est, Some(0.0));
    assert!(!other.cost_complete);
}

#[test]
fn neg_the_rest_without_any_price_has_no_cost() {
    let names: Vec<String> = (0..101).map(|place| format!("m{place:03}")).collect();
    let hours: Vec<(u64, &str, u64)> = names.iter().map(|name| (0, name.as_str(), 1)).collect();

    let summed = sum(&one(vec![file(A, None, &hours)]), &[], UsageGroup::Model);

    // Equal tokens: the order of the keys.
    assert_eq!(summed.by[0].key, "claude-m000");
    assert_eq!(summed.by[100].key, "_other");
    assert_eq!(summed.by[100].cost_est, None);
    assert!(!summed.by[100].cost_complete);
}

#[test]
fn neg_the_largest_numbers_stay_finite() {
    let top = u64::MAX;
    let now_hour = top / HOUR_MS;
    let mut largest = file(A, None, &[]);
    for hour in [now_hour - 1, now_hour] {
        largest.1.hours.insert((hour, model("m-1")), tokens(top));
    }
    let running = AgentUse {
        from: 0,
        to: None,
        ..record(A, None, 0, None)
    };
    let groups = one(vec![largest]);
    let agents = vec![running; 3];
    let kind = UsageGroup::Kind;

    let summed = summarize(&groups, &agents, &table(), UsagePeriod::Month, kind, top);

    let row = &summed.by[0];
    assert_eq!(row.input, top);
    assert!(row.cost_est.unwrap().is_finite());
    assert!(row.agent_hours.is_finite() && row.agent_hours > 0.0);
    assert_eq!(summed.buckets.last().unwrap().output, top);
}

#[test]
fn neg_nothing_gives_empty_buckets_and_no_row() {
    let summed = sum(&Vec::new(), &[], UsageGroup::Project);

    assert_eq!(summed.buckets.len(), 24);
    assert_eq!(summed.by, []);
}
