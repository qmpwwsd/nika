//! What the page may ask of the host, and how much of it at once.

use std::sync::mpsc;
use std::time::Instant;

use nika_kernel::frame::MAX_FRAME_BYTES;
use nika_kernel::ops::OpName;
use serde_json::Map;

use super::*;

/// Every op with what the page gets for it: `None` is asked of the host.
const ROWS: [(&str, Option<&str>); 47] = [
    ("notices.seen", None),
    ("hello", Some("shell")),
    ("ping", None),
    ("status", None),
    ("shutdown", Some("shell")),
    ("agent.spawn", None),
    ("hook.deliver", Some("shell")),
    ("projects.list", None),
    ("projects.add", Some("picker")),
    ("projects.remove", None),
    ("projects.settings.get", None),
    ("projects.settings.set", None),
    ("settings.get", None),
    ("settings.set", None),
    ("models.list", None),
    ("modes.list", None),
    ("templates.list", None),
    ("kinds.list", None),
    ("kinds.save", None),
    ("snapshot.get", None),
    ("subscribe", None),
    ("unsubscribe", None),
    ("commands.list", None),
    ("history.page", None),
    ("subagent.page", None),
    ("image.get", None),
    ("report.get", None),
    ("plugins.list", None),
    ("plugins.info", None),
    ("skills.list", None),
    ("skills.info", None),
    ("item.set", None),
    ("skills.preview", None),
    ("skills.apply", None),
    ("hidden.list", None),
    ("session.remove", None),
    ("session.unhide", None),
    ("session.keys", None),
    ("session.input", None),
    ("session.stop", None),
    ("session.end", None),
    ("group.remove", None),
    ("group.unhide", None),
    ("usage.summary", None),
    ("session.view", Some("stream")),
    ("session.resize", Some("stream")),
    ("session.attach", Some("stream")),
];

/// A link that records each call. While `gate` is held a call does not return.
#[derive(Default)]
pub(super) struct Recorder {
    pub(super) calls: Mutex<Vec<(String, Value)>>,
    pub(super) gate: Mutex<()>,
}

impl Recorder {
    pub(super) fn calls(&self) -> Vec<(String, Value)> {
        self.calls.lock().map_or_default(|calls| calls.clone())
    }
}

impl HostLink for Recorder {
    fn call(&self, op: &str, args: Value) -> Result<Value, ErrorBody> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push((op.to_owned(), args));
        }
        let _open = self.gate.lock();
        Ok(json!({ "from": "host" }))
    }

    fn state(&self) -> LinkState {
        LinkState::Online
    }

    fn restart_host(&self) -> Result<(), ErrorBody> {
        Ok(())
    }

    fn tell(&self) {}
}

fn shell_of(link: &Arc<Recorder>) -> Shell {
    let shared: Arc<dyn HostLink> = link.clone();
    Shell::new(
        shared,
        Arc::new(Recorded::default()),
        Arc::new(NoDialog),
        false,
    )
}

/// A window `main` over a link that records, with `limit` for each answer.
struct Page {
    _app: App<MockRuntime>,
    window: WebviewWindow<MockRuntime>,
    link: Arc<Recorder>,
}

impl Page {
    fn within(limit: Duration) -> Self {
        let link = Arc::new(Recorder::default());
        let mut shell = shell_of(&link);
        shell.limit = limit;
        let app = app_with(shell);
        let window = window_of(&app, "main");
        Self {
            _app: app,
            window,
            link,
        }
    }

