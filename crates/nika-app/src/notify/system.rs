//! The desktop's own notification. Only `run` names it, so no test shows one.

use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt as _;

use super::{Notice, Show};

/// Long enough for the plugin's task, which it starts and does not wait for, to be sending.
const SENDING: Duration = Duration::from_secs(1);

pub(crate) struct SystemShow(pub(crate) Arc<OnceLock<AppHandle>>);

impl Show for SystemShow {
    fn show(&self, notice: &Notice) {
        let Some(app) = self.0.get() else {
            return;
        };
        let notifications = app.notification();
        // Nothing of a notification is logged, and a failure is silent.
        let _ = notifications
            .builder()
            .title(&notice.title)
            .body(&notice.body)
            .show();
        if cfg!(target_os = "linux") {
            thread::sleep(SENDING);
            // Closes nothing. It needs the lock the plugin holds while the service has not
            // answered, so a service that hangs keeps this thread and no further notice gets a
            // thread of its own. It does not bound a session bus whose connect itself hangs.
            let _ = notifications.remove_active(Vec::new());
        }
    }
}
