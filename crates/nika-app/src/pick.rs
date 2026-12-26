//! The native folder picker, and the folder it gives as the host is told it.

use std::io;
use std::path::{Path, PathBuf};
#[cfg(not(feature = "test-fakes"))]
use std::sync::{Arc, OnceLock};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_platform::paths::real_path;
#[cfg(not(feature = "test-fakes"))]
use tauri::Manager as _;
#[cfg(not(feature = "test-fakes"))]
use tauri_plugin_dialog::DialogExt as _;

use crate::commands::refusal;
#[cfg(not(feature = "test-fakes"))]
use crate::window::MAIN;

/// Asks the user for a folder.
pub(crate) trait FolderDialog: Send + Sync {
    /// Waits, without a limit, until the dialog is closed: `None` when nothing was chosen. Never
    /// on the main thread, which the dialog needs.
    fn pick(&self) -> Option<PathBuf>;
}

/// The system's dialog, over the app's window. Only `run` names it, so no test opens one.
#[cfg(not(feature = "test-fakes"))]
pub(crate) struct SystemDialog(pub(crate) Arc<OnceLock<tauri::AppHandle>>);

#[cfg(not(feature = "test-fakes"))]
impl FolderDialog for SystemDialog {
    fn pick(&self) -> Option<PathBuf> {
        // Set before the page can hear that the link is online.
        let app = self.0.get()?;
        let mut dialog = app.dialog().file().set_title("Choose a project folder");
        if let Some(window) = app.get_webview_window(MAIN) {
            dialog = dialog.set_parent(&window);
        }
        dialog.blocking_pick_folder()?.into_path().ok()
    }
}

/// No dialog: the fakes build's page has no host to add a folder to.
#[cfg(any(feature = "test-fakes", test))]
pub(crate) struct NoDialog;

#[cfg(any(feature = "test-fakes", test))]
impl FolderDialog for NoDialog {
    fn pick(&self) -> Option<PathBuf> {
        None
    }
}

/// The picked folder as the host is given it: the real path of an absolute path of a folder.
pub(crate) fn project_path(picked: &Path) -> Result<String, ErrorBody> {
    let invalid = || refusal(ErrorCode::Invalid, None);
    if !picked.is_absolute() {
        return Err(invalid());
    }
    let real = real_path(picked).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => refusal(ErrorCode::NotFound, None),
        _ => invalid(),
    })?;
    if !real.is_dir() {
        return Err(invalid());
    }
    text_of(real)
}

/// The path as text, which is what a request carries.
pub(crate) fn text_of(path: PathBuf) -> Result<String, ErrorBody> {
    path.into_os_string()
        .into_string()
        .map_err(|_| refusal(ErrorCode::Invalid, None))
}
