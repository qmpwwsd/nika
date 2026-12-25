//! The commands the page may call, and nothing else.

#[cfg(any(not(feature = "test-fakes"), test))]
use std::sync::OnceLock;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ops::OpName;
use nika_kernel::proto::PROTO_REASON;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[cfg(any(not(feature = "test-fakes"), test))]
use tauri::{Emitter, EventTarget};
use tauri::{Manager, Runtime, State, Theme, WebviewWindow};

use crate::life::{self, Desk};
#[cfg(any(not(feature = "test-fakes"), test))]
use crate::link::PageEvent;
use crate::link::{HostLink, LinkState};
use crate::nav;
#[cfg(any(not(feature = "test-fakes"), test))]
use crate::notify::Alerts;
use crate::pick::{self, FolderDialog};
use crate::policy::{self, CALLS_AT_ONCE, Slots};
#[cfg(any(not(feature = "test-fakes"), test))]
use crate::window::MAIN;
use crate::window::next_zoom;

/// How long `host_call` waits for the host. A call that never ends would block the page's later
/// saves.
pub(crate) const HOST_LIMIT: Duration = Duration::from_secs(30);

/// The page's word for an answer that did not come in time.
pub(crate) const TIMEOUT_REASON: &str = "timeout";

/// Opens a link outside the app.
pub(crate) trait Opener: Send + Sync {
    /// Hands `url` to the system's browser.
    fn open(&self, url: &str) -> std::io::Result<()>;
}

/// The system's browser. Only `run` names it, so no test opens a browser.
pub(crate) struct SystemOpener;

impl Opener for SystemOpener {
    fn open(&self, url: &str) -> std::io::Result<()> {
        nika_platform::shell_open::open_https(url)
    }
}

/// What the commands work with.
pub(crate) struct Shell {
    pub(crate) link: Arc<dyn HostLink>,
    pub(crate) opener: Arc<dyn Opener>,
    pub(crate) dialog: Arc<dyn FolderDialog>,
    pub(crate) fake: bool,
    pub(crate) limit: Duration,
    calls: Slots,
    dialogs: Slots,
    zoom: Mutex<f64>,
    pub(crate) desk: Desk,
    /// One question to the user at a time.
    pub(crate) questions: Slots,
    /// The desktop notifications; none in the fake window.
    #[cfg(any(not(feature = "test-fakes"), test))]
    pub(crate) alerts: Option<Alerts>,
}

impl Shell {
    pub(crate) fn new(
        link: Arc<dyn HostLink>,
        opener: Arc<dyn Opener>,
        dialog: Arc<dyn FolderDialog>,
        fake: bool,
    ) -> Self {
        Self {
            link,
            opener,
            dialog,
            fake,
            limit: HOST_LIMIT,
            calls: Slots::new(CALLS_AT_ONCE),
            // One folder dialog at a time.
            dialogs: Slots::new(1),
            zoom: Mutex::new(1.0),
            desk: Desk::default(),
            questions: Slots::new(1),
            #[cfg(any(not(feature = "test-fakes"), test))]
            alerts: None,
        }
    }

    /// Gives the shell what tells the user on the desktop.
    #[cfg(any(not(feature = "test-fakes"), test))]
    pub(crate) fn with_alerts(mut self, alerts: Alerts) -> Self {
        self.alerts = Some(alerts);
        self
    }

    /// Gives the shell the dialog, the login entry, the exit and the folders.
    #[cfg(any(not(feature = "test-fakes"), test))]
    pub(crate) fn with_desk(mut self, desk: Desk) -> Self {
        self.desk = desk;
        self
    }
}

/// Registers the shell's state and the page's commands.
pub(crate) fn with_commands<R: Runtime>(
    builder: tauri::Builder<R>,
    shell: Shell,
) -> tauri::Builder<R> {
    builder
        .manage(shell)
        .invoke_handler(tauri::generate_handler![
            host_call,
            open_link,
            window,
            theme,
            pick_folder
        ])
}

/// An error body with no detail.
pub(crate) fn refusal(code: ErrorCode, reason: Option<&str>) -> ErrorBody {
    ErrorBody {
        code,
        reason: reason.map(str::to_owned),
        detail: None,
    }
}

