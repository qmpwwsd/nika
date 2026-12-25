//! The commands through a mock window, with the capability and the context of the app.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{App, Listener, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use super::*;
use crate::PAGE_COMMANDS;
use crate::link::{LinkState, NoHost, PageEvent};

const APP_URL: &str = if cfg!(windows) {
    "http://tauri.localhost"
} else {
    "tauri://localhost"
};

/// Records what would have been opened, so no test opens a browser.
#[derive(Default)]
struct Recorded {
    links: Mutex<Vec<String>>,
    refuses: bool,
}

impl Opener for Recorded {
    fn open(&self, url: &str) -> std::io::Result<()> {
        if let Ok(mut links) = self.links.lock() {
            links.push(url.to_owned());
        }
        if self.refuses {
            return Err(std::io::Error::other("no browser"));
        }
        Ok(())
    }
}

struct Silent(Mutex<mpsc::Receiver<()>>);

impl HostLink for Silent {
    /// Answers only after the test has dropped its end of the channel.
    fn call(&self, _op: &str, _args: Value) -> Result<Value, ErrorBody> {
        if let Ok(wait) = self.0.lock() {
            let _ = wait.recv();
        }
        Ok(Value::Null)
    }

    fn state(&self) -> LinkState {
        LinkState::Online
    }

    fn restart_host(&self) -> Result<(), ErrorBody> {
        Ok(())
    }

    fn tell(&self) {}
}

/// Answers each call with what it was asked, and counts how often it is told to send its state.
#[derive(Default)]
struct Echo {
    told: AtomicUsize,
}

impl HostLink for Echo {
    fn call(&self, op: &str, args: Value) -> Result<Value, ErrorBody> {
        Ok(json!({ "op": op, "args": args }))
    }

    fn state(&self) -> LinkState {
        LinkState::Online
    }

    fn restart_host(&self) -> Result<(), ErrorBody> {
        Ok(())
    }

    fn tell(&self) {
        self.told.fetch_add(1, Ordering::SeqCst);
    }
}

fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => unreachable!("the test's set-up works: {error}"),
    }
}

fn app_with(shell: Shell) -> App<MockRuntime> {
    ok(with_commands(mock_builder(), shell).build(crate::context::<MockRuntime>()))
}

fn window_of(app: &App<MockRuntime>, label: &str) -> WebviewWindow<MockRuntime> {
    let page = WebviewUrl::App("index.html".into());
    ok(WebviewWindowBuilder::new(app, label, page).build())
}

fn shell_over(opener: Arc<Recorded>) -> Shell {
    Shell::new(Arc::new(NoHost), opener, false)
}

