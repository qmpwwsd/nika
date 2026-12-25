//! What the app checks before it starts, and what a second start does.

use std::ffi::{OsStr, OsString};

#[cfg(any(not(feature = "test-fakes"), test))]
use tauri::{AppHandle, Manager as _, Runtime, WebviewWindow};

#[cfg(any(not(feature = "test-fakes"), test))]
use crate::window::MAIN;

/// The arguments of `WebView2`. wry drops its own defaults when an app gives arguments. These
/// repeat its `--disable-features` default and leave out
/// `--autoplay-policy=no-user-gesture-required`, which wry adds by itself: the page plays no
/// media. Look again when the pin of wry moves.
pub(crate) const WEBVIEW2_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/// The variable, or family of variables, through which `names` would load other code into the
/// app or its webview.
pub(crate) fn injected(mut names: impl Iterator<Item = OsString>) -> Option<&'static str> {
    names.find_map(|name| loader_variable(&name))
}

fn loader_variable(name: &OsStr) -> Option<&'static str> {
    let mut name = name.as_encoded_bytes().to_vec();
    // Windows reads these names without case.
    if cfg!(windows) {
        name.make_ascii_uppercase();
    }
    match name.as_slice() {
        b"LD_PRELOAD" => Some("LD_PRELOAD"),
        b"LD_LIBRARY_PATH" => Some("LD_LIBRARY_PATH"),
        b"LD_AUDIT" => Some("LD_AUDIT"),
        // WebKitGTK: folders it takes a program or a library from, and its debugging servers.
        // Whole names only: users set other `WEBKIT_*` ones for graphics faults.
        b"WEBKIT_EXEC_PATH" => Some("WEBKIT_EXEC_PATH"),
        b"WEBKIT_INJECTED_BUNDLE_PATH" => Some("WEBKIT_INJECTED_BUNDLE_PATH"),
        b"WEBKIT_INSPECTOR_SERVER" => Some("WEBKIT_INSPECTOR_SERVER"),
        b"WEBKIT_INSPECTOR_HTTP_SERVER" => Some("WEBKIT_INSPECTOR_HTTP_SERVER"),
        _ if name.starts_with(b"DYLD_") => Some("DYLD_*"),
        _ if name.starts_with(b"WEBVIEW2_") => Some("WEBVIEW2_*"),
        _ => None,
    }
}

/// What a second start does: the window that is open comes to the front. The arguments and the
/// folder of the second start are another process's words, so neither is used.
#[cfg(any(not(feature = "test-fakes"), test))]
pub(crate) fn second_launch<R: Runtime>(app: &AppHandle<R>, _argv: &[String], _cwd: &str) {
    if let Some(window) = app.get_webview_window(MAIN) {
        bring_forward(&window);
    }
}

/// What it takes to put a window in front of the user.
#[cfg(any(not(feature = "test-fakes"), test))]
trait Front {
    fn unminimize(&self);
    fn show(&self);
    fn focus(&self);
}

/// A window that cannot do one of these still does the others.
#[cfg(any(not(feature = "test-fakes"), test))]
impl<R: Runtime> Front for WebviewWindow<R> {
    fn unminimize(&self) {
        let _ = WebviewWindow::unminimize(self);
    }

    fn show(&self) {
        let _ = WebviewWindow::show(self);
    }

    fn focus(&self) {
        let _ = self.set_focus();
    }
}

