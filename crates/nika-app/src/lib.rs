//! The desktop shell: window, tray, IPC bridge, native dialogs and links.
#![forbid(unsafe_code)]

mod commands;
#[cfg(feature = "test-fakes")]
mod fakes;
mod guard;
#[cfg(any(not(feature = "test-fakes"), test))]
mod instance;
mod life;
mod link;
#[cfg(all(target_os = "macos", not(feature = "test-fakes")))]
mod menu;
mod nav;
#[cfg(any(not(feature = "test-fakes"), test))]
mod notify;
mod pick;
mod policy;
#[cfg(any(not(feature = "test-fakes"), test))]
mod tray;
mod window;

#[cfg(all(feature = "test-fakes", not(debug_assertions)))]
compile_error!("test-fakes is for debug builds only");

use std::io::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

// The fake window takes no plugin, and cargo would call the dependencies unused.
#[cfg(feature = "test-fakes")]
use tauri_plugin_autostart as _;
#[cfg(feature = "test-fakes")]
use tauri_plugin_dialog as _;
#[cfg(all(feature = "test-fakes", not(test)))]
use tauri_plugin_notification as _;
#[cfg(feature = "test-fakes")]
use tauri_plugin_single_instance as _;

/// The commands the page may call. `build.rs` has the same list; a test compares them.
pub const PAGE_COMMANDS: &[&str] = &["host_call", "open_link", "window", "theme", "pick_folder"];

/// The context of `tauri.conf.json`: the embedded files of `ui/src` and what the capability
/// allows.
#[must_use]
pub fn context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

/// The plugins of the app's own run. They are used from Rust only: the capability gives the page
/// no command of them.
#[cfg(not(feature = "test-fakes"))]
fn plugins(
    builder: tauri::Builder<tauri::Wry>,
    context: &tauri::Context,
) -> tauri::Builder<tauri::Wry> {
    // The first plugin, so that a second start ends before anything else runs. The fake window has
    // none: two of them may be open. Nor has an app whose socket path holds something foreign.
    let builder = if instance::may_lock(&context.config().identifier) {
        // The arguments and the folder of a second start are another process's words: unused.
        builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // Also the Dock icon, and no hide that was still waiting.
            window::show(app);
        }))
    } else {
        builder
    };
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(notify::plugin())
        .plugin(life::system::login_plugin())
}

