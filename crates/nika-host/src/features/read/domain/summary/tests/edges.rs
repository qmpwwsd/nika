//! The fixed row keys no name can take, which bucket gets the tokens, and the edges of the period.

use super::*;

/// The output tokens of each bucket that has some, with its place.
fn filled(period: UsagePeriod, hours: &[(u64, &str, u64)]) -> Vec<(usize, u64)> {
    let groups = one(vec![file(A, None, hours)]);
    let by = UsageGroup::Project;
    let summed = summarize(&groups, &[], &table(), period, by, NOW);
    let buckets = summed.buckets.iter().enumerate();
    buckets
        .filter(|(_, bucket)| bucket.output > 0)
        .map(|(place, bucket)| (place, bucket.output))
        .collect()
}

#[test]
fn pos_each_hour_is_in_its_own_bucket() {
    let hours = [
        (0, "m-1", 1),
        (23, "m-1", 2),
        (24, "m-1", 4),
        (167, "m-1", 8),
    ];

    assert_eq!(filled(UsagePeriod::Day, &hours), [(0, 2), (23, 1)]);
    assert_eq!(filled(UsagePeriod::Week, &hours), [(0, 8), (5, 4), (6, 3)]);
}

#[test]
fn neg_the_hour_before_the_first_bucket_is_in_none() {
    let week = [(167, "m-1", 1), (168, "m-1", 2)];
    let month = [(719, "m-1", 1), (720, "m-1", 2)];

    assert_eq!(filled(UsagePeriod::Week, &week), [(0, 1)]);
    assert_eq!(filled(UsagePeriod::Month, &month), [(0, 1)]);
}

#[test]
fn neg_no_kind_can_take_the_name_of_a_fixed_key() {
    for key in ["_none", "_other"] {
        assert!(KindName::parse(key).is_err(), "{key}");
    }
}

#[test]
fn neg_a_kind_called_none_is_not_the_row_without_a_kind() {
    let groups = one(vec![
        file(A, None, &[(0, "m-1", 5)]),
        file(B, None, &[(0, "m-1", 3)]),
    ]);

    let agents = [record(A, Some("none"), 1, Some(0))];

    let summed = sum(&groups, &agents, UsageGroup::Kind);

    assert_eq!(keys(&summed), ["none", "_none"]);
    let named = row(&summed, "none");
    assert_eq!(
        (named.label.as_str(), named.input, named.sessions),
        ("none", 5, 1)
    );
    let without = row(&summed, "_none");
    assert_eq!(
        (without.label.as_str(), without.input, without.sessions),
        ("No kind recorded", 3, 1)
    );
}

#[test]
fn neg_a_kind_called_other_is_not_the_row_of_the_rest() {
    let groups = one(vec![file(A, None, &[(0, "m-1", 5)])]);
    let names: Vec<String> = (0..100).map(|place| format!("k{place:03}")).collect();
    let mut agents: Vec<AgentUse> = names
        .iter()
        .map(|name| record(B, Some(name), 1, Some(0)))
        .collect();
    agents.push(record(A, Some("other"), 1, Some(0)));

    let summed = sum(&groups, &agents, UsageGroup::Kind);

    assert_eq!(summed.by.len(), 101);
    let other = row(&summed, "other");
    assert_eq!(
        (other.label.as_str(), other.input, other.sessions),
        ("other", 5, 1)
    );
    let rest = row(&summed, "_other");
    assert_eq!(
        (rest.label.as_str(), rest.input, rest.sessions),
        ("Other", 0, 0)
    );
}

#[test]
fn pos_the_rest_sums_the_costs_of_its_models() {
    let names: Vec<String> = (0..100).map(|place| format!("m{place:03}")).collect();
    let mut hours: Vec<(u64, &str, u64)> = names
        .iter()
        .map(|name| (0, name.as_str(), 2_000_000))
        .collect();
    hours.extend([(0, "m-1", 1_000_000), (0, "m-2", 1_000_000)]);
    let mut prices = table();
    prices.push(Price {
        model: "claude-m-2",
        ..PRICES[0]
    });
    let groups = one(vec![file(A, None, &hours)]);
    let by = UsageGroup::Model;

    let summed = summarize(&groups, &[], &prices, UsagePeriod::Day, by, NOW);

    let rest = row(&summed, "_other");
    assert!(close(rest.cost_est.unwrap(), 8.7), "{:?}", rest.cost_est);
    assert!(rest.cost_complete);
}

#[test]
fn neg_a_record_that_ends_where_the_period_starts_has_no_hours() {
    let start = (NOW_HOUR - 23) * HOUR_MS;
    let ended = AgentUse {
        to: Some(start),
        ..record(A, None, 30, None)
    };

    let summed = sum(&Vec::new(), &[ended], UsageGroup::Kind);

    assert_eq!(summed.by, []);
}

#[test]
fn pos_a_record_that_ends_after_now_is_cut_at_now() {
    let ahead = AgentUse {
        to: Some(NOW + 5 * HOUR_MS),
        ..record(A, None, 2, None)
    };

    let summed = sum(&Vec::new(), &[ahead], UsageGroup::Kind);

    assert_eq!(summed.by[0].agent_hours, 2.0);
}
