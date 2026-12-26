//! The folder picker: the shell alone turns its answer into `projects.add`.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;

use nika_platform::paths::real_path;
use nika_platform::testing::TempDir;

use super::*;
use crate::pick::FolderDialog;

/// A dialog that answers with `path`. With `hold`, it first says that it is open and waits.
#[derive(Default)]
struct Chooses {
    path: Option<PathBuf>,
    opened: AtomicUsize,
    hold: Option<(mpsc::SyncSender<()>, Mutex<mpsc::Receiver<()>>)>,
}

impl FolderDialog for Chooses {
    fn pick(&self) -> Option<PathBuf> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        if let Some((opened, close)) = &self.hold {
            let _ = opened.send(());
            if let Ok(close) = close.lock() {
                let _ = close.recv();
            }
        }
        self.path.clone()
    }
}

/// A link in a chosen state that records what it is asked.
struct Linked {
    state: LinkState,
    calls: Mutex<Vec<(String, Value)>>,
}

impl HostLink for Linked {
    fn call(&self, op: &str, args: Value) -> Result<Value, ErrorBody> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push((op.to_owned(), args));
        }
        Ok(json!({ "added": true }))
    }

    fn state(&self) -> LinkState {
        self.state.clone()
    }

    fn restart_host(&self) -> Result<(), ErrorBody> {
        Ok(())
    }

    fn tell(&self) {}
}

struct Page {
    _app: App<MockRuntime>,
    window: WebviewWindow<MockRuntime>,
    link: Arc<Linked>,
    dialog: Arc<Chooses>,
}

impl Page {
    fn of(state: LinkState, dialog: Chooses) -> Self {
        let link = Arc::new(Linked {
            state,
            calls: Mutex::default(),
        });
        let dialog = Arc::new(dialog);
        let shared: Arc<dyn HostLink> = link.clone();
        let picker: Arc<dyn FolderDialog> = dialog.clone();
        let app = app_with(Shell::new(
            shared,
            Arc::new(Recorded::default()),
            picker,
            false,
        ));
        let window = window_of(&app, "main");
        Self {
            _app: app,
            window,
            link,
            dialog,
        }
    }

    fn online(path: impl Into<PathBuf>) -> Self {
        Self::of(
            LinkState::Online,
            Chooses {
                path: Some(path.into()),
                ..Chooses::default()
            },
        )
    }

    fn pick(&self) -> Result<Value, String> {
        send(&self.window, APP_URL, "pick_folder", json!({}))
    }

    fn calls(&self) -> Vec<(String, Value)> {
        self.link.calls.lock().map_or_default(|calls| calls.clone())
    }

    fn opened(&self) -> usize {
        self.dialog.opened.load(Ordering::SeqCst)
    }
}

/// What the host is sent for the folder `dir`.
fn added(dir: &std::path::Path) -> Vec<(String, Value)> {
    let real = ok(real_path(dir));
    vec![("projects.add".to_owned(), json!({ "path": real }))]
}

#[test]
fn neg_pick_folder_offline_opens_no_dialog() {
    let offline = LinkState::Offline {
        reason: "not-running",
    };
    for (state, body) in [
        (
            offline,
            json!({ "code": "unavailable", "reason": "not-running" }),
        ),
        (
            LinkState::Connecting,
            json!({ "code": "unavailable", "reason": "connecting" }),
        ),
        (
            LinkState::Mismatch { agents: 2 },
            json!({ "code": "unsupported", "reason": "proto" }),
        ),
    ] {
        let page = Page::of(state, Chooses::default());
        assert_eq!(refusal(page.pick()), body);
        assert_eq!(page.opened(), 0);
        assert_eq!(page.calls(), []);
    }
}

#[test]
fn pos_a_picked_folder_is_added_by_the_shell() {
    let temp = ok(TempDir::new());
    let page = Page::online(temp.path());
    assert_eq!(page.pick(), Ok(json!({ "added": true })));
    assert_eq!(page.opened(), 1);
    assert_eq!(page.calls(), added(temp.path()));
}

