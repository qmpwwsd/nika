use serde_json::json;

use super::{End, plan};

/// The events and times of a script.
fn shape(brief: &str) -> Vec<(u64, &'static str)> {
    plan(brief)
        .steps
        .iter()
        .map(|s| (s.at_ms, s.event))
        .collect()
}

#[test]
fn pos_say_hello_is_four_events_at_0_300_350_and_1000_ms() {
    let plan = plan("say hello");
    let steps: Vec<_> = plan.steps.iter().map(|s| (s.at_ms, s.event)).collect();
    assert_eq!(
        steps,
        [
            (0, "UserPromptSubmit"),
            (300, "PreToolUse"),
            (350, "PostToolUse"),
            (1000, "Stop")
        ]
    );
    assert_eq!(plan.end, End::Wait);
    assert!(!plan.prints_brief);
    assert_eq!(plan.steps[0].fields, json!({"prompt": "say hello"}));
    assert_eq!(
        plan.steps[1].fields,
        json!({"tool_name": "Bash", "tool_input": {"command": "echo hello"}})
    );
    assert_eq!(
        plan.steps[2].fields["tool_input"],
        json!({"command": "echo hello"})
    );
    assert_eq!(plan.steps[3].fields["background_tasks"], json!([]));
}

#[test]
fn pos_background_task_stops_with_one_background_task() {
    let plan = plan("fake background-task now");
    let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
    assert_eq!(events, ["UserPromptSubmit", "Stop"]);
    assert_eq!(
        plan.steps[1].fields["background_tasks"],
        json!([{"id": "b1"}])
    );
    assert_eq!(plan.end, End::Wait);
}

#[test]
fn pos_hold_permission_asks_between_the_prompt_and_the_stop() {
    let plan = plan("fake hold-permission now");
    let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
    assert_eq!(events, ["UserPromptSubmit", "PermissionRequest", "Stop"]);
    assert_eq!(plan.steps[1].fields["tool_name"], "Bash");
    assert_eq!(plan.end, End::Wait);
}

#[test]
fn pos_nika_status_posts_the_prompt_and_then_asks() {
    let plan = plan("fake nika-status now");
    let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
    assert_eq!(events, ["UserPromptSubmit"]);
    assert_eq!(plan.end, End::AsksStatus);
}

#[test]
fn pos_nika_attach_posts_the_prompt_and_then_attaches_to_itself() {
    let plan = plan("fake nika-attach now");
    let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
    assert_eq!(events, ["UserPromptSubmit"]);
    assert_eq!(plan.end, End::AsksAttach);
}

#[test]
fn pos_stty_size_posts_the_prompt_and_then_says_sizes() {
    let plan = plan("fake stty-size now");
    let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
    assert_eq!(events, ["UserPromptSubmit"]);
    assert_eq!(plan.end, End::SaysSize);
}

#[test]
fn pos_exit_nonzero_posts_the_prompt_and_exits_3_with_no_session_end() {
    let plan = plan("fake exit-nonzero now");
    let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
    assert_eq!(events, ["UserPromptSubmit"]);
    assert_eq!(plan.end, End::Exit(3));
}

#[test]
fn pos_exit_after_posts_the_prompt_and_exits_at_the_time_the_brief_gives() {
    for (brief, ms) in [
        ("fake exit-after 0 ms", 0),
        ("fake exit-after 1500 ms", 1500),
        ("fake exit-after 60000 ms", 60_000),
    ] {
        let plan = plan(brief);
        let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
        assert_eq!(events, ["UserPromptSubmit"], "{brief}");
        assert_eq!(plan.end, End::ExitAfter(ms), "{brief}");
        assert!(!plan.prints_brief, "{brief}");
    }
}

#[test]
fn neg_exit_after_with_a_time_that_is_not_plain_digits_in_range_is_no_scenario() {
    for near in [
        "fake exit-after 60001 ms",
        "fake exit-after 999999999999999999999 ms",
        "fake exit-after -5 ms",
        "fake exit-after +5 ms",
        "fake exit-after 1_0 ms",
        "fake exit-after 0x10 ms",
        "fake exit-after 1.5 ms",
        "fake exit-after  1500 ms",
        "fake exit-after 1500  ms",
        "fake exit-after 1500ms",
        "fake exit-after 1500 s",
        "fake exit-after  ms",
        "fake exit-after ms",
        "fake exit-after 1500 ms ",
        "Fake exit-after 1500 ms",
    ] {
        let plan = plan(near);
        assert!(plan.prints_brief, "{near:?}");
        assert_eq!(plan.end, End::Wait, "{near:?}");
    }
}

#[test]
fn pos_canary_secret_is_say_hello_with_the_canary_as_the_tool_command() {
    let canary = crate::canary();
    let plan = plan("fake canary-secret now");
    let hello: Vec<_> = plan.steps.iter().map(|s| (s.at_ms, s.event)).collect();
    assert_eq!(hello, shape("say hello"));
    assert_eq!(
        plan.steps[1].fields["tool_input"]["command"],
        canary.as_str()
    );
    // Only the PreToolUse command holds it.
    assert!(!plan.steps[2].fields.to_string().contains(&canary));
    assert_eq!(plan.end, End::Wait);
}

#[test]
fn pos_any_other_brief_is_prompt_and_stop_and_prints_the_brief() {
    for brief in [
        "hello",
        "-x \"q\"\nline é",
        "fake unknown now",
        "say hello now",
    ] {
        let plan = plan(brief);
        let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
        assert_eq!(events, ["UserPromptSubmit", "Stop"], "{brief}");
        assert!(plan.prints_brief, "{brief}");
        assert_eq!(plan.end, End::Wait);
        assert_eq!(plan.steps[0].fields, json!({"prompt": brief}));
    }
}

#[test]
fn neg_the_scenario_is_chosen_by_the_exact_text() {
    for near in [
        "say hello ",
        " say hello",
        "Say hello",
        "say  hello",
        "say hello\n",
        "fake background-task",
        "fake background-task now ",
        "fake Hold-permission now",
        "fake exit-nonzero  now",
        "fake nika-attach",
        "fake stty-size  now",
        "",
    ] {
        assert!(plan(near).prints_brief, "{near:?}");
    }
}
