//! The one window of the app.

use tauri::webview::{Color, NewWindowResponse};
use tauri::{AppHandle, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::commands::WindowAction;
use crate::{guard, nav};

/// The label of the window the capability names.
pub(crate) const MAIN: &str = "main";

/// Builds the window. Closing it ends the app in this part.
pub(crate) fn build<R: Runtime>(app: &AppHandle<R>, fake: bool) -> tauri::Result<WebviewWindow<R>> {
    let page = WebviewUrl::App("index.html".into());
    let builder = WebviewWindowBuilder::new(app, MAIN, page)
        .title("nika")
        .inner_size(1100.0, 720.0)
        .min_inner_size(720.0, 480.0)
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

/// The zoom after `action`: steps of 0.1 from 0.5 to 3.0. Another action keeps it.
pub(crate) fn next_zoom(zoom: f64, action: WindowAction) -> f64 {
    // Counted in whole tenths, so steps do not drift.
    let tenths = (zoom * 10.0).round();
    let next = match action {
        WindowAction::ZoomIn => tenths + 1.0,
        WindowAction::ZoomOut => tenths - 1.0,
        WindowAction::ZoomReset => 10.0,
        WindowAction::State | WindowAction::Minimize | WindowAction::Close => tenths,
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