fn send(
    window: &WebviewWindow<MockRuntime>,
    url: &str,
    cmd: &str,
    body: Value,
) -> Result<Value, String> {
    let request = InvokeRequest {
        cmd: cmd.to_owned(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: ok(url.parse()),
        body: InvokeBody::Json(body),
        headers: tauri::http::HeaderMap::default(),
        invoke_key: INVOKE_KEY.to_owned(),
    };
    match get_ipc_response(window, request) {
        Ok(body) => Ok(ok(body.deserialize::<Value>())),
        Err(Value::String(text)) => Err(text),
        Err(value) => Err(value.to_string()),
    }
}

/// One call on a fresh app with no host, from the window `label` at the address `url`.
fn ask(label: &str, url: &str, cmd: &str, body: Value) -> Result<Value, String> {
    let app = app_with(shell_over(Arc::default()));
    send(&window_of(&app, label), url, cmd, body)
}

fn main_asks(cmd: &str, body: Value) -> Result<Value, String> {
    ask("main", APP_URL, cmd, body)
}

fn refusal(answer: Result<Value, String>) -> Value {
    ok(serde_json::from_str(&answer.err().unwrap_or_default()))
}

/// A body every command accepts, so only the capability can refuse it.
fn body_of(cmd: &str) -> Value {
    match cmd {
        "host_call" => json!({ "op": "ping", "args": {} }),
        "open_link" => json!({ "url": "https://claude.ai/code/session_aaaa" }),
        "window" => json!({ "action": "state" }),
        "theme" => json!({ "theme": "dark" }),
        _ => json!({}),
    }
}

#[test]
fn pos_the_main_window_may_call_each_page_command() {
    let state = ok(main_asks("window", body_of("window")));
    assert_eq!(state["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(state["fake"], false);
    assert_eq!(state["zoom"], 1.0);
    for nothing in ["login_item", "config_dir", "state_dir"] {
        assert_eq!(state.get(nothing), Some(&Value::Null), "{nothing}");
    }
    let refused = refusal(main_asks("host_call", body_of("host_call")));
    assert_eq!(
        refused,
        json!({ "code": "unavailable", "reason": "no-host" })
    );
    assert_eq!(
        main_asks("open_link", body_of("open_link")),
        Ok(Value::Null)
    );
    assert_eq!(main_asks("theme", body_of("theme")), Ok(Value::Null));
    let refused = refusal(main_asks("pick_folder", json!({})));
    assert_eq!(
        refused,
        json!({ "code": "unavailable", "reason": "no-host" })
    );
}

#[test]
fn neg_another_window_is_refused() {
    for cmd in PAGE_COMMANDS {
        let error = ask("other", APP_URL, cmd, body_of(cmd)).err();
        let error = error.unwrap_or_default();
        assert!(error.contains("not allowed on window"), "{cmd}: {error}");
    }
}

#[test]
fn neg_another_origin_is_refused() {
    for cmd in PAGE_COMMANDS {
        let error = ask("main", "https://example.com", cmd, body_of(cmd)).err();
        let error = error.unwrap_or_default();
        assert!(error.contains("not allowed"), "{cmd}: {error}");
    }
}

#[test]
fn neg_no_plugin_command_but_listen_and_unlisten() {
    let app = app_with(shell_over(Arc::default()));
    let window = window_of(&app, "main");
    let listen = json!({ "event": "host_event", "target": { "kind": "Any" }, "handler": 7 });
    let id = ok(send(&window, APP_URL, "plugin:event|listen", listen));
    let unlisten = json!({ "event": "host_event", "eventId": id });
    assert_eq!(
        send(&window, APP_URL, "plugin:event|unlisten", unlisten),
        Ok(Value::Null)
    );
    for cmd in [
        "plugin:event|emit",
        "plugin:event|emit_to",
        "plugin:window|close",
        "plugin:webview|create_webview",
        "plugin:app|version",
    ] {
        let body = json!({ "event": "host_event", "target": "main", "payload": {} });
        let error = send(&window, APP_URL, cmd, body).err().unwrap_or_default();
        assert!(error.contains("not allowed"), "{cmd}: {error}");
    }
}

#[test]
fn pos_each_window_action_is_taken_and_zoom_is_kept() {
    let app = app_with(shell_over(Arc::default()));
    let window = window_of(&app, "main");
    let zoom_after = |action: &str| {
        let body = json!({ "action": action });
        ok(send(&window, APP_URL, "window", body))["zoom"].clone()
    };
    assert_eq!(zoom_after("zoom-in"), 1.1);
    assert_eq!(zoom_after("zoom-in"), 1.2);
    assert_eq!(zoom_after("zoom-out"), 1.1);
    assert_eq!(zoom_after("state"), 1.1);
    assert_eq!(zoom_after("zoom-reset"), 1.0);
    assert_eq!(zoom_after("minimize"), 1.0);
    assert_eq!(zoom_after("close"), 1.0);
}

#[test]
fn neg_an_unknown_window_action_is_refused() {
    for action in ["quit-now", "restart-host", "State", ""] {
        let answer = main_asks("window", json!({ "action": action }));
        assert!(answer.is_err(), "{action:?}");
    }
}

/// How often the link was told to send its state while `actions` ran on the window `main`.
fn told_by(actions: &[&str]) -> usize {
    let link = Arc::new(Echo::default());
    let shared: Arc<dyn HostLink> = link.clone();
    let app = app_with(Shell::new(shared, Arc::new(Recorded::default()), false));
    let window = window_of(&app, "main");
    for action in actions {
        let body = json!({ "action": action });
        ok(send(&window, APP_URL, "window", body));
    }
    link.told.load(Ordering::SeqCst)
}

#[test]
fn pos_each_state_call_tells_the_link_once() {
    assert_eq!(told_by(&["state", "state"]), 2);
}

#[test]
fn neg_the_other_actions_do_not_tell_the_link() {
    let actions = ["minimize", "zoom-in", "zoom-out", "zoom-reset", "close"];
    assert_eq!(told_by(&actions), 0);
}

#[test]
fn pos_a_page_event_reaches_the_main_window_once_the_app_is_up() {
    let app = app_with(shell_over(Arc::default()));
    let window = window_of(&app, "main");
    let (tx, rx) = mpsc::channel();
    window.listen("host_event", move |event| {
        let _ = tx.send(event.payload().to_owned());
    });
    let handle = Arc::new(OnceLock::new());
    let to_page = page_of(Arc::clone(&handle));
    let event = PageEvent {
        ev: "agents".to_owned(),
        seq: 7,
        data: json!({}),
    };
    // Before the app is up there is no page to tell.
    to_page(event.clone());
    let _ = handle.set(app.handle().clone());
    to_page(event);
    let got: Vec<Value> = rx
        .try_iter()
        .map(|payload| ok(serde_json::from_str(&payload)))
        .collect();
    assert_eq!(got, [json!({ "ev": "agents", "seq": 7, "data": {} })]);
}

#[test]
fn pos_the_three_themes_are_taken() {
    for theme in ["system", "light", "dark"] {
        let answer = main_asks("theme", json!({ "theme": theme }));
        assert_eq!(answer, Ok(Value::Null), "{theme}");
    }
}

#[test]
fn neg_another_theme_is_refused() {
    for theme in ["sepia", "Dark", ""] {
        assert!(main_asks("theme", json!({ "theme": theme })).is_err());
    }
}

fn open(url: &str, opener: &Arc<Recorded>) -> (Result<Value, String>, Vec<String>) {
    let app = app_with(shell_over(Arc::clone(opener)));
    let window = window_of(&app, "main");
    let answer = send(&window, APP_URL, "open_link", json!({ "url": url }));
    let links = opener.links.lock().map(|links| links.clone());
    (answer, links.unwrap_or_default())
}

#[test]
fn neg_a_refused_link_never_reaches_the_opener() {
    let long = format!("https://claude.ai/code/session_{}", "a".repeat(65));
    for url in [
        "http://claude.ai/code/session_aaaa",
        "https://claude.ai/code/session_aaaa?x=1",
        long.as_str(),
        "file:///etc/hosts",
        "calc.exe",
    ] {
        let (answer, links) = open(url, &Arc::default());
        assert_eq!(refusal(answer), json!({ "code": "invalid" }), "{url}");
        assert!(links.is_empty(), "{url}");
    }
}

#[test]
fn pos_a_session_link_reaches_the_opener_once() {
    let url = "https://claude.ai/code/session_aaaa";
    let (answer, links) = open(url, &Arc::default());
    assert_eq!(answer, Ok(Value::Null));
    assert_eq!(links, [url]);
}

#[test]
fn neg_an_opener_that_fails_is_unavailable() {
    let opener = Arc::new(Recorded {
        refuses: true,
        ..Recorded::default()
    });
    let (answer, links) = open("https://claude.ai/code/session_aaaa", &opener);
    assert_eq!(refusal(answer), json!({ "code": "unavailable" }));
    assert_eq!(links.len(), 1);
}

#[test]
fn pos_a_host_call_reaches_the_link_with_its_op_and_args() {
    let shell = Shell::new(
        Arc::new(Echo::default()),
        Arc::new(Recorded::default()),
        false,
    );
    let app = app_with(shell);
    let body = json!({ "op": "settings.set", "args": { "patch": {} } });
    let answer = send(&window_of(&app, "main"), APP_URL, "host_call", body.clone());
    assert_eq!(answer, Ok(body));
}

#[test]
fn neg_a_link_that_never_answers_is_a_timeout() {
    let (hold, wait) = mpsc::channel();
    let mut shell = Shell::new(
        Arc::new(Silent(Mutex::new(wait))),
        Arc::new(Recorded::default()),
        false,
    );
    shell.limit = Duration::from_millis(10);
    let app = app_with(shell);
    let body = json!({ "op": "ping", "args": {} });
    let answer = send(&window_of(&app, "main"), APP_URL, "host_call", body);
    assert_eq!(
        refusal(answer),
        json!({ "code": "unavailable", "reason": "timeout" })
    );
    // Lets the link's thread end.
    drop(hold);
}

#[test]
fn pos_the_shell_waits_thirty_seconds_for_the_host() {
    assert_eq!(shell_over(Arc::default()).limit, Duration::from_secs(30));
}
