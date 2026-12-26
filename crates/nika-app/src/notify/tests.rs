use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nika_kernel::ids::SessionId;
use nika_kernel::view::Snapshot;
use serde_json::{Value, from_str, from_value, json};
use tauri::Manager;
use tauri::plugin::Plugin;
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

use super::*;
use crate::tray::Heard;

fn id(n: u8) -> String {
    SessionId::from_random([n; 16]).as_str().to_owned()
}

/// One row: its session, its state and, for an agent of nika, its name and status.
fn row(n: u8, state: &str, agent: Option<(&str, &str)>) -> Value {
    let fixture: Value = match from_str(include_str!(
        "../../../../ui/dev/fixtures/snapshot-busy.json"
    )) {
        Ok(value) => value,
        Err(error) => unreachable!("the fixture is JSON: {error}"),
    };
    let mut row = fixture["groups"][0]["sessions"][0].clone();
    row["session"] = json!(id(n));
    row["state"] = json!(state);
    row["name"] = json!("Model words in the session name");
    row["attention"] = json!("Model words in the attention");
    row["title"] = json!("Model words in the title");
    match agent {
        Some((name, status)) => {
            row["agent"]["name"] = json!(name);
            row["agent"]["status"] = json!(status);
        }
        None => row["agent"] = Value::Null,
    }
    row
}

fn waiting(n: u8) -> Value {
    row(n, "attention", None)
}

/// What an `agents` event carries.
fn data(project: &str, rows: &[Value]) -> Value {
    json!({
        "groups": [{
            "key": "aaaaaaaaaaaaaaaa", "kind": "project", "name": project, "dir": null,
            "hidden": 0, "sessions": rows,
        }],
        "hidden": 0, "skipped": 0, "more": 0,
        "sessions_readable": true, "transcripts_readable": true,
    })
}

fn snapshot_of(project: &str, rows: &[Value]) -> Snapshot {
    match from_value(data(project, rows)) {
        Ok(snapshot) => snapshot,
        Err(error) => unreachable!("a snapshot: {error}"),
    }
}

fn shop(rows: &[Value]) -> Snapshot {
    snapshot_of("web-shop", rows)
}

fn bodies(notices: &[Notice]) -> Vec<&str> {
    notices.iter().map(|notice| notice.body.as_str()).collect()
}

/// A notifier that has seen its first snapshot, with `rows` in it.
fn after(rows: &[Value]) -> Notifier {
    let mut notifier = Notifier::new();
    notifier.on_snapshot(&shop(rows), true, false);
    notifier
}

fn told(notifier: &mut Notifier, rows: &[Value]) -> Vec<Notice> {
    notifier.on_snapshot(&shop(rows), true, false)
}

#[test]
fn pos_a_new_need_is_one_notice() {
    let mut notifier = after(&[]);
    let rows = [row(1, "attention", Some(("agent-1", "working")))];
    let notices = told(&mut notifier, &rows);
    assert_eq!(bodies(&notices), ["agent-1 in web-shop needs you"]);
    assert_eq!(notices[0].title, "nika");

    let notices = told(&mut notifier, &[rows[0].clone(), waiting(2)]);
    assert_eq!(bodies(&notices), ["A session in web-shop needs you"]);
}

#[test]
fn neg_the_same_need_is_not_told_twice() {
    let mut notifier = after(&[]);
    assert_eq!(told(&mut notifier, &[waiting(1)]).len(), 1);
    assert_eq!(told(&mut notifier, &[waiting(1)]), Vec::new());
    // Two rows of one session are one need, as in the bell's inbox.
    assert_eq!(told(&mut notifier, &[waiting(2), waiting(2)]).len(), 1);
}

#[test]
fn pos_a_second_need_is_told_again() {
    let mut notifier = after(&[]);
    assert_eq!(told(&mut notifier, &[waiting(1)]).len(), 1);
    let working = [row(1, "working", None)];
    assert_eq!(told(&mut notifier, &working), Vec::new());
    assert_eq!(told(&mut notifier, &[waiting(1)]).len(), 1);
}

#[test]
fn neg_the_first_snapshot_tells_nothing() {
    let mut notifier = Notifier::new();
    for _ in 0..2 {
        let notices = told(&mut notifier, &[waiting(1), waiting(2)]);
        assert_eq!(notices, Vec::new());
    }
}

/// What the notifier tells when `heard` takes an event in, as the tray hands it on.
fn hears(heard: &mut Heard, notifier: &mut Notifier, ev: &str, data: &Value) -> Vec<Notice> {
    let at = heard.seen();
    heard.hear(ev, data);
    match heard.news(at) {
        Some(snapshot) => notifier.on_snapshot(snapshot, true, false),
        None => Vec::new(),
    }
}