/// Opens the window and runs in the tray until it quits.
pub fn run() -> ExitCode {
    // First, before Tauri and before any thread.
    if let Some(name) = guard::injected(std::env::vars_os().map(|(name, _)| name)) {
        let _ = writeln!(std::io::stderr(), "nika: refusing to start: {name} is set");
        return ExitCode::FAILURE;
    }
    nika_platform::press_and_hold::disable_press_and_hold();

    #[cfg(feature = "test-fakes")]
    let (context, fake) = (fakes::context(), true);
    #[cfg(not(feature = "test-fakes"))]
    let (context, fake) = (context::<tauri::Wry>(), false);

    #[cfg(not(feature = "test-fakes"))]
    let app_of = Arc::new(std::sync::OnceLock::<tauri::AppHandle>::new());
    #[cfg(not(feature = "test-fakes"))]
    let link = link::LiveLink::new(Box::new(link::Beside), life::system::page(&app_of));
    #[cfg(feature = "test-fakes")]
    let link = Arc::new(link::NoHost);

    #[cfg(not(feature = "test-fakes"))]
    let dialog = Arc::new(pick::SystemDialog(Arc::clone(&app_of)));
    #[cfg(feature = "test-fakes")]
    let dialog = Arc::new(pick::NoDialog);

    let opener = Arc::new(commands::SystemOpener);
    let shell = commands::Shell::new(link.clone(), opener, dialog, fake);
    // The fake window has no desktop: nothing of it quits, asks or starts at login.
    #[cfg(not(feature = "test-fakes"))]
    let shell = shell
        .with_desk(life::system::desk(&app_of))
        .with_alerts(notify::Alerts::new(Arc::new(notify::system::SystemShow(
            Arc::clone(&app_of),
        ))));
    let builder = tauri::Builder::default();
    #[cfg(not(feature = "test-fakes"))]
    let builder = plugins(builder, &context);
    let built = commands::with_commands(builder, shell)
        .setup(move |app| {
            #[cfg(not(feature = "test-fakes"))]
            {
                // Started by the login entry: no window until it is asked for. No other
                // argument is read.
                let hidden = life::hidden_launch(std::env::args_os().skip(1));
                let window = window::build(app.handle(), fake, !hidden)?;
                #[cfg(target_os = "macos")]
                life::system::set_menu(app.handle())?;
                life::system::set_up(app.handle(), &window, hidden);
                // Only now is there a page to tell.
                let _ = app_of.set(app.handle().clone());
                link.open();
            }
            #[cfg(feature = "test-fakes")]
            window::build(app.handle(), fake, true)?;
            Ok(())
        })
        .build(context);
    let Ok(app) = built else {
        // A fixed text: the cause may hold a path.
        let _ = writeln!(std::io::stderr(), "nika-app: the window could not start");
        return ExitCode::FAILURE;
    };
    app.run(|app, event| {
        // A click on the Dock icon of macOS.
        #[cfg(all(target_os = "macos", not(feature = "test-fakes")))]
        if let tauri::RunEvent::Reopen { .. } = event {
            window::show(app);
        }
        #[cfg(not(all(target_os = "macos", not(feature = "test-fakes"))))]
        let _ = (app, event);
    });
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src ipc: http://ipc.localhost; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

    fn json(text: &str) -> Value {
        match serde_json::from_str(text) {
            Ok(value) => value,
            Err(error) => unreachable!("a config file is JSON: {error}"),
        }
    }

    fn config() -> Value {
        json(include_str!("../tauri.conf.json"))
    }

    #[test]
    fn pos_the_csp_is_the_one_of_the_plan() {
        assert_eq!(config()["app"]["security"]["csp"], CSP);
        // `ui/dev/preview.js` sends the same one to a browser.
        let preview = include_str!("../../../ui/dev/preview.js");
        assert!(preview.contains(CSP));
    }

    #[test]
    fn neg_the_csp_allows_nothing_inline_or_remote() {
        let csp = config()["app"]["security"]["csp"].to_string();
        for bad in ["unsafe-inline", "unsafe-eval", "*", "https:", "data:"] {
            assert!(!csp.contains(bad), "{bad}");
        }
    }

    #[test]
    fn pos_the_capability_lists_exactly_seven_permissions() {
        let capability = json(include_str!("../capabilities/main.json"));
        assert_eq!(capability["identifier"], "main");
        assert_eq!(capability["local"], true);
        assert_eq!(capability["windows"], serde_json::json!(["main"]));
        assert_eq!(capability.get("remote"), None);
        assert_eq!(
            capability["permissions"],
            serde_json::json!([
                "allow-host-call",
                "allow-open-link",
                "allow-window",
                "allow-theme",
                "allow-pick-folder",
                "core:event:allow-listen",
                "core:event:allow-unlisten",
            ])
        );
    }

    #[test]
    fn neg_the_id_is_not_the_one_of_0x() {
        let old = json(include_str!("../../../app/src-tauri/tauri.conf.json"));
        let next = config()["identifier"].clone();
        let fakes = "io.github.qmpwwsd.nika.fakes";
        assert_eq!(next, "io.github.qmpwwsd.nika.next");
        assert_ne!(next, old["identifier"]);
        assert_ne!(next, fakes);
        assert_ne!(old["identifier"], fakes);
    }

    #[test]
    fn pos_the_build_script_and_the_crate_name_the_same_commands() {
        let build = include_str!("../build.rs");
        let list = build
            .split_once("const PAGE_COMMANDS: &[&str] = &[")
            .and_then(|(_, rest)| rest.split_once("];"))
            .map(|(list, _)| list);
        let names: Vec<&str> = list
            .into_iter()
            .flat_map(|list| list.split(','))
            .map(|name| name.trim().trim_matches('"'))
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(names, PAGE_COMMANDS);
    }

    #[test]
    fn neg_the_crate_has_no_sixth_command() {
        assert_eq!(PAGE_COMMANDS.len(), 5);
    }
}
