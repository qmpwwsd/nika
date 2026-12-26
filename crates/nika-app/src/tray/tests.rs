use nika_kernel::view::Snapshot;
use serde_json::{Value, from_str, from_value, json};

use super::*;
use crate::link::LinkState;

fn busy() -> Value {
    match from_str(include_str!(
        "../../../../ui/dev/fixtures/snapshot-busy.json"
    )) {
        Ok(value) => value,
        Err(error) => unreachable!("the fixture is JSON: {error}"),
    }
}

fn snapshot(value: Value) -> Snapshot {
    match from_value(value) {
        Ok(snapshot) => snapshot,
        Err(error) => unreachable!("a snapshot: {error}"),
    }
}

/// The busy fixture with one group, named `name`, whose sessions are in `states`.
fn one_group(name: &str, states: &[&str]) -> Snapshot {
    let mut value = busy();
    let mut group = value["groups"][0].clone();
    let row = group["sessions"][0].clone();
    let rows: Vec<Value> = states
        .iter()
        .map(|state| {
            let mut row = row.clone();
            row["state"] = json!(state);
            row["agent"] = Value::Null;
            row
        })
        .collect();
    group["sessions"] = Value::Array(rows);
    group["name"] = json!(name);
    value["groups"] = json!([group]);
    snapshot(value)
}

#[test]
fn pos_the_tray_line_counts_what_the_page_counts() {
    // The numbers of `ui/src/entities/session/counts.js` for this fixture.
    let view = tray_view(&LinkState::Online, Some(&snapshot(busy())));
    assert_eq!(view.line, "2 need you · 5 working");
    assert!(view.attention);
    let keys: Vec<&str> = view.projects.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(keys.len(), 3);
    assert_eq!(view.projects[0].1, "web-shop — 1 needs you, 2 working");
    assert_eq!(view.projects[2].1, "notes — 1 waiting, 2 working");
}

#[test]
fn pos_news_is_a_snapshot_taken_in_since() {
    let mut heard = Heard::default();
    let online = json!({ "state": "online" });
    let at = heard.seen();
    heard.hear("shell.link", &online);
    assert!(heard.news(at).is_none());
    let at = heard.seen();
    heard.hear("agents", &busy());
    assert!(heard.news(at).is_some());
    // The link says its state again, an unreadable event comes: no news.
    let at = heard.seen();
    heard.hear("shell.link", &online);
    heard.hear("agents", &json!({}));
    assert!(heard.news(at).is_none());
}

#[test]
fn pos_each_link_state_has_a_line() {
    let offline = LinkState::Offline {
        reason: "not-running",
    };
    let mismatch = LinkState::Mismatch { agents: 1 };
    let cases = [
        (&offline, "Host not reachable"),
        (&LinkState::Connecting, "Connecting…"),
        (&mismatch, "nika was updated"),
    ];
    let full = snapshot(busy());
    for (link, line) in cases {
        // A snapshot from before is not shown once the link is not online.
        let view = tray_view(link, Some(&full));
        assert_eq!(view.line, line);
        assert!(view.projects.is_empty() && !view.attention);
    }
    let idle = one_group("web-shop", &["ended"]);
    let view = tray_view(&LinkState::Online, Some(&idle));
    assert_eq!(view.line, "Nothing running");
    assert_eq!(tray_view(&LinkState::Online, None).line, "Connecting…");
    let one = one_group("web-shop", &["attention"]);
    let view = tray_view(&LinkState::Online, Some(&one));
    assert_eq!(view.line, "1 needs you");
}

#[test]
fn neg_a_live_agent_is_never_nothing_running() {
    let cases: [(&[&str], &str); 4] = [
        (&["waiting", "waiting"], "2 waiting"),
        (&["unseen"], "1 starting"),
        (&["waiting", "unseen"], "1 waiting · 1 starting"),
        (&["waiting", "unseen", "working"], "1 working"),
    ];
    for (states, line) in cases {
        let view = tray_view(&LinkState::Online, Some(&one_group("web-shop", states)));
        assert_eq!(view.line, line, "{states:?}");
    }
}

#[test]
fn neg_a_fetched_snapshot_never_replaces_a_newer_one() {
    let mut heard = Heard::default();
    heard.hear("shell.link", &link_event("online"));
    let asked_at = heard.seen();
    heard.hear("agents", &busy());
    assert_eq!(heard.fetched(asked_at, &empty()), Next::Nothing);
    assert_eq!(heard.view().line, "2 need you · 5 working");
}

#[test]
fn neg_a_snapshot_fetched_before_the_link_went_is_not_kept() {
    let mut heard = Heard::default();
    heard.hear("shell.link", &link_event("online"));
    let asked_at = heard.seen();
    heard.hear("shell.link", &link_event("mismatch"));
    assert_eq!(heard.fetched(asked_at, &busy()), Next::Nothing);
    // So the link that comes back asks again.
    assert_eq!(heard.hear("shell.link", &link_event("online")), Next::Fetch);
}

#[test]
fn pos_a_fetched_snapshot_with_nothing_newer_is_taken() {
    let mut heard = Heard::default();
    heard.hear("shell.link", &link_event("online"));
    let asked_at = heard.seen();
    // The link says the same state again: that is no change.
    heard.hear("shell.link", &link_event("online"));
    assert_eq!(heard.fetched(asked_at, &busy()), Next::Show);
    assert_eq!(heard.view().line, "2 need you · 5 working");
}

/// Online, with one thread asking.
fn asking() -> Heard {
    let mut heard = Heard::default();
    heard.hear("shell.link", &link_event("online"));
    assert!(heard.start_asking());
    heard
}