#[test]
fn pos_a_strange_folder_name_arrives_whole() {
    let temp = ok(TempDir::new());
    let dir = temp.path().join("a b#ü");
    ok(fs::create_dir(&dir));
    let page = Page::online(&dir);
    assert!(page.pick().is_ok());
    let sent = page.calls();
    assert_eq!(sent, added(&dir));
    assert!(
        sent[0].1["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("a b#ü"))
    );
}

#[test]
fn pos_a_cancelled_pick_is_null() {
    let page = Page::of(LinkState::Online, Chooses::default());
    assert_eq!(page.pick(), Ok(Value::Null));
    assert_eq!(page.opened(), 1);
    assert_eq!(page.calls(), []);
    // The dialog is closed, so another may open.
    assert_eq!(page.pick(), Ok(Value::Null));
}

#[test]
fn neg_a_second_pick_while_one_is_open() {
    let (opened, is_open) = mpsc::sync_channel(2);
    let (close, closed) = mpsc::channel();
    let page = Page::of(
        LinkState::Online,
        Chooses {
            hold: Some((opened, Mutex::new(closed))),
            ..Chooses::default()
        },
    );
    std::thread::scope(|scope| {
        let window = page.window.clone();
        let first = scope.spawn(move || send(&window, APP_URL, "pick_folder", json!({})));
        ok(is_open.recv_timeout(Duration::from_secs(10)));
        assert_eq!(
            refusal(page.pick()),
            json!({ "code": "conflict", "reason": "dialog-open" })
        );
        assert_eq!(page.opened(), 1);
        // The dialog holds no call slot and no lock of the shell: a call is served meanwhile.
        let body = json!({ "op": "ping", "args": {} });
        assert!(send(&page.window, APP_URL, "host_call", body).is_ok());
        drop(close);
        let answered = first.join().map_err(|_| "the first pick ends");
        assert_eq!(ok(answered), Ok(Value::Null));
    });
}

#[test]
fn neg_a_file_or_a_gone_folder_is_refused() {
    let temp = ok(TempDir::new());
    let file = temp.path().join("file");
    ok(fs::write(&file, ""));
    let gone = temp.path().join("gone");
    for (path, code) in [
        (file, "invalid"),
        (gone, "not_found"),
        (PathBuf::from("relative"), "invalid"),
    ] {
        let page = Page::online(&path);
        assert_eq!(refusal(page.pick()), json!({ "code": code }));
        assert_eq!(page.calls(), []);
    }
}

#[cfg(unix)]
#[test]
fn neg_a_path_that_is_not_utf8_is_invalid() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;

    use crate::pick::text_of;

    let path = PathBuf::from(OsString::from_vec(vec![b'/', 0xff]));
    let refused = text_of(path).map_err(|body| body.code);
    assert_eq!(refused, Err(ErrorCode::Invalid));
    assert_eq!(text_of("/x".into()).ok().as_deref(), Some("/x"));
}

#[cfg(unix)]
#[test]
fn pos_a_link_to_a_folder_is_resolved() {
    use crate::pick::project_path;

    let temp = ok(TempDir::new());
    let dir = temp.path().join("real");
    ok(fs::create_dir(&dir));
    let link = temp.path().join("link");
    ok(std::os::unix::fs::symlink(&dir, &link));
    let resolved = project_path(&link).ok().map(PathBuf::from);
    assert_eq!(resolved, real_path(&dir).ok());
}

#[test]
fn neg_pick_folder_from_another_window_or_origin() {
    for (label, url) in [("other", APP_URL), ("main", "https://example.com")] {
        let temp = ok(TempDir::new());
        let dialog = Arc::new(Chooses {
            path: Some(temp.path().to_owned()),
            ..Chooses::default()
        });
        let picker: Arc<dyn FolderDialog> = dialog.clone();
        let app = app_with(Shell::new(
            Arc::new(Echo::default()),
            Arc::new(Recorded::default()),
            picker,
            false,
        ));
        let window = window_of(&app, label);
        let error = send(&window, url, "pick_folder", json!({})).err();
        assert!(error.unwrap_or_default().contains("not allowed"), "{label}");
        assert_eq!(dialog.opened.load(Ordering::SeqCst), 0, "{label}");
    }
}

#[test]
fn neg_the_page_has_no_command_of_the_dialog_plugin() {
    let shell = shell_over(Arc::default());
    let builder = mock_builder().plugin(tauri_plugin_dialog::init());
    let app = ok(with_commands(builder, shell).build(crate::context::<MockRuntime>()));
    let window = window_of(&app, "main");
    for cmd in [
        "plugin:dialog|open",
        "plugin:dialog|save",
        "plugin:dialog|message",
    ] {
        let body = json!({ "options": {}, "message": "x" });
        let error = send(&window, APP_URL, cmd, body).err().unwrap_or_default();
        assert!(error.contains("not allowed"), "{cmd}: {error}");
    }
}