#[test]
fn neg_a_lost_link_does_not_tell_a_need_again() {
    let (mut heard, mut notifier) = (Heard::default(), Notifier::new());
    let online = json!({ "state": "online" });
    let offline = json!({ "state": "offline" });
    let second = row(2, "attention", Some(("agent-2", "working")));
    let events = [
        ("shell.link", online.clone()),
        ("agents", data("web-shop", &[waiting(1)])),
        ("shell.link", offline),
        ("shell.link", online),
        ("agents", data("web-shop", &[waiting(1), second])),
    ];
    let notices: Vec<Notice> = events
        .iter()
        .flat_map(|(ev, data)| hears(&mut heard, &mut notifier, ev, data))
        .collect();
    assert_eq!(bodies(&notices), ["agent-2 in web-shop needs you"]);
}

#[test]
fn neg_an_unreadable_list_forgets_no_need() {
    let unreadable = |rows: &[Value]| {
        let mut snapshot = shop(rows);
        snapshot.sessions_readable = false;
        snapshot
    };
    let mut notifier = after(&[]);
    assert_eq!(told(&mut notifier, &[waiting(1)]).len(), 1);
    notifier.on_snapshot(&unreadable(&[]), true, false);
    assert_eq!(told(&mut notifier, &[waiting(1)]), Vec::new());
    // A readable list without it proves the need is over.
    told(&mut notifier, &[]);
    assert_eq!(told(&mut notifier, &[waiting(1)]).len(), 1);
    // So does a row that an unreadable list does have.
    notifier.on_snapshot(&unreadable(&[row(1, "working", None)]), true, false);
    assert_eq!(told(&mut notifier, &[waiting(1)]).len(), 1);
}

#[test]
fn neg_off_or_focused_tells_nothing_later_either() {
    for (on, focused) in [(false, false), (true, true)] {
        let mut notifier = after(&[]);
        let need = shop(&[waiting(1)]);
        assert_eq!(notifier.on_snapshot(&need, on, focused), Vec::new());
        assert_eq!(notifier.on_snapshot(&need, true, false), Vec::new());
    }
}

#[test]
fn neg_a_failed_agent_and_other_states_need_nothing() {
    let mut notifier = after(&[]);
    let rows = [
        row(1, "attention", Some(("agent-1", "failed"))),
        row(2, "waiting", None),
        row(3, "working", None),
        row(4, "ended", None),
        row(5, "unseen", None),
    ];
    assert_eq!(told(&mut notifier, &rows), Vec::new());
}

#[test]
fn pos_four_at_once_are_one_notice() {
    let rows: Vec<Value> = (1..=4).map(waiting).collect();
    let notices = told(&mut after(&[]), &rows);
    assert_eq!(bodies(&notices), ["4 agents need you"]);
    assert_eq!(told(&mut after(&[]), &rows[..3]).len(), 3);
    // Only the new ones count.
    assert_eq!(told(&mut after(&rows[..1]), &rows).len(), 3);
}

#[test]
fn neg_markup_and_control_characters_are_plain() {
    let text = "<b>&\u{202e}x";
    assert_eq!(plain(text, true), "&lt;b&gt;&amp;x");
    assert_eq!(plain(text, false), "<b>&x");
    assert_eq!(
        plain(" two\nlines\tof\u{1b}[31m text ", false),
        "two lines of text"
    );
    assert_eq!(plain("\u{200b}\u{202e}\n", false), "");

    let snapshot = snapshot_of("<b>\u{202e}", &[waiting(1)]);
    let mut notifier = after(&[]);
    let notices = notifier.on_snapshot(&snapshot, true, false);
    let name = plain("<b>", cfg!(target_os = "linux"));
    assert_eq!(bodies(&notices), [format!("A session in {name} needs you")]);
}

#[test]
fn pos_a_long_name_is_cut_at_forty_characters() {
    let forty = "é".repeat(40);
    assert_eq!(plain(&forty, false), forty);
    let cut = plain(&"é".repeat(41), false);
    assert_eq!(cut, format!("{}…", "é".repeat(39)));
    // The mark of a character is not cut off from it in the escapes.
    assert_eq!(
        plain(&"&".repeat(41), true),
        format!("{}…", "&amp;".repeat(39))
    );
}

#[test]
fn pos_an_empty_project_name_is_left_out() {
    let agent = row(2, "attention", Some(("agent-2", "working")));
    for first in [waiting(1), agent] {
        let mut notifier = after(&[]);
        let notices = notifier.on_snapshot(&snapshot_of("\u{202e} ", &[first]), true, false);
        assert_eq!(bodies(&notices), ["An agent needs you"]);
    }
}