#[test]
fn pos_it_keeps_asking_while_the_link_is_up_and_no_snapshot_came() {
    let mut heard = asking();
    // A refused call changes nothing, so it asks again.
    assert!(heard.keep_asking());
    assert!(heard.keep_asking());
}

#[test]
fn neg_one_thread_asks_at_a_time() {
    let mut heard = asking();
    heard.hear("shell.link", &link_event("mismatch"));
    heard.hear("shell.link", &link_event("online"));
    assert!(!heard.start_asking());
    heard.stopped_asking();
    assert!(heard.start_asking());
}

#[test]
fn neg_it_stops_asking_once_an_answer_or_an_event_came_or_the_link_went() {
    let mut heard = asking();
    let asked_at = heard.seen();
    heard.fetched(asked_at, &busy());
    assert!(!heard.keep_asking());
    let mut heard = asking();
    heard.hear("agents", &busy());
    assert!(!heard.keep_asking());
    let mut heard = asking();
    heard.hear("shell.link", &link_event("offline"));
    assert!(!heard.keep_asking());
    // It stopped, so the link that comes back starts one anew.
    heard.hear("shell.link", &link_event("online"));
    assert!(heard.start_asking());
}

#[test]
fn pos_the_pause_between_tries_grows_and_stays_small() {
    let seconds: Vec<u64> = (0..6).map(|tries| pause(tries).as_secs()).collect();
    assert_eq!(seconds, [1, 2, 4, 5, 5, 5]);
    assert_eq!(pause(u32::MAX).as_secs(), 5);
}

/// A snapshot with no group.
fn empty() -> Value {
    let mut value = busy();
    value["groups"] = json!([]);
    value
}

#[test]
fn pos_the_icon_of_macos_is_a_template_from_the_start_on() {
    // No test builds a tray, so its source is read.
    let system = include_str!("system.rs");
    assert!(system.contains(".icon_as_template(true)"));
    assert!(system.contains(".set_icon_with_as_template("));
    assert!(!system.contains(".set_icon("));
}

#[test]
fn neg_a_hostile_project_name_is_cleaned_and_cut() {
    let hostile = "a&b\n\u{202e}evil\u{7}\ttail-of-a-very-long-project-name-here";
    let view = tray_view(&LinkState::Online, Some(&one_group(hostile, &["ended"])));
    let label = &view.projects[0].1;
    assert_eq!(label, "a&&b evil tail-of-a-very-lon…");
    assert_eq!(label.replace("&&", "&").chars().count(), 28);
    assert!(!label.chars().any(|c| c.is_control() || c == '\u{202e}'));
    let blank = tray_view(
        &LinkState::Online,
        Some(&one_group("\u{200b}\n", &["ended"])),
    );
    assert_eq!(blank.projects[0].1, "untitled");
}

fn link_event(state: &str) -> Value {
    json!({ "state": state, "reason": null, "agents": 2 })
}

#[test]
fn pos_the_tray_follows_the_events_of_the_link() {
    let mut heard = Heard::default();
    assert_eq!(heard.view().line, "Connecting…");
    // Online with no snapshot yet: the caller has to ask for one.
    assert_eq!(heard.hear("shell.link", &link_event("online")), Next::Fetch);
    assert_eq!(heard.hear("agents", &busy()), Next::Show);
    assert_eq!(heard.view().line, "2 need you · 5 working");
    // The link says online again: what is known is still good.
    assert_eq!(heard.hear("shell.link", &link_event("online")), Next::Show);
    assert_eq!(
        heard.hear("shell.link", &link_event("mismatch")),
        Next::Show
    );
    assert_eq!(heard.view().line, "nika was updated");
    // What was seen before the link went is not shown when it is back.
    assert_eq!(heard.hear("shell.link", &link_event("online")), Next::Fetch);
    assert_eq!(heard.view().line, "Connecting…");
}

#[test]
fn neg_other_events_and_garbage_change_nothing() {
    let mut heard = Heard::default();
    heard.hear("shell.link", &link_event("online"));
    heard.hear("agents", &busy());
    let before = heard.view();
    assert_eq!(heard.hear("agents", &json!({ "groups": 3 })), Next::Nothing);
    assert_eq!(heard.hear("terminal.data", &json!({})), Next::Nothing);
    assert_eq!(heard.view(), before);
    heard.hear("shell.link", &json!({ "state": 7 }));
    assert_eq!(heard.view().line, "Host not reachable");
}

#[test]
fn pos_at_most_eight_projects() {
    let mut value = busy();
    let group = value["groups"][0].clone();
    let groups: Vec<Value> = (0..12)
        .map(|n| {
            let mut group = group.clone();
            group["key"] = json!(format!("{n:016x}"));
            group
        })
        .collect();
    value["groups"] = Value::Array(groups);
    let view = tray_view(&LinkState::Online, Some(&snapshot(value)));
    assert_eq!(view.projects.len(), 8);
}

#[test]
fn pos_each_item_of_the_menu_has_its_press() {
    let key = "aaaaaaaaaaaaaaaa";
    assert_eq!(pressed("open"), Some(Press::Open));
    assert_eq!(pressed("login"), Some(Press::Login));
    assert_eq!(pressed("quit"), Some(Press::Quit));
    assert_eq!(pressed("quit-end"), Some(Press::QuitAndEnd));
    match pressed(&format!("project:{key}")) {
        Some(Press::Project(found)) => assert_eq!(found.as_str(), key),
        other => unreachable!("{other:?}"),
    }
}

#[test]
fn neg_an_unknown_id_presses_nothing() {
    for id in ["", "status", "project:", "project:../x", "quit-and-end"] {
        assert_eq!(pressed(id), None, "{id:?}");
    }
}