#[cfg(any(not(feature = "test-fakes"), test))]
fn bring_forward(window: &impl Front) {
    window.unminimize();
    window.show();
    window.focus();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::ffi::OsString;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tauri::Listener as _;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    use super::*;

    fn found(name: &str) -> Option<&'static str> {
        injected([OsString::from(name)].into_iter())
    }

    #[test]
    fn neg_each_loader_variable_is_found() {
        for (name, wanted) in [
            ("DYLD_INSERT_LIBRARIES", "DYLD_*"),
            ("DYLD_FALLBACK_LIBRARY_PATH", "DYLD_*"),
            ("LD_PRELOAD", "LD_PRELOAD"),
            ("LD_LIBRARY_PATH", "LD_LIBRARY_PATH"),
            ("LD_AUDIT", "LD_AUDIT"),
            ("WEBVIEW2_USER_DATA_FOLDER", "WEBVIEW2_*"),
        ] {
            assert_eq!(found(name), Some(wanted), "{name}");
        }
        let among_others = ["PATH", "LD_PRELOAD"].map(OsString::from);
        assert_eq!(injected(among_others.into_iter()), Some("LD_PRELOAD"));
    }

    #[test]
    fn neg_each_webview_variable_of_linux_is_found_by_its_whole_name() {
        for name in [
            "WEBKIT_EXEC_PATH",
            "WEBKIT_INJECTED_BUNDLE_PATH",
            "WEBKIT_INSPECTOR_SERVER",
            "WEBKIT_INSPECTOR_HTTP_SERVER",
        ] {
            assert_eq!(found(name), Some(name), "{name}");
        }
    }

    /// Users set these for graphics faults, so there is no `WEBKIT_*` rule.
    #[test]
    fn pos_other_webkit_variables_pass() {
        for name in [
            "WEBKIT_DISABLE_DMABUF_RENDERER",
            "WEBKIT_DISABLE_COMPOSITING_MODE",
            "WEBKIT_EXEC_PATH_OLD",
        ] {
            assert_eq!(found(name), None, "{name}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn neg_a_variable_in_small_letters_is_found_on_windows() {
        assert_eq!(found("webview2_x"), Some("WEBVIEW2_*"));
        assert_eq!(found("Dyld_x"), Some("DYLD_*"));
    }

    #[cfg(not(windows))]
    #[test]
    fn pos_names_in_small_letters_are_other_variables() {
        assert_eq!(found("webview2_x"), None);
        assert_eq!(found("ld_preload"), None);
    }

    #[test]
    fn pos_ordinary_variables_pass() {
        let names = [
            "PATH",
            "HOME",
            "LD_LIBRARY_PATH_OLD",
            "MY_DYLD_X",
            "WEBVIEW",
        ];
        assert_eq!(injected(names.map(OsString::from).into_iter()), None);
    }

    #[derive(Default)]
    struct Recorder(RefCell<Vec<&'static str>>);

    impl Front for Recorder {
        fn unminimize(&self) {
            self.0.borrow_mut().push("unminimize");
        }
        fn show(&self) {
            self.0.borrow_mut().push("show");
        }
        fn focus(&self) {
            self.0.borrow_mut().push("focus");
        }
    }

    /// Tauri's mock window always says it is visible and its `show` does nothing, so the calls
    /// are counted here.
    #[test]
    fn pos_a_window_is_brought_back_shown_and_focused() {
        let window = Recorder::default();
        bring_forward(&window);
        assert_eq!(*window.0.borrow(), ["unminimize", "show", "focus"]);
    }

    #[test]
    fn neg_a_second_launch_opens_and_loads_nothing_and_sends_no_event() {
        let app = mock_builder().build(mock_context(noop_assets()));
        let Ok(app) = app else {
            unreachable!("the mock app builds")
        };
        let window = crate::window::build(app.handle(), false, true);
        let Ok(window) = window else {
            unreachable!("the mock window builds")
        };
        let events = Arc::new(AtomicUsize::new(0));
        let heard = Arc::clone(&events);
        app.listen_any("host_event", move |_| {
            heard.fetch_add(1, Ordering::SeqCst);
        });
        let before = window.url().map(|url| url.to_string()).ok();

        let argv = ["nika-app", "--x", "https://example.com"].map(str::to_owned);
        second_launch(app.handle(), &argv, "/x");

        assert!(app.get_webview_window(crate::window::MAIN).is_some());
        assert_eq!(app.webview_windows().len(), 1);
        assert_eq!(window.url().map(|url| url.to_string()).ok(), before);
        assert_eq!(events.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn neg_a_second_launch_without_a_window_does_nothing() {
        let app = mock_builder().build(mock_context(noop_assets()));
        let Ok(app) = app else {
            unreachable!("the mock app builds")
        };
        second_launch(app.handle(), &[], "");
        assert!(app.webview_windows().is_empty());
    }

    #[test]
    fn pos_the_webview2_arguments_keep_the_disabled_features_and_no_autoplay() {
        assert_eq!(
            WEBVIEW2_ARGS,
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"
        );
        assert!(!WEBVIEW2_ARGS.contains("autoplay"));
    }

    #[test]
    fn neg_no_devtools_feature() {
        for manifest in [
            include_str!("../Cargo.toml"),
            include_str!("../../../Cargo.toml"),
        ] {
            assert!(!manifest.contains("devtools"));
        }
    }
}
