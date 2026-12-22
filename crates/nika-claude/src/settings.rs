//! The `--settings` JSON that makes Claude post its hooks to the host.
//!
//! The JSON travels in Claude's argv, which any local process can read. So it names the hook
//! token only as the variable `$NIKA_HOOK_TOKEN`; the value reaches Claude in its environment.

use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::hook::HookEventName;

/// The environment variable that holds the agent's hook token.
pub const HOOK_TOKEN_ENV: &str = "NIKA_HOOK_TOKEN";

/// The header that carries the hook token in an HTTP hook.
pub const HOOK_TOKEN_HEADER: &str = "X-Nika-Hook";

/// How Claude delivers its hooks to the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookCommandTarget {
    /// Over HTTP to the host's listener on `127.0.0.1` (an IP literal, never `localhost`).
    Http {
        /// The listener's port.
        port: u16,
    },
    /// By running `<nika> hook <Event>` in the exec form, with no shell.
    Command {
        /// The absolute path of the `nika` to run. A relative or non-UTF-8 path is refused.
        nika: PathBuf,
    },
}

/// The settings for `target`: one handler for each of [`HookEventName::ALL`], with no `matcher`.
///
/// A `Command` target whose `nika` is not an absolute UTF-8 path is refused: it gets no handler at
/// all, because a relative program would be looked up along Claude's own `PATH` and cwd, where a
/// file that a project planted could run in place of `nika`.
#[must_use]
pub fn hooks_settings(target: &HookCommandTarget) -> Value {
    let mut hooks = Map::new();
    for event in HookEventName::ALL {
        if let Some(handler) = handler(target, event) {
            hooks.insert(event.as_str().to_owned(), json!([{ "hooks": [handler] }]));
        }
    }
    json!({ "hooks": hooks })
}

