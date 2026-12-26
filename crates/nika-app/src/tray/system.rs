//! The tray icon itself, and what a press on a menu item does. No test builds it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

use nika_kernel::ids::ProjectKey;
use serde_json::{Value, json};
use tauri::image::Image;
use tauri::menu::{CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Emitter, EventTarget, Manager};

use super::{Heard, Next, Press, TrayView, pause, pressed};
use crate::commands::Shell;
use crate::life;
use crate::link::PageEvent;
use crate::window::{self, MAIN};

const ID: &str = "nika";

/// What the tray knows and shows. Managed before the link opens.
#[derive(Default)]
pub(crate) struct Tray {
    heard: Mutex<Heard>,
    /// The view and the login entry the menu was built from.
    shown: Mutex<Option<(TrayView, bool)>>,
    events: AtomicU64,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the menu ticks Start at login. An entry that cannot be read is not ticked.
fn login_on(app: &AppHandle) -> bool {
    app.try_state::<Shell>()
        .is_some_and(|shell| matches!(shell.desk.login.enabled(), Ok(Some(true))))
}

fn icon(attention: bool) -> tauri::Result<Image<'static>> {
    let bytes: &[u8] = match (cfg!(target_os = "linux"), attention) {
        (false, false) => include_bytes!("../../../../app/src-tauri/icons/tray-64.png"),
        (false, true) => include_bytes!("../../../../app/src-tauri/icons/tray-attn-64.png"),
        (true, false) => include_bytes!("../../../../app/src-tauri/icons/tray-light-64.png"),
        (true, true) => include_bytes!("../../../../app/src-tauri/icons/tray-light-attn-64.png"),
    };
    Image::from_bytes(bytes)
}

fn menu(app: &AppHandle, view: &TrayView, login: bool) -> tauri::Result<Menu<tauri::Wry>> {
    let line = MenuItemBuilder::with_id("status", &view.line)
        .enabled(false)
        .build(app)?;
    let mut menu = MenuBuilder::new(app).item(&line).separator();
    for (key, label) in &view.projects {
        let id = format!("project:{}", key.as_str());
        menu = menu.item(&MenuItemBuilder::with_id(id, label).build(app)?);
    }
    if !view.projects.is_empty() {
        menu = menu.separator();
    }
    let open = MenuItemBuilder::with_id("open", "Open nika").build(app)?;
    let login = CheckMenuItemBuilder::with_id("login", "Start at login")
        .checked(login)
        .build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Quit nika").build(app)?;
    let end = MenuItemBuilder::with_id("quit-end", "Quit and end all agents…").build(app)?;
    menu.item(&open)
        .item(&login)
        .separator()
        .item(&quit)
        .item(&end)
        .build()
}

fn try_build(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let view = held(&app.state::<Tray>().heard).view();
    TrayIconBuilder::with_id(ID)
        .icon(icon(view.attention)?)
        .icon_as_template(true)
        .menu(&menu(app, &view, login_on(app))?)
        .build(app)
}

/// Puts the icon in the tray. False where there is none: Linux without its library panics.
pub(crate) fn build(app: &AppHandle) -> bool {
    catch_unwind(AssertUnwindSafe(|| try_build(app).is_ok())).unwrap_or(false)
}

/// Makes the icon and the menu say what is known now. On the main thread.
pub(crate) fn refresh(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(ID) else {
        return;
    };
    let state = app.state::<Tray>();
    let view = held(&state.heard).view();
    let login = login_on(app);
    let next = Some((view.clone(), login));
    if *held(&state.shown) == next {
        return;
    }
    // A tray that refuses one of these keeps what it had.
    if let (Ok(icon), Ok(menu)) = (icon(view.attention), menu(app, &view, login)) {
        // One call for both: set apart, macOS would flicker.
        let _ = tray.set_icon_with_as_template(Some(icon), true);
        let _ = tray.set_menu(Some(menu));
        *held(&state.shown) = next;
    }
}

/// Refreshes once the main thread is free. It waits for nothing, so the link may call it.
pub(crate) fn post_refresh(app: &AppHandle) {
    let on_main = app.clone();
    let _ = app.run_on_main_thread(move || refresh(&on_main));
}