fn internal<E>(_cause: E) -> ErrorBody {
    refusal(ErrorCode::Internal, None)
}

/// Runs `work` off the window's thread and waits at most `limit` for its answer. Work that does
/// not end keeps its thread.
async fn bounded(
    limit: Duration,
    work: impl FnOnce() -> Result<Value, ErrorBody> + Send + 'static,
) -> Result<Value, ErrorBody> {
    let waited = tauri::async_runtime::spawn_blocking(move || {
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .spawn(move || tx.send(work()))
            .map_err(internal)?;
        match rx.recv_timeout(limit) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => {
                Err(refusal(ErrorCode::Unavailable, Some(TIMEOUT_REASON)))
            }
            Err(error @ RecvTimeoutError::Disconnected) => Err(internal(error)),
        }
    });
    waited.await.map_err(internal)?
}

/// Asks the host, when a place for one more call is free.
async fn ask(shell: &Shell, op: String, args: Value) -> Result<Value, ErrorBody> {
    let slot = shell
        .calls
        .claim()
        .ok_or_else(|| refusal(ErrorCode::Unavailable, Some("busy")))?;
    let link = Arc::clone(&shell.link);
    bounded(shell.limit, move || {
        // Held until the work ends, not until the page stops waiting.
        let _slot = slot;
        link.call(&op, args)
    })
    .await
}

#[tauri::command(async)]
async fn host_call(shell: State<'_, Shell>, op: String, args: Value) -> Result<Value, ErrorBody> {
    // Before a thread is started for it.
    let args = policy::checked(&op, args)?;
    #[cfg(any(not(feature = "test-fakes"), test))]
    let settings = matches!(
        OpName::parse(&op),
        Some(OpName::SettingsGet | OpName::SettingsSet)
    );
    let answer = ask(&shell, op, args).await?;
    #[cfg(any(not(feature = "test-fakes"), test))]
    if settings && let Some(alerts) = &shell.alerts {
        alerts.settings(&answer);
    }
    Ok(answer)
}

#[tauri::command(async)]
async fn open_link(shell: State<'_, Shell>, url: String) -> Result<(), ErrorBody> {
    let link = nav::claude_session(&url).ok_or_else(|| refusal(ErrorCode::Invalid, None))?;
    shell
        .opener
        .open(link)
        .map_err(|_| refusal(ErrorCode::Unavailable, None))
}

/// What the page may ask of its window.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum WindowAction {
    State,
    Minimize,
    Close,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Quit,
    QuitAndEnd,
    RestartHost,
    LoginItemOn,
    LoginItemOff,
}

/// What the page is told about its shell.
#[derive(Serialize)]
pub(crate) struct ShellState {
    version: &'static str,
    fake: bool,
    login_item: Option<bool>,
    /// The login entry is there to be asked, and it could not be read.
    login_error: bool,
    zoom: f64,
    config_dir: Option<String>,
    state_dir: Option<String>,
}

/// Sends an event to the page of the window `main`, once `app` is set. It does not wait for the
/// page, so the link may call it under its lock. With Tauri's `tracing` feature the send would
/// wait for the main thread and could deadlock there: the feature stays off.
#[cfg(any(not(feature = "test-fakes"), test))]
pub(crate) fn page_of<R: Runtime>(
    app: Arc<OnceLock<tauri::AppHandle<R>>>,
) -> Arc<dyn Fn(PageEvent) + Send + Sync> {
    Arc::new(move |event| {
        if let Some(app) = app.get() {
            // A page that is gone is told nothing.
            let _ = app.emit_to(EventTarget::webview_window(MAIN), "host_event", event);
        }
    })
}

/// Runs a question to the user on a thread that may wait: never the main one.
async fn asked<R: Runtime>(
    webview: &WebviewWindow<R>,
    question: fn(&Shell) -> Result<(), ErrorBody>,
) -> Result<(), ErrorBody> {
    let app = webview.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || question(&app.state::<Shell>()))
        .await
        .map_err(internal)?
}