    fn new() -> Self {
        Self::within(HOST_LIMIT)
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, String> {
        let body = Value::Object(Map::from_iter([
            ("op".to_owned(), Value::from(op)),
            ("args".to_owned(), args),
        ]));
        send(&self.window, APP_URL, "host_call", body)
    }
}

#[test]
fn pos_every_op_has_the_row_of_the_table() {
    for (name, never) in ROWS {
        let op = OpName::parse(name);
        let row = op.map(|op| match page_may(op) {
            PageMay::Ask => None,
            PageMay::Never(reason) => Some(reason),
        });
        assert_eq!(row, Some(never), "{name}");
    }
}

#[test]
fn neg_the_page_cannot_add_a_project_by_path() {
    let page = Page::new();
    let answer = page.call("projects.add", json!({ "path": "/x" }));
    assert_eq!(
        refusal(answer),
        json!({ "code": "forbidden", "reason": "picker" })
    );
    assert_eq!(page.link.calls(), []);
}

fn assert_never(ops: &[&str], reason: &str) {
    let page = Page::new();
    for op in ops {
        let answer = page.call(op, json!({}));
        assert_eq!(
            refusal(answer),
            json!({ "code": "forbidden", "reason": reason }),
            "{op}"
        );
    }
    assert_eq!(page.link.calls(), []);
}

#[test]
fn neg_the_page_cannot_say_hello_shut_down_or_deliver_a_hook() {
    assert_never(&["hello", "shutdown", "hook.deliver"], "shell");
}

#[test]
fn neg_the_page_cannot_take_the_call_connection() {
    assert_never(
        &["session.view", "session.attach", "session.resize"],
        "stream",
    );
}

#[test]
fn pos_an_ordinary_op_goes_through_unchanged() {
    let page = Page::new();
    let answer = page.call("settings.get", json!({}));
    assert_eq!(answer, Ok(json!({ "from": "host" })));
    assert_eq!(page.link.calls(), [("settings.get".to_owned(), json!({}))]);
}

#[test]
fn neg_an_unknown_op_is_unsupported() {
    let page = Page::new();
    for op in ["session.send", "Ping", "", "projects.add "] {
        let answer = page.call(op, json!({}));
        assert_eq!(refusal(answer), json!({ "code": "unsupported" }), "{op:?}");
    }
    assert_eq!(page.link.calls(), []);
}

/// Args whose request is `over` bytes longer than a frame may be, with the longest id.
fn args_of_a_frame(over: usize) -> Value {
    let request =
        |text: String| nika_kernel::proto::Request::new(u32::MAX, "status", json!({ "t": text }));
    let bare = serde_json::to_vec(&request(String::new())).map_or(0, |bytes| bytes.len());
    let text = "x".repeat(MAX_FRAME_BYTES as usize - bare + over);
    json!({ "t": text })
}

#[test]
fn neg_args_that_are_no_object_or_too_big_are_invalid() {
    let page = Page::new();
    for args in [json!(null), json!([]), json!("{}"), json!(7)] {
        let answer = page.call("status", args.clone());
        assert_eq!(refusal(answer), json!({ "code": "invalid" }), "{args}");
    }
    let answer = page.call("status", args_of_a_frame(1));
    assert_eq!(refusal(answer), json!({ "code": "invalid" }));
    assert_eq!(page.link.calls(), []);
    // The largest request that fits is asked.
    assert!(page.call("status", args_of_a_frame(0)).is_ok());
    assert_eq!(page.link.calls().len(), 1);
}

const BUSY: &str = r#"{"code":"unavailable","reason":"busy"}"#;

/// Waits until a call is no longer refused as busy.
fn served_again(page: &Page) -> Result<Value, String> {
    let since = Instant::now();
    loop {
        let answer = page.call("ping", json!({}));
        let busy = answer.as_ref().is_err_and(|error| error == BUSY);
        if !busy || since.elapsed() > Duration::from_secs(10) {
            return answer;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn neg_sixteen_calls_that_timed_out_still_count_until_their_threads_end() {
    let page = Page::within(Duration::from_millis(100));
    let link = Arc::clone(&page.link);
    let (release, held) = mpsc::channel::<()>();
    let (holding, is_held) = mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _gate = link.gate.lock();
        let _ = holding.send(());
        let _ = held.recv();
    });
    ok(is_held.recv());
    let timeout = json!({ "code": "unavailable", "reason": "timeout" });
    for call in 0..16 {
        assert_eq!(
            refusal(page.call("ping", json!({}))),
            timeout,
            "call {call}"
        );
    }
    let busy = json!({ "code": "unavailable", "reason": "busy" });
    assert_eq!(refusal(page.call("ping", json!({}))), busy);
    // Args over the limit are refused before a slot or a thread is asked for.
    let invalid = json!({ "code": "invalid" });
    assert_eq!(refusal(page.call("status", args_of_a_frame(1))), invalid);
    drop(release);
    ok(holder.join().map_err(|_| "the holder ends"));
    assert_eq!(served_again(&page), Ok(json!({ "from": "host" })));
    assert_eq!(page.link.calls().len(), 17);
}
