//! The one window of the app.

#[cfg(not(feature = "test-fakes"))]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(feature = "test-fakes"))]
use std::sync::{Mutex, MutexGuard, PoisonError};
#[cfg(not(feature = "test-fakes"))]
use std::thread;

use tauri::webview::{Color, NewWindowResponse};
use tauri::{AppHandle, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
#[cfg(not(feature = "test-fakes"))]
use tauri::{Manager, WindowEvent};

use crate::commands::WindowAction;
#[cfg(not(feature = "test-fakes"))]
use crate::life::{self, CloseStep, OnClose};
use crate::{guard, nav};

/// The label of the window the capability names.
pub(crate) const MAIN: &str = "main";

/// Builds the window; `visible` is false for a start at login.
pub(crate) fn build<R: Runtime>(
    app: &AppHandle<R>,
    fake: bool,
    visible: bool,
) -> tauri::Result<WebviewWindow<R>> {
    let page = WebviewUrl::App("index.html".into());
    let builder = WebviewWindowBuilder::new(app, MAIN, page)
        .title("nika")
        .inner_size(1100.0, 720.0)
        .min_inner_size(720.0, 480.0)
        .visible(visible)
        .background_color(Color(0x0B, 0x0C, 0x0F, 0xFF))
        .on_navigation(nav::own_page)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        // The page has nothing to download; without this Windows would use its own default.
        .on_download(|_, _| false)
        .disable_drag_drop_handler()
        .devtools(false)
        // Read on Windows only.
        .additional_browser_args(guard::WEBVIEW2_ARGS)
        // The fake window keeps nothing on disk.
        .incognito(fake);
    #[cfg(feature = "test-fakes")]
    let builder = crate::fakes::watch_title(builder);
    builder.build()
}

/// The hide that waits for macOS to leave full screen.
#[cfg(not(feature = "test-fakes"))]
#[derive(Default)]
pub(crate) struct Hiding {
    pending: Mutex<Option<u64>>,
    tokens: AtomicU64,
}

#[cfg(not(feature = "test-fakes"))]
fn pending(hiding: &Hiding) -> MutexGuard<'_, Option<u64>> {
    hiding
        .pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// The window in front, also after it was hidden, and the Dock icon with it.
#[cfg(not(feature = "test-fakes"))]
pub(crate) fn show(app: &AppHandle) {
    if let Some(hiding) = app.try_state::<Hiding>() {
        *pending(&hiding) = None;
    }
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// No Dock icon while there is no window.
#[cfg(not(feature = "test-fakes"))]
pub(crate) fn leave_dock(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

#[cfg(not(feature = "test-fakes"))]
fn hide_now(app: &AppHandle, window: &WebviewWindow) {
    if let Some(hiding) = app.try_state::<Hiding>() {
        *pending(&hiding) = None;
    }
    let _ = window.hide();
    leave_dock(app);
}

#[cfg(not(feature = "test-fakes"))]
fn hide(app: &AppHandle, window: &WebviewWindow) {
    let full = cfg!(target_os = "macos") && window.is_fullscreen().unwrap_or(false);
    let hiding = app.state::<Hiding>();
    let waiting = pending(&hiding).is_some();
    match life::close_step(full, waiting) {
        CloseStep::Wait => return,
        CloseStep::Hide => {
            hide_now(app, window);
            return;
        }
        CloseStep::LeaveFullscreen => {}
    }
    let _ = window.set_fullscreen(false);
    let token = hiding.tokens.fetch_add(1, Ordering::SeqCst) + 1;
    *pending(&hiding) = Some(token);
    let (app, window) = (app.clone(), window.clone());
    let later = move || {
        thread::sleep(life::FULLSCREEN_EXIT_WAIT);
        let on_main = app.clone();
        let _ = app.run_on_main_thread(move || {
            let due = life::hide_due(*pending(&on_main.state::<Hiding>()), token);
            if due {
                hide_now(&on_main, &window);
            }
        });
    };
    // Without a thread the window stays, and nothing waits: it can be closed again.
    if thread::Builder::new().spawn(later).is_err() {
        *pending(&hiding) = None;
    }
}

/// What closing does: hide to the tray, or, with no tray, close and so quit.
#[cfg(not(feature = "test-fakes"))]
pub(crate) fn close_to_tray(app: &AppHandle, window: &WebviewWindow, tray: bool) {
    app.manage(Hiding::default());
    if life::on_close(tray) == OnClose::Quit {
        return;
    }
    let (app, hidden) = (app.clone(), window.clone());
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            hide(&app, &hidden);
        }
    });
}

/// The zoom after `action`: steps of 0.1 from 0.5 to 3.0. Another action keeps it.
pub(crate) fn next_zoom(zoom: f64, action: WindowAction) -> f64 {
    // Counted in whole tenths, so steps do not drift.
    let tenths = (zoom * 10.0).round();
    let next = match action {
        WindowAction::ZoomIn => tenths + 1.0,
        WindowAction::ZoomOut => tenths - 1.0,
        WindowAction::ZoomReset => 10.0,
        WindowAction::State
        | WindowAction::Minimize
        | WindowAction::Close
        | WindowAction::Quit
        | WindowAction::QuitAndEnd
        | WindowAction::RestartHost
        | WindowAction::LoginItemOn
        | WindowAction::LoginItemOff => tenths,
    };
    next.clamp(5.0, 30.0) / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::WindowAction;

    fn close_to(zoom: f64, wanted: f64) -> bool {
        (zoom - wanted).abs() < 1e-9
    }

    #[test]
    fn pos_zoom_steps_and_stops_at_the_ends() {
        assert!(close_to(next_zoom(1.0, WindowAction::ZoomIn), 1.1));
        assert!(close_to(next_zoom(1.0, WindowAction::ZoomOut), 0.9));
        assert!(close_to(next_zoom(3.0, WindowAction::ZoomIn), 3.0));
        assert!(close_to(next_zoom(0.5, WindowAction::ZoomOut), 0.5));
        assert!(close_to(next_zoom(2.3, WindowAction::ZoomReset), 1.0));
    }

    #[test]
    fn neg_other_actions_keep_the_zoom_and_steps_do_not_drift() {
        for action in [
            WindowAction::State,
            WindowAction::Minimize,
            WindowAction::Close,
        ] {
            assert!(close_to(next_zoom(1.7, action), 1.7));
        }
        let mut zoom = 0.5;
        for _ in 0..40 {
            zoom = next_zoom(zoom, WindowAction::ZoomIn);
        }
        assert!(close_to(zoom, 3.0), "{zoom}");
    }
}