#[test]
fn neg_a_session_name_is_never_in_a_notice() {
    let agent = row(2, "attention", Some(("agent-2", "working")));
    let notices = told(&mut after(&[]), &[waiting(1), agent]);
    for notice in &notices {
        assert!(!notice.body.contains("Model words"), "{}", notice.body);
        assert!(!notice.title.contains("Model words"), "{}", notice.title);
    }
    assert_eq!(notices.len(), 2);
}

/// Passes on what it is asked to show.
struct Shown(Mutex<Sender<String>>);

impl Show for Shown {
    fn show(&self, notice: &Notice) {
        if let Ok(to) = self.0.lock() {
            let _ = to.send(notice.body.clone());
        }
    }
}

fn alerts() -> (Alerts, Receiver<String>) {
    let (tx, rx) = mpsc::channel();
    (Alerts::new(Arc::new(Shown(Mutex::new(tx)))), rx)
}

fn answer(on: bool) -> Value {
    json!({ "settings": { "notifications": { "needsYou": on } } })
}

fn next(shown: &Receiver<String>) -> String {
    match shown.recv_timeout(Duration::from_secs(20)) {
        Ok(body) => body,
        Err(error) => unreachable!("a notice is shown: {error}"),
    }
}

#[test]
fn neg_until_a_setting_passed_nothing_is_shown() {
    let (alerts, shown) = alerts();
    alerts.snapshot(&shop(&[]));
    alerts.snapshot(&shop(&[waiting(1)]));
    // An answer with no such value changes nothing.
    alerts.settings(&json!({ "settings": {} }));
    alerts.snapshot(&snapshot_of("notes", &[waiting(1), waiting(2)]));
    alerts.settings(&answer(true));
    alerts.snapshot(&snapshot_of("third", &[waiting(1), waiting(2), waiting(3)]));
    assert_eq!(next(&shown), "A session in third needs you");
}

#[test]
fn pos_the_setting_and_the_focus_are_heeded() {
    let (alerts, shown) = alerts();
    alerts.settings(&answer(true));
    alerts.snapshot(&shop(&[]));
    alerts.focus(true);
    alerts.snapshot(&snapshot_of("seen", &[waiting(1)]));
    alerts.focus(false);
    alerts.settings(&answer(false));
    alerts.snapshot(&snapshot_of("off", &[waiting(1), waiting(2)]));
    alerts.settings(&answer(true));
    alerts.snapshot(&snapshot_of("told", &[waiting(1), waiting(2), waiting(3)]));
    assert_eq!(next(&shown), "A session in told needs you");
}

/// Never returns until the test ends, and counts who is inside.
struct Hangs(Mutex<Sender<()>>, Mutex<Receiver<()>>);

impl Show for Hangs {
    fn show(&self, _notice: &Notice) {
        if let Ok(entered) = self.0.lock() {
            let _ = entered.send(());
        }
        if let Ok(until) = self.1.lock() {
            let _ = until.recv();
        }
    }
}

#[test]
fn neg_a_show_that_hangs_stops_nothing_and_has_one_thread() {
    let (entered_tx, entered) = mpsc::channel();
    let (release, until) = mpsc::channel::<()>();
    let show = Arc::new(Hangs(Mutex::new(entered_tx), Mutex::new(until)));
    let alerts = Alerts::new(show);
    alerts.settings(&answer(true));
    alerts.snapshot(&shop(&[]));
    // Far more than the queue takes: none of these calls waits.
    for n in 0..100 {
        alerts.snapshot(&shop(&[waiting(n)]));
    }
    assert!(entered.recv_timeout(Duration::from_secs(20)).is_ok());
    assert!(entered.recv_timeout(Duration::from_millis(100)).is_err());
    drop(release);
}

#[test]
fn neg_the_page_has_no_notification_permission() {
    let capability = include_str!("../../capabilities/main.json");
    assert!(!capability.contains("notification"));
    // The plugin would put a script into the page that takes `window.Notification` and calls a
    // command the page may not call.
    let own = tauri_plugin_notification::init::<MockRuntime>();
    assert!(own.initialization_script_2().is_some());
    let quiet = plugin::<MockRuntime>();
    assert!(quiet.initialization_script_2().is_none());
    assert_eq!(quiet.name(), own.name());

    // The app has what `show` needs.
    let app = mock_builder()
        .plugin(plugin())
        .build(mock_context(noop_assets()));
    let Ok(app) = app else {
        unreachable!("the mock app builds")
    };
    let managed = app.try_state::<tauri_plugin_notification::Notification<MockRuntime>>();
    assert!(managed.is_some());
}
