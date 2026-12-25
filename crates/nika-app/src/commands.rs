//! The commands the page may call, and nothing else.

#[cfg(any(not(feature = "test-fakes"), test))]
use std::sync::OnceLock;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use nika_kernel::error::{ErrorBody, ErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(any(not(feature = "test-fakes"), test))]
use tauri::{Emitter, EventTarget};
use tauri::{Runtime, State, Theme, WebviewWindow};

use crate::link::HostLink;
#[cfg(any(not(feature = "test-fakes"), test))]
use crate::link::PageEvent;
use crate::nav;
#[cfg(any(not(feature = "test-fakes"), test))]
use crate::window::MAIN;
use crate::window::next_zoom;

/// How long `host_call` waits for the host. A call that never ends would block the page's later
/// saves.
pub(crate) const HOST_LIMIT: Duration = Duration::from_secs(30);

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
    pub(crate) fake: bool,
    pub(crate) limit: Duration,
    zoom: Mutex<f64>,
}

impl Shell {
    pub(crate) fn new(link: Arc<dyn HostLink>, opener: Arc<dyn Opener>, fake: bool) -> Self {
        Self {
            link,
            opener,
            fake,
            limit: HOST_LIMIT,
            zoom: Mutex::new(1.0),
        }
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
            Err(RecvTimeoutError::Timeout) => Err(refusal(ErrorCode::Unavailable, Some("timeout"))),
            Err(error @ RecvTimeoutError::Disconnected) => Err(internal(error)),
        }
    });
    waited.await.map_err(internal)?
}

#[tauri::command(async)]
async fn host_call(shell: State<'_, Shell>, op: String, args: Value) -> Result<Value, ErrorBody> {
    let link = Arc::clone(&shell.link);
    bounded(shell.limit, move || link.call(&op, args)).await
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
}

/// What the page is told about its shell.
#[derive(Serialize)]
pub(crate) struct ShellState {
    version: &'static str,
    fake: bool,
    login_item: Option<bool>,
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

// Off the main thread, so that what it tells the page is queued behind what the link has sent: a
// send from the main thread is run at once. What it asks of the window is only posted to the main
// thread, so nothing waits for that thread while the zoom is locked.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "a command takes its arguments by value"
)]
fn window<R: Runtime>(
    webview: WebviewWindow<R>,
    shell: State<'_, Shell>,
    action: WindowAction,
) -> Result<ShellState, ErrorBody> {
    let zoom = {
        let mut zoom = shell.zoom.lock().unwrap_or_else(PoisonError::into_inner);
        let next = next_zoom(*zoom, action);
        match action {
            WindowAction::State => {}
            WindowAction::Minimize => webview.minimize().map_err(internal)?,
            WindowAction::Close => webview.close().map_err(internal)?,
            WindowAction::ZoomIn | WindowAction::ZoomOut | WindowAction::ZoomReset => {
                webview.set_zoom(next).map_err(internal)?;
            }
        }
        *zoom = next;
        next
    };
    // The page stays "connecting" until it hears the link, and it may listen late.
    if matches!(action, WindowAction::State) {
        shell.link.tell();
    }
    Ok(ShellState {
        version: env!("CARGO_PKG_VERSION"),
        fake: shell.fake,
        login_item: None,
        zoom,
        config_dir: None,
        state_dir: None,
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

/// The folder dialog comes with the host; until then there is nothing to pick a folder for.
#[tauri::command]
fn pick_folder() -> Result<(), ErrorBody> {
    Err(refusal(ErrorCode::Unavailable, Some("no-host")))
}

#[cfg(test)]
mod tests;
