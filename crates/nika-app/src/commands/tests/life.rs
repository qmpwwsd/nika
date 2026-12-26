//! The window actions that quit, restart and set the login entry.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use tauri::Manager;

use super::*;
use crate::life::Desk;
use crate::life::doubles::{FakeAsk, FakeHost, FakeLogin, row};

struct Rig {
    host: Arc<FakeHost>,
    ask: Arc<FakeAsk>,
    quits: Arc<AtomicUsize>,
    app: App<MockRuntime>,
}

fn rig(host: FakeHost, ask: FakeAsk, login: FakeLogin) -> Rig {
    let host = Arc::new(host);
    let ask = Arc::new(ask);
    let quits = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&quits);
    let desk = Desk {
        ask: ask.clone(),
        login: Arc::new(login),
        quit: Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
        config_dir: Some("~/config".to_owned()),
        state_dir: Some("~/state".to_owned()),
    };
    let opener = Arc::new(Recorded::default());
    let shell = Shell::new(host.clone(), opener, Arc::new(NoDialog), false).with_desk(desk);
    Rig {
        host,
        ask,
        quits,
        app: app_with(shell),
    }
}

impl Rig {
    fn window(&self, action: &str) -> Result<Value, Value> {
        let window = self
            .app
            .get_webview_window("main")
            .unwrap_or_else(|| window_of(&self.app, "main"));
        let body = json!({ "action": action });
        send(&window, APP_URL, "window", body).map_err(|error| ok(serde_json::from_str(&error)))
    }
}

fn mismatch() -> FakeHost {
    FakeHost::in_state(LinkState::Mismatch { agents: 3 })
}

#[test]
fn neg_a_question_never_runs_on_the_main_thread() {
    let rig = rig(mismatch(), FakeAsk::saying(false), FakeLogin::default());
    assert!(rig.window("restart-host").is_ok());
    let threads = ok(rig.ask.threads.lock()).clone();
    assert_eq!(threads.len(), 1);
    assert_ne!(threads[0], thread::current().id());
}

#[test]
fn pos_restart_asks_once_and_names_the_count() {
    let rig = rig(mismatch(), FakeAsk::saying(true), FakeLogin::default());
    assert!(rig.window("restart-host").is_ok());
    assert_eq!(
        rig.ask.asked(),
        [(
            "Restart nika's host?".to_owned(),
            "This ends 3 agents.".to_owned(),
            "Restart and end agents".to_owned()
        )]
    );
    assert_eq!(rig.host.restarts(), 1);
}

#[test]
fn neg_not_now_restarts_nothing() {
    let rig = rig(mismatch(), FakeAsk::saying(false), FakeLogin::default());
    assert!(rig.window("restart-host").is_ok());
    assert_eq!(rig.host.restarts(), 0);
    assert_eq!(rig.host.ops().len(), 0);
    assert_eq!(rig.host.state(), LinkState::Mismatch { agents: 3 });
}

#[test]
fn neg_restart_without_a_mismatch_is_refused() {
    let host = FakeHost::online(Vec::new());
    let rig = rig(host, FakeAsk::saying(true), FakeLogin::default());
    let refused = rig.window("restart-host").err().unwrap_or_default();
    assert_eq!(refused["code"], "conflict");
    assert_eq!(rig.ask.asked().len(), 0);
    assert_eq!(rig.host.restarts(), 0);
}

#[test]
fn neg_the_page_cannot_end_agents_without_the_question() {
    let host = FakeHost::online(vec![row("reviewer", "working")]);
    let rig = rig(host, FakeAsk::saying(false), FakeLogin::default());
    assert!(rig.window("quit-and-end").is_ok());
    assert_eq!(rig.ask.asked().len(), 1);
    assert!(!rig.host.ops().contains(&"shutdown".to_owned()));
    assert_eq!(rig.quits.load(Ordering::SeqCst), 0);
}

#[test]
fn pos_quit_ends_the_app_and_leaves_the_host_alone() {
    let host = FakeHost::online(vec![row("reviewer", "working")]);
    let rig = rig(host, FakeAsk::saying(false), FakeLogin::default());
    assert!(rig.window("quit").is_ok());
    assert_eq!(rig.quits.load(Ordering::SeqCst), 1);
    assert_eq!((rig.ask.asked().len(), rig.host.ops().len()), (0, 0));
}

#[test]
fn neg_a_second_question_is_a_conflict() {
    let rig = rig(mismatch(), FakeAsk::saying(true), FakeLogin::default());
    let shell = rig.app.state::<Shell>();
    let open = shell.questions.claim();
    assert!(open.is_some());
    for action in ["restart-host", "quit-and-end"] {
        let refused = rig.window(action).err().unwrap_or_default();
        assert_eq!(refused["code"], "conflict", "{action}");
    }
    assert_eq!(rig.ask.asked().len(), 0);
}

#[test]
fn pos_the_state_holds_the_login_entry_and_the_folders() {
    let rig = rig(
        FakeHost::online(Vec::new()),
        FakeAsk::default(),
        FakeLogin::default(),
    );
    let state = ok_state(rig.window("state"));
    assert_eq!(state["login_item"], false);
    assert_eq!(state["login_error"], false);
    assert_eq!(state["config_dir"], "~/config");
    assert_eq!(state["state_dir"], "~/state");
    assert_eq!(ok_state(rig.window("login-item-on"))["login_item"], true);
    assert_eq!(ok_state(rig.window("login-item-off"))["login_item"], false);
}

#[test]
fn neg_a_refused_login_change_is_an_error() {
    let login = FakeLogin {
        refuses: true,
        ..FakeLogin::default()
    };
    let rig = rig(FakeHost::online(Vec::new()), FakeAsk::default(), login);
    assert!(rig.window("login-item-on").is_err());
    assert_eq!(ok_state(rig.window("state"))["login_item"], false);
}

#[test]
fn neg_a_login_entry_that_cannot_be_read_is_said_as_such() {
    let login = FakeLogin {
        unreadable: true,
        ..FakeLogin::default()
    };
    let rig = rig(FakeHost::online(Vec::new()), FakeAsk::default(), login);
    let state = ok_state(rig.window("state"));
    assert_eq!(state["login_item"], Value::Null);
    assert_eq!(state["login_error"], true);
}

fn ok_state(answer: Result<Value, Value>) -> Value {
    match answer {
        Ok(state) => state,
        Err(error) => unreachable!("the window answers: {error}"),
    }
}
