//! The desktop shell: window, tray, IPC bridge, native dialogs and links.
#![forbid(unsafe_code)]

mod commands;
#[cfg(feature = "test-fakes")]
mod fakes;
mod link;
mod nav;
mod window;

#[cfg(all(feature = "test-fakes", not(debug_assertions)))]
compile_error!("test-fakes is for debug builds only");

use std::io::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

/// The commands the page may call. `build.rs` has the same list; a test compares them.
pub const PAGE_COMMANDS: &[&str] = &["host_call", "open_link", "window", "theme", "pick_folder"];

/// The context of `tauri.conf.json`: the embedded files of `ui/src` and what the capability
/// allows.
#[must_use]
pub fn context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

/// Opens the window and runs until it is closed.
pub fn run() -> ExitCode {
    #[cfg(feature = "test-fakes")]
    let (context, fake) = (fakes::context(), true);
    #[cfg(not(feature = "test-fakes"))]
    let (context, fake) = (context::<tauri::Wry>(), false);

    let shell = commands::Shell::new(
        Arc::new(link::NoHost),
        Arc::new(commands::SystemOpener),
        fake,
    );
    let ran = commands::with_commands(tauri::Builder::default(), shell)
        .setup(move |app| {
            window::build(app.handle(), fake)?;
            Ok(())
        })
        .run(context);
    if ran.is_err() {
        // A fixed text: the cause may hold a path.
        let _ = writeln!(std::io::stderr(), "nika-app: the window could not start");
        return ExitCode::FAILURE;
    }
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
