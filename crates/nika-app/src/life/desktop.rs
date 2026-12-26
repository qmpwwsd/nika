//! What only the app's own run uses: the login entry's name, the dialog's buttons and how the
//! window closes.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::text::display_path;
use tauri_plugin_dialog::MessageDialogResult;

use super::{LoginItem, RESTART_YES};
use crate::commands::refusal;

/// The reason of a refused Start at login: the entry cannot hold the program's path.
pub(crate) const LOGIN_PATH: &str = "login-path";

/// Whether the login entry can hold `program`. The autostart library writes the path without quotes
/// (CWE-428), so a space or a special character would make the system run something else. E11 replaces
/// this with quoting.
pub(crate) fn login_path_ok(program: &Path) -> bool {
    program.to_str().is_some_and(|path| {
        !path.is_empty()
            && path
                .chars()
                .all(|c| c.is_alphanumeric() || "/\\:._-+".contains(c))
    })
}

/// A login item that is switched on only for a program its entry can hold. Off always works.
pub(crate) struct Guarded {
    pub(crate) inner: Arc<dyn LoginItem>,
    /// The program the entry would name; `None` when it could not be found.
    pub(crate) program: Option<PathBuf>,
}

impl LoginItem for Guarded {
    fn enabled(&self) -> Result<Option<bool>, ErrorBody> {
        self.inner.enabled()
    }

    fn set(&self, on: bool) -> Result<(), ErrorBody> {
        if on && !self.program.as_deref().is_some_and(login_path_ok) {
            return Err(refusal(ErrorCode::Unavailable, Some(LOGIN_PATH)));
        }
        self.inner.set(on)
    }
}

/// The name of the login entry, until 1.0 takes the place of 0.x.
pub(crate) const LOGIN_ENTRY: &str = "nika-next";

/// How long macOS gets to leave full screen before the window is hidden.
pub(crate) const FULLSCREEN_EXIT_WAIT: Duration = Duration::from_millis(1200);

/// The argument of the login entry: the app starts in the tray.
pub(crate) const HIDDEN_FLAG: &str = "--hidden";

/// Whether the app was started by its login entry. No other argument is read.
pub(crate) fn hidden_launch(args: impl IntoIterator<Item = OsString>) -> bool {
    args.into_iter().any(|arg| arg == HIDDEN_FLAG)
}

/// Whether the first window stays hidden. With no tray nothing could bring it back.
pub(crate) const fn stays_hidden(hidden: bool, tray: bool) -> bool {
    hidden && tray
}

/// `text` as a dialog shows it as written. On Linux the dialog reads it as a format.
pub(crate) fn dialog_text(text: &str, linux: bool) -> String {
    if linux {
        text.replace('%', "%%")
    } else {
        text.to_owned()
    }
}

/// The dialog's buttons: a safe one, which is the default, then `yes`, then "Cancel". macOS gives
/// Escape to the button of that name. A dialog closed without a choice answers with the last.
pub(crate) fn buttons(yes: &str) -> (String, String, String) {
    let keep = if yes == RESTART_YES {
        "Keep agents running"
    } else {
        "Keep nika open"
    };
    (keep.to_owned(), yes.to_owned(), "Cancel".to_owned())
}

/// Only the button `yes` itself is a yes.
pub(crate) fn answered_yes(result: &MessageDialogResult, yes: &str) -> bool {
    matches!(result, MessageDialogResult::Custom(label) if label == yes)
}

/// What closing the window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnClose {
    /// The app stays in the tray.
    Hide,
    /// Nothing could bring the window back.
    Quit,
}

pub(crate) const fn on_close(tray: bool) -> OnClose {
    if tray { OnClose::Hide } else { OnClose::Quit }
}

/// The first step of hiding the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseStep {
    Hide,
    LeaveFullscreen,
    /// A hide already waits: it does the rest.
    Wait,
}

/// macOS keeps an empty screen when a full-screen window is hidden. `waiting` says that a hide
/// already waits for the screen: the window says too early that it has left it.
pub(crate) const fn close_step(fullscreen: bool, waiting: bool) -> CloseStep {
    if waiting {
        CloseStep::Wait
    } else if fullscreen {
        CloseStep::LeaveFullscreen
    } else {
        CloseStep::Hide
    }
}

/// Whether the hide that was put off as `token` is still wanted: the window was not shown since.
pub(crate) fn hide_due(pending: Option<u64>, token: u64) -> bool {
    pending == Some(token)
}

/// `path` as the page shows it, with `~` for the home folder.
pub(crate) fn home_short(path: &Path, home: &Path) -> String {
    let text = path.to_string_lossy();
    display_path(&text, &home.to_string_lossy()).unwrap_or_else(|| text.into_owned())
}
