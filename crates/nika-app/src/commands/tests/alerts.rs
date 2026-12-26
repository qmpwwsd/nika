//! The settings answers that pass the bridge, as the notifications take them.

use nika_kernel::view::Snapshot;

use super::*;
use crate::notify::{Alerts, Notice, Show};

/// Answers each settings op as the host does, with `needsYou` as the op's args have it.
struct Settings;

impl HostLink for Settings {
    fn call(&self, op: &str, args: Value) -> Result<Value, ErrorBody> {
        let on = json!({ "settings": { "notifications": { "needsYou": args["patch"] != json!(null) } } });
        Ok(if op == "ping" { Value::Null } else { on })
    }

    fn state(&self) -> LinkState {
        LinkState::Online
    }

    fn restart_host(&self) -> Result<(), ErrorBody> {
        Ok(())
    }

    fn tell(&self) {}
}

struct Shown(Mutex<mpsc::Sender<String>>);

impl Show for Shown {
    fn show(&self, notice: &Notice) {
        if let Ok(to) = self.0.lock() {
            let _ = to.send(notice.body.clone());
        }
    }
}

/// A snapshot with a session that needs the user in each of the projects `names`.
fn needs(names: &[&str]) -> Snapshot {
    let groups: Vec<Value> = names
        .iter()
        .zip(1..)
        .map(|(name, n)| {
            let fixture: Value = ok(serde_json::from_str(include_str!(
                "../../../../../ui/dev/fixtures/snapshot-busy.json"
            )));
            let mut group = fixture["groups"][0].clone();
            let mut row = group["sessions"][0].clone();
            row["session"] = json!(nika_kernel::ids::SessionId::from_random([n; 16]).as_str());
            row["state"] = json!("attention");
            row["agent"] = Value::Null;
            group["name"] = json!(name);
            group["sessions"] = json!([row]);
            group
        })
        .collect();
    ok(serde_json::from_value(json!({
        "groups": groups, "hidden": 0, "skipped": 0, "more": 0,
        "sessions_readable": true, "transcripts_readable": true,
    })))
}

fn call(window: &WebviewWindow<MockRuntime>, op: &str, args: &Value) {
    let body = json!({ "op": op, "args": args });
    let answer = send(window, APP_URL, "host_call", body);
    assert!(answer.is_ok(), "{op}: {answer:?}");
}

#[test]
fn pos_a_settings_answer_that_passes_is_taken() {
    let (tx, shown) = mpsc::channel();
    let shell = Shell::new(
        Arc::new(Settings),
        Arc::new(Recorded::default()),
        Arc::new(NoDialog),
        false,
    )
    .with_alerts(Alerts::new(Arc::new(Shown(Mutex::new(tx)))));
    let app = app_with(shell);
    let window = window_of(&app, "main");
    let shell = app.state::<Shell>();
    let Some(alerts) = shell.alerts.as_ref() else {
        unreachable!("the shell has them")
    };
    let next = || ok(shown.recv_timeout(Duration::from_secs(20)));

    alerts.snapshot(&needs(&[]));
    let set = json!({ "patch": { "notifications": {} } });
    call(&window, "ping", &json!({}));
    alerts.snapshot(&needs(&["one"]));
    call(&window, "settings.set", &set);
    alerts.snapshot(&needs(&["one", "two"]));
    assert_eq!(next(), "A session in two needs you");

    // `settings.get` here answers "off".
    call(&window, "settings.get", &json!({}));
    alerts.snapshot(&needs(&["one", "two", "three"]));
    call(&window, "settings.set", &set);
    alerts.snapshot(&needs(&["one", "two", "three", "four"]));
    assert_eq!(next(), "A session in four needs you");
}
