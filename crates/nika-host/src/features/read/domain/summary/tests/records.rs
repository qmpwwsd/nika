//! What nika's records of its agents add to the rows: hours, and rows of their own.

use super::*;

#[test]
fn pos_agent_hours_inside_the_period() {
    // The last millisecond of the hour, where the window of the buckets is the last 24 hours.
    let now = (NOW_HOUR + 1) * HOUR_MS - 1;
    let at = |from: u64, to: Option<u64>| AgentUse {
        from: now - from * HOUR_MS,
        to: to.map(|to| now - to * HOUR_MS),
        ..record(A, None, 0, None)
    };
    let hours = |agents: &[AgentUse]| {
        let kind = UsageGroup::Kind;
        summarize(&Vec::new(), agents, &table(), UsagePeriod::Day, kind, now)
            .by
            .first()
            .map(|row| row.agent_hours)
    };

    assert_eq!(hours(&[at(26, Some(1))]), Some(23.0));
    assert_eq!(hours(&[at(2, None)]), Some(2.0));
    assert_eq!(hours(&[at(2, Some(1)), at(2, Some(1))]), Some(2.0));
    assert_eq!(hours(&[]), None);
}

#[test]
fn pos_agent_hours_start_with_the_first_bucket() {
    let summed = sum(
        &Vec::new(),
        &[record(A, None, 26, Some(1))],
        UsageGroup::Kind,
    );

    assert_eq!(summed.by[0].agent_hours, 22.5);
}

#[test]
fn pos_agent_hours_have_two_decimals_rounded_at_the_end() {
    let short = AgentUse {
        from: NOW - 14_400,
        ..record(A, None, 0, None)
    };

    // 0.004 h each: alone 0.00, together 0.01.
    let summed = sum(&Vec::new(), &[short.clone(), short], UsageGroup::Kind);

    assert_eq!(summed.by[0].agent_hours, 0.01);
}

#[test]
fn pos_a_row_without_a_record_has_no_agent_hours() {
    let groups = one(vec![file(A, None, &[(0, "m-1", 1)])]);

    let summed = sum(&groups, &[], UsageGroup::Project);

    assert_eq!(summed.by[0].agent_hours, 0.0);
}

#[test]
fn pos_a_record_alone_makes_the_row_of_its_own_group_model_and_kind() {
    let groups = vec![group(project("2"), "two", Vec::new())];
    let with = AgentUse {
        group: project("2"),
        model: Some(model("m-1")),
        ..record(A, Some("scout"), 1, Some(0))
    };
    let without = record(B, None, 1, Some(0));

    for (by, key, label) in [
        (UsageGroup::Project, "2222222222222222", "two"),
        (UsageGroup::Model, "claude-m-1", "claude-m-1"),
        (UsageGroup::Kind, "scout", "scout"),
    ] {
        let summed = sum(&groups, std::slice::from_ref(&with), by);

        assert_eq!(keys(&summed), [key]);
        let made = &summed.by[0];
        assert_eq!(made.label, label);
        assert_eq!((made.input, made.sessions), (0, 0));
        assert_eq!(made.agent_hours, 1.0);
        assert_eq!((made.cost_est, made.cost_complete), (None, true));
    }
    let by_model = sum(&groups, std::slice::from_ref(&without), UsageGroup::Model);
    assert_eq!(keys(&by_model), ["_none"]);
    assert_eq!(by_model.by[0].label, "No model recorded");
    let by_kind = sum(&groups, &[without], UsageGroup::Kind);
    assert_eq!(by_kind.by[0].label, "No kind recorded");
}

#[test]
fn pos_a_record_of_a_group_that_is_not_in_the_slice_has_its_key_as_label() {
    let stray = AgentUse {
        group: project("9"),
        ..record(A, None, 1, Some(0))
    };

    let summed = sum(&Vec::new(), &[stray], UsageGroup::Project);

    assert_eq!(keys(&summed), ["9999999999999999"]);
    assert_eq!(summed.by[0].label, "9999999999999999");
}

#[test]
fn neg_a_record_outside_the_period_or_backwards_makes_no_row() {
    let backwards = record(A, None, 1, Some(2));
    let past = record(A, None, 30, Some(25));
    let future = AgentUse {
        from: NOW + 1,
        ..record(A, None, 0, None)
    };
    let future_ended = AgentUse {
        to: Some(NOW + HOUR_MS),
        ..future.clone()
    };

    for agent in [backwards, past, future, future_ended] {
        let summed = sum(&Vec::new(), std::slice::from_ref(&agent), UsageGroup::Kind);

        assert!(summed.by.is_empty(), "{agent:?}");
    }
}