/// The handler of `event`, or `None` when `target` is refused.
fn handler(target: &HookCommandTarget, event: HookEventName) -> Option<Value> {
    let name = event.as_str();
    let timeout = event.timeout_secs();
    match target {
        HookCommandTarget::Http { port } => Some(json!({
            "type": "http",
            "url": format!("http://127.0.0.1:{port}/hook/{name}"),
            "headers": { HOOK_TOKEN_HEADER: format!("${HOOK_TOKEN_ENV}") },
            "allowedEnvVars": [HOOK_TOKEN_ENV],
            "timeout": timeout,
        })),
        HookCommandTarget::Command { nika } => {
            let program = nika.to_str().filter(|_| nika.is_absolute())?;
            Some(json!({
                "type": "command",
                "command": program,
                "args": ["hook", name],
                "timeout": timeout,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::{Value, json};

    use super::{HookCommandTarget, hooks_settings};
    use crate::hook::HookEventName;

    /// An absolute path to a program called `nika` on this OS.
    fn abs_nika() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\nika-test\bin\nika.exe")
        } else {
            PathBuf::from("/nika-test/bin/nika")
        }
    }

    /// Every string of `value`, keys and values.
    fn strings(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(text) => out.push(text.clone()),
            Value::Array(items) => items.iter().for_each(|item| strings(item, out)),
            Value::Object(map) => {
                for (key, item) in map {
                    out.push(key.clone());
                    strings(item, out);
                }
            }
            _ => {}
        }
    }

    /// Whether `text` holds a run of `len` hex digits.
    fn has_hex_run(text: &str, len: usize) -> bool {
        let mut run = 0;
        for byte in text.bytes() {
            run = if byte.is_ascii_hexdigit() { run + 1 } else { 0 };
            if run >= len {
                return true;
            }
        }
        false
    }

    #[test]
    fn pos_h1_settings_for_stop_are_exact() {
        assert_eq!(
            hooks_settings(&HookCommandTarget::Http { port: 1111 })["hooks"]["Stop"],
            json!([{ "hooks": [{
                "type": "http", "url": "http://127.0.0.1:1111/hook/Stop",
                "headers": { "X-Nika-Hook": "$NIKA_HOOK_TOKEN" },
                "allowedEnvVars": ["NIKA_HOOK_TOKEN"], "timeout": 10 }] }])
        );
    }

    #[test]
    fn pos_all_11_events_are_registered_and_session_start_is_not() {
        let command = HookCommandTarget::Command { nika: abs_nika() };
        for target in [HookCommandTarget::Http { port: 4242 }, command] {
            let settings = hooks_settings(&target);
            let registered = settings["hooks"].as_object().unwrap();
            assert_eq!(registered.len(), 11, "{target:?}");
            for event in HookEventName::ALL {
                let groups = registered[event.as_str()].as_array().unwrap();
                assert_eq!(groups.len(), 1, "{event:?}");
                assert_eq!(groups[0].as_object().unwrap().len(), 1, "no matcher");
                assert_eq!(groups[0]["hooks"].as_array().unwrap().len(), 1, "{event:?}");
            }
            assert!(!registered.contains_key("SessionStart"), "{target:?}");
            assert_eq!(settings.as_object().unwrap().len(), 1, "hooks only");
        }
    }

    #[test]
    fn pos_http_urls_are_ip_literals_with_the_event_in_the_path() {
        let settings = hooks_settings(&HookCommandTarget::Http { port: 65535 });
        for event in HookEventName::ALL {
            let handler = &settings["hooks"][event.as_str()][0]["hooks"][0];
            let url = format!("http://127.0.0.1:65535/hook/{}", event.as_str());
            assert_eq!(handler["url"], url.as_str(), "{event:?}");
            assert_eq!(handler["type"], "http", "{event:?}");
            assert!(!url.contains("localhost"));
        }
    }

    #[test]
    fn pos_permission_request_timeout_is_600() {
        for target in [
            HookCommandTarget::Http { port: 1111 },
            HookCommandTarget::Command { nika: abs_nika() },
        ] {
            let settings = hooks_settings(&target);
            for event in HookEventName::ALL {
                let expected = if event == HookEventName::PermissionRequest {
                    600
                } else {
                    10
                };
                let handler = &settings["hooks"][event.as_str()][0]["hooks"][0];
                assert_eq!(handler["timeout"], expected, "{event:?} {target:?}");
            }
        }
    }

    #[test]
    fn pos_s12_h2_settings_use_the_exec_form_with_args() {
        let nika = abs_nika();
        let settings = hooks_settings(&HookCommandTarget::Command { nika: nika.clone() });
        let program = nika.to_str().unwrap();
        assert_eq!(
            settings["hooks"]["Stop"],
            json!([{ "hooks": [{
                "type": "command", "command": program,
                "args": ["hook", "Stop"], "timeout": 10 }] }])
        );
        assert_eq!(
            settings["hooks"]["PermissionRequest"][0]["hooks"][0],
            json!({"type": "command", "command": program,
                   "args": ["hook", "PermissionRequest"], "timeout": 600})
        );
        // The exec form has no shell string to quote and no token or env list.
        let handler = settings["hooks"]["Stop"][0]["hooks"][0]
            .as_object()
            .unwrap();
        assert_eq!(handler.len(), 4);
    }

    #[test]
    fn neg_h2_relative_nika_path_is_refused() {
        // A relative program would be looked up by claude along its own PATH and cwd, so a file
        // that a project plants could run in place of `nika`: no hook is registered at all.
        for path in ["nika", "./nika", "bin/nika", "../nika", ""] {
            let target = HookCommandTarget::Command {
                nika: PathBuf::from(path),
            };
            assert_eq!(hooks_settings(&target), json!({"hooks": {}}), "{path:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn neg_h2_nika_path_that_is_not_utf8_is_refused() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let mut raw = b"/nika-test/".to_vec();
        raw.push(0xff);
        let target = HookCommandTarget::Command {
            nika: PathBuf::from(OsString::from_vec(raw)),
        };
        assert_eq!(hooks_settings(&target), json!({"hooks": {}}));
    }

    #[test]
    fn neg_settings_never_hold_a_64_hex_value() {
        // The token reaches claude through the env, by the name `$NIKA_HOOK_TOKEN`: nothing in
        // the settings, which sit in argv, may look like a token.
        for target in [
            HookCommandTarget::Http { port: 4242 },
            HookCommandTarget::Command { nika: abs_nika() },
        ] {
            let mut texts = Vec::new();
            strings(&hooks_settings(&target), &mut texts);
            assert!(
                texts.len() > 11,
                "the walk reaches every handler: {target:?}"
            );
            for text in &texts {
                assert!(!has_hex_run(text, 64), "{text}");
            }
        }
        // The checker itself sees a run of 64 and not one of 63.
        assert!(has_hex_run(&"ab".repeat(32), 64));
        assert!(!has_hex_run(&"a".repeat(63), 64));
        // The one place the token is named is the env variable of the H1 header.
        let http = hooks_settings(&HookCommandTarget::Http { port: 1 }).to_string();
        assert!(http.contains("$NIKA_HOOK_TOKEN"));
        let command = hooks_settings(&HookCommandTarget::Command { nika: abs_nika() });
        assert!(!command.to_string().contains("NIKA_HOOK_TOKEN"));
    }
}
