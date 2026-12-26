//! The real dialog, login entry and exit. Only `run` names them, so no test opens a dialog or
//! writes a login entry.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_platform::paths::{Paths, home_from_process_env};
use tauri::{AppHandle, Manager, WebviewWindow, WindowEvent, Wry};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_dialog::{DialogExt as _, MessageDialogButtons, MessageDialogKind};

use super::{
    Ask, Desk, Guarded, HIDDEN_FLAG, LOGIN_ENTRY, LoginItem, answered_yes, buttons, dialog_text,
    home_short, stays_hidden,
};
use crate::commands::{self, refusal};
use crate::link::PageEvent;
#[cfg(target_os = "macos")]
use crate::menu;
use crate::{tray, window};

/// The app, once it is set up.
type App = Arc<OnceLock<AppHandle>>;

struct SystemAsk(App);

/// The message of a dialog, as this system takes it. The title is taken as written.
fn message(text: &str) -> String {
    dialog_text(text, cfg!(target_os = "linux"))
}

impl Ask for SystemAsk {
    fn yes(&self, title: &str, text: &str, yes: &str) -> bool {
        let Some(app) = self.0.get() else {
            return false;
        };
        let (keep, destructive, cancel) = buttons(yes);
        let question = app
            .dialog()
            .message(message(text))
            .title(title)
            .kind(MessageDialogKind::Warning);
        // On macOS a question of the window is an `NSAlert`: Return is its first button, Escape
        // one named "Cancel", and `yes` has no key. Without a window macOS draws the question
        // itself and does not say what Escape answers.
        #[cfg(target_os = "macos")]
        let question = {
            let Some(window) = app.get_webview_window(window::MAIN) else {
                return false;
            };
            // It hangs on the window, so it is seen only with it.
            window::show(app);
            question.parent(&window)
        };
        // The first button is the default one; a dialog that is closed answers with the last.
        let result = question
            .buttons(MessageDialogButtons::YesNoCancelCustom(
                keep,
                destructive,
                cancel,
            ))
            .blocking_show_with_result();
        answered_yes(&result, yes)
    }

    /// Does not wait, so the main thread may call it.
    fn tell(&self, title: &str, text: &str) {
        if let Some(app) = self.0.get() {
            app.dialog()
                .message(message(text))
                .title(title)
                .kind(MessageDialogKind::Error)
                .show(|_| {});
        }
    }
}

/// The login entry of this user, through the autostart plugin.
struct SystemLogin(App);

impl LoginItem for SystemLogin {
    fn enabled(&self) -> Result<Option<bool>, ErrorBody> {
        let Some(app) = self.0.get() else {
            return Ok(None);
        };
        let on = app.autolaunch().is_enabled();
        on.map(Some)
            .map_err(|_| refusal(ErrorCode::Unavailable, Some("login-item")))
    }

    fn set(&self, on: bool) -> Result<(), ErrorBody> {
        let refused = || refusal(ErrorCode::Unavailable, Some("login-item"));
        let app = self.0.get().ok_or_else(refused)?;
        let entry = app.autolaunch();
        let done = if on { entry.enable() } else { entry.disable() };
        tray::system::post_refresh(app);
        done.map_err(|_| refused())
    }
}

/// What the link tells: the page, and the tray beside it. It waits for neither.
pub(crate) fn page(app: &App) -> Arc<dyn Fn(PageEvent) + Send + Sync> {
    let page = commands::page_of(Arc::clone(app));
    let app = Arc::clone(app);
    Arc::new(move |event| {
        if let Some(app) = app.get() {
            tray::system::observe(app, &event);
        }
        page(event);
    })
}

/// The autostart plugin, used from Rust only: the capability gives the page no command of it.
pub(crate) fn login_plugin() -> tauri::plugin::TauriPlugin<Wry> {
    tauri_plugin_autostart::Builder::new()
        .app_name(LOGIN_ENTRY)
        .arg(HIDDEN_FLAG)
        .build()
}

/// The app's menu, which only macOS has.
#[cfg(target_os = "macos")]
pub(crate) fn set_menu(app: &AppHandle) -> tauri::Result<()> {
    app.set_menu(menu::app_menu(app)?)?;
    Ok(())
}

/// The tray, the menus' events and what closing the window does. `hidden`: started by the login entry,
/// with the window not yet shown.
pub(crate) fn set_up(app: &AppHandle, window: &WebviewWindow, hidden: bool) {
    app.manage(tray::system::Tray::default());
    app.on_menu_event(|app, event| tray::system::on_menu(app, event.id().as_ref()));
    let focused = app.clone();
    // While the window has the focus no notification is shown.
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(focus) = event
            && let Some(shell) = focused.try_state::<commands::Shell>()
            && let Some(alerts) = &shell.alerts
        {
            alerts.focus(*focus);
        }
    });
    // The window may have got the focus before the listener was there.
    if let Some(shell) = app.try_state::<commands::Shell>()
        && let Some(alerts) = &shell.alerts
    {
        alerts.focus(window.is_focused().unwrap_or(false));
    }
    let tray = tray::system::build(app);
    window::close_to_tray(app, window, tray);
    if stays_hidden(hidden, tray) {
        window::leave_dock(app);
    } else if hidden {
        window::show(app);
    }
}

/// The program the login entry names, chosen as the autostart library chooses it.
fn login_program() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(image) = std::env::var_os("APPIMAGE") {
        return Some(PathBuf::from(image));
    }
    let own = std::env::current_exe().ok()?;
    if cfg!(target_os = "macos") {
        own.canonicalize().ok()
    } else {
        Some(own)
    }
}

/// The desktop of the app's own run.
pub(crate) fn desk(app: &App) -> Desk {
    let home = home_from_process_env().unwrap_or_default();
    let paths = Paths::from_process_env().ok();
    let shown = |path: &std::path::Path| home_short(path, &home);
    let quit = Arc::clone(app);
    Desk {
        ask: Arc::new(SystemAsk(Arc::clone(app))),
        login: Arc::new(Guarded {
            inner: Arc::new(SystemLogin(Arc::clone(app))),
            program: login_program(),
        }),
        quit: Arc::new(move || {
            if let Some(app) = quit.get() {
                app.exit(0);
            }
        }),
        config_dir: paths.as_ref().map(|paths| shown(&paths.config)),
        state_dir: paths.as_ref().map(|paths| shown(&paths.state)),
    }
}