/// Lets `hear` take something in, and tells the notifications of a new snapshot. The lock is held
/// for both, so they get the snapshots in order.
fn take_in(app: &AppHandle, hear: impl FnOnce(&mut Heard) -> Next) -> Next {
    let state = app.state::<Tray>();
    let mut heard = held(&state.heard);
    let at = heard.seen();
    let next = hear(&mut heard);
    if let Some(shell) = app.try_state::<Shell>()
        && let Some(alerts) = &shell.alerts
        && let Some(snapshot) = heard.news(at)
    {
        alerts.snapshot(snapshot);
    }
    next
}

/// Takes in what the page is told.
pub(crate) fn observe(app: &AppHandle, event: &PageEvent) {
    let Some(state) = app.try_state::<Tray>() else {
        return;
    };
    let next = take_in(app, |heard| heard.hear(&event.ev, &event.data));
    if next == Next::Nothing {
        return;
    }
    post_refresh(app);
    if next == Next::Fetch && held(&state.heard).start_asking() {
        fetch(app);
    }
}

/// Asks for the snapshot on a thread of its own, the next event may be far off, and again after a pause while
/// [`Heard::keep_asking`] says so.
fn fetch(app: &AppHandle) {
    let asker = app.clone();
    let ask = move || {
        let Some(shell) = asker.try_state::<Shell>() else {
            held(&asker.state::<Tray>().heard).stopped_asking();
            return;
        };
        let mut tries = 0;
        // Looked at before each call: the link may be gone, or an event may have filled the menu, during the pause.
        while held(&asker.state::<Tray>().heard).keep_asking() {
            let at = held(&asker.state::<Tray>().heard).seen();
            if let Ok(data) = shell.link.call("snapshot.get", json!({}))
                && take_in(&asker, |heard| heard.fetched(at, &data)) != Next::Nothing
            {
                post_refresh(&asker);
            }
            thread::sleep(pause(tries));
            tries = tries.saturating_add(1);
        }
    };
    // Without it the next event fills the menu.
    if thread::Builder::new().spawn(ask).is_err() {
        held(&app.state::<Tray>().heard).stopped_asking();
    }
}

fn tell_page(app: &AppHandle, ev: &str, data: Value) {
    let seq = app.state::<Tray>().events.fetch_add(1, Ordering::SeqCst) + 1;
    let event = PageEvent {
        ev: ev.to_owned(),
        seq,
        data,
    };
    let _ = app.emit_to(EventTarget::webview_window(MAIN), "host_event", event);
}

fn open_project(app: &AppHandle, key: &ProjectKey) {
    window::show(app);
    let href = format!("#/projects/{}", key.as_str());
    tell_page(app, "shell.go", json!({ "href": href }));
}

fn toggle_login(app: &AppHandle) {
    let shell = app.state::<Shell>();
    // Nothing is written over an entry that cannot be read.
    let done = shell
        .desk
        .login
        .enabled()
        .and_then(|on| shell.desk.login.set(!on.unwrap_or(false)));
    if let Err(refused) = done {
        let words = if refused.reason.as_deref() == Some(life::LOGIN_PATH) {
            "nika cannot start at login from a folder with a space or special character in its path."
        } else {
            "Start at login could not be changed."
        };
        shell.desk.ask.tell("nika", words);
    }
    tell_page(app, "shell.state", json!({}));
    // The item has already ticked itself: build the menu again from what is true.
    *held(&app.state::<Tray>().shown) = None;
    refresh(app);
}

/// A press on an item of the tray's menu or of the app's.
pub(crate) fn on_menu(app: &AppHandle, id: &str) {
    match pressed(id) {
        Some(Press::Open) => window::show(app),
        Some(Press::Project(key)) => open_project(app, &key),
        Some(Press::Login) => toggle_login(app),
        Some(Press::Quit) => app.exit(0),
        Some(Press::QuitAndEnd) => {
            let app = app.clone();
            // The question waits for the user: never on the main thread.
            let ask = move || {
                let done = life::end_then_quit(&app.state::<Shell>());
                // On macOS the open question hangs on the window, which may be hidden.
                if cfg!(target_os = "macos")
                    && done.is_err_and(|no| no.reason.as_deref() == Some(life::QUESTION_OPEN))
                {
                    window::show(&app);
                }
            };
            let _ = thread::Builder::new().spawn(ask);
        }
        None => {}
    }
}