/// What `action` does to the window; the zoom after it.
fn arrange<R: Runtime>(
    webview: &WebviewWindow<R>,
    shell: &Shell,
    action: WindowAction,
) -> Result<f64, ErrorBody> {
    let mut zoom = shell.zoom.lock().unwrap_or_else(PoisonError::into_inner);
    let next = next_zoom(*zoom, action);
    match action {
        WindowAction::Minimize => webview.minimize().map_err(internal)?,
        WindowAction::Close => webview.close().map_err(internal)?,
        WindowAction::ZoomIn | WindowAction::ZoomOut | WindowAction::ZoomReset => {
            webview.set_zoom(next).map_err(internal)?;
        }
        _ => {}
    }
    *zoom = next;
    Ok(next)
}

// Off the main thread, so that what it tells the page is queued behind what the link has sent: a
// send from the main thread is run at once. What it asks of the window is only posted to the main
// thread, so nothing waits for that thread while the zoom is locked.
#[tauri::command(async)]
async fn window<R: Runtime>(
    webview: WebviewWindow<R>,
    shell: State<'_, Shell>,
    action: WindowAction,
) -> Result<ShellState, ErrorBody> {
    let zoom = arrange(&webview, &shell, action)?;
    match action {
        WindowAction::Quit => (shell.desk.quit)(),
        WindowAction::QuitAndEnd => asked(&webview, life::end_then_quit).await?,
        WindowAction::RestartHost => asked(&webview, life::ask_restart).await?,
        WindowAction::LoginItemOn => shell.desk.login.set(true)?,
        WindowAction::LoginItemOff => shell.desk.login.set(false)?,
        // The page stays "connecting" until it hears the link, and it may listen late.
        WindowAction::State => shell.link.tell(),
        _ => {}
    }
    let (login_item, login_error) = match shell.desk.login.enabled() {
        Ok(on) => (on, false),
        Err(_) => (None, true),
    };
    Ok(ShellState {
        version: env!("CARGO_PKG_VERSION"),
        fake: shell.fake,
        login_item,
        login_error,
        zoom,
        config_dir: shell.desk.config_dir.clone(),
        state_dir: shell.desk.state_dir.clone(),
    })
}

/// The theme the page chose.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PageTheme {
    System,
    Light,
    Dark,
}

#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "a command takes its arguments by value"
)]
fn theme<R: Runtime>(webview: WebviewWindow<R>, theme: PageTheme) -> Result<(), ErrorBody> {
    let theme = match theme {
        PageTheme::System => None,
        PageTheme::Light => Some(Theme::Light),
        PageTheme::Dark => Some(Theme::Dark),
    };
    webview.set_theme(theme).map_err(internal)
}

/// Refuses as a call would when the host cannot be asked, so that no dialog opens in vain.
fn online(link: &dyn HostLink) -> Result<(), ErrorBody> {
    match link.state() {
        LinkState::Online => Ok(()),
        LinkState::Offline { reason } => Err(refusal(ErrorCode::Unavailable, Some(reason))),
        LinkState::Connecting => Err(refusal(ErrorCode::Unavailable, Some("connecting"))),
        LinkState::Mismatch { .. } => Err(refusal(ErrorCode::Unsupported, Some(PROTO_REASON))),
    }
}

/// Lets the user pick a project folder and adds it: the answer of `projects.add`, or null when
/// nothing was chosen. The path never comes from the page; the page gets the host's row of the
/// project, with the folder as it is shown.
#[tauri::command(async)]
async fn pick_folder(shell: State<'_, Shell>) -> Result<Option<Value>, ErrorBody> {
    online(&*shell.link)?;
    let open = shell
        .dialogs
        .claim()
        .ok_or_else(|| refusal(ErrorCode::Conflict, Some("dialog-open")))?;
    let dialog = Arc::clone(&shell.dialog);
    // On a thread of its own: it waits for the user, with no limit, no lock and no call slot.
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let picked = dialog.pick();
        drop(open);
        picked.map(|path| pick::project_path(&path))
    })
    .await
    .map_err(internal)?;
    let Some(path) = picked.transpose()? else {
        return Ok(None);
    };
    let op = OpName::ProjectsAdd.as_str().to_owned();
    ask(&shell, op, json!({ "path": path })).await.map(Some)
}

#[cfg(test)]
mod tests;
