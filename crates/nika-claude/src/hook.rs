//! The hooks of Claude Code: the names of its events and how a posted body is read.
//!
//! Both transports of the host (the HTTP listener and `nika hook`) hand a path event and the bytes
//! of the body to [`parse_hook`]. The bytes come from a process that an agent controls, so they are
//! bounded and read strictly.

use std::error::Error;
use std::fmt;

use serde_json::Value;

/// The most bytes of a hook body that are read: 1 MiB.
pub const MAX_HOOK_BODY_BYTES: usize = 1 << 20;

/// The events of Claude Code that nika registers a hook for. `SessionStart` is not one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEventName {
    /// A prompt was sent.
    UserPromptSubmit,
    /// A tool is about to run.
    PreToolUse,
    /// A tool ran.
    PostToolUse,
    /// A tool failed.
    PostToolUseFailure,
    /// Claude asks for a permission and waits for the answer.
    PermissionRequest,
    /// Claude has a notification, such as an idle prompt.
    Notification,
    /// A turn is over.
    Stop,
    /// A turn ended with an error.
    StopFailure,
    /// A compaction starts.
    PreCompact,
    /// A compaction is over.
    PostCompact,
    /// The session ended.
    SessionEnd,
}

impl HookEventName {
    /// Every event, in the order Claude's documents list them.
    pub const ALL: [Self; 11] = [
        Self::UserPromptSubmit,
        Self::PreToolUse,
        Self::PostToolUse,
        Self::PostToolUseFailure,
        Self::PermissionRequest,
        Self::Notification,
        Self::Stop,
        Self::StopFailure,
        Self::PreCompact,
        Self::PostCompact,
        Self::SessionEnd,
    ];

    /// Claude's own name for the event, which is also the last segment of the hook's URL.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserPromptSubmit => "UserPromptSubmit",
            Self::PreToolUse => "PreToolUse",
            Self::PostToolUse => "PostToolUse",
            Self::PostToolUseFailure => "PostToolUseFailure",
            Self::PermissionRequest => "PermissionRequest",
            Self::Notification => "Notification",
            Self::Stop => "Stop",
            Self::StopFailure => "StopFailure",
            Self::PreCompact => "PreCompact",
            Self::PostCompact => "PostCompact",
            Self::SessionEnd => "SessionEnd",
        }
    }

    /// The event named `name` exactly, or `None` for any other text.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|event| event.as_str() == name)
    }

    /// How long Claude waits for the hook, in seconds: 600 for a permission request, which the
    /// host holds until it answers, and 10 for every other event.
    #[must_use]
    pub const fn timeout_secs(self) -> u32 {
        match self {
            Self::PermissionRequest => 600,
            _ => 10,
        }
    }
}

/// A hook as Claude posted it: the event and the whole body.
#[derive(Debug, Clone, PartialEq)]
pub struct ClaudeHook {
    /// The event, which the path of the request named and the body agreed with.
    pub event: HookEventName,
    /// The body: a JSON object with the event's fields.
    pub body: Value,
}

/// Why a hook was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookParseError {
    /// The body is longer than [`MAX_HOOK_BODY_BYTES`].
    TooLarge,
    /// The event of the path is not one of [`HookEventName::ALL`].
    UnknownEvent,
    /// The body is not one JSON value (nesting too deep included).
    NotJson,
    /// The body is JSON but not an object.
    NotObject,
    /// The body's `hook_event_name` is missing, is not text, or is not the event of the path.
    EventMismatch,
}

impl fmt::Display for HookParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "the hook body is larger than 1 MiB",
            Self::UnknownEvent => "the hook event is not known",
            Self::NotJson => "the hook body is not JSON",
            Self::NotObject => "the hook body is not a JSON object",
            Self::EventMismatch => "the hook body names another event than the path",
        })
    }
}

impl Error for HookParseError {}

/// Reads a hook: the event of the request path and the bytes of its body.
///
/// # Errors
///
/// [`HookParseError`] when the body is over [`MAX_HOOK_BODY_BYTES`] (checked before anything is
/// parsed), the path's event is not one of [`HookEventName::ALL`], the body is not a JSON object,
/// or its `hook_event_name` is not exactly the path's event.
pub fn parse_hook(path_event: &str, body: &[u8]) -> Result<ClaudeHook, HookParseError> {
    if body.len() > MAX_HOOK_BODY_BYTES {
        return Err(HookParseError::TooLarge);
    }
    let event = HookEventName::parse(path_event).ok_or(HookParseError::UnknownEvent)?;
    let body: Value = serde_json::from_slice(body).map_err(|_| HookParseError::NotJson)?;
    let Some(fields) = body.as_object() else {
        return Err(HookParseError::NotObject);
    };
    if fields.get("hook_event_name").and_then(Value::as_str) != Some(event.as_str()) {
        return Err(HookParseError::EventMismatch);
    }
    Ok(ClaudeHook { event, body })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ClaudeHook, HookEventName, HookParseError, MAX_HOOK_BODY_BYTES, parse_hook};

    /// The body of a hook of `event`, as Claude posts it, with `extra` fields added.
    fn body(event: &str, extra: &serde_json::Value) -> Vec<u8> {
        let mut value = json!({"session_id": "s", "hook_event_name": event, "cwd": "c"});
        for (key, field) in extra.as_object().into_iter().flatten() {
            value[key] = field.clone();
        }
        value.to_string().into_bytes()
    }

    #[test]
    fn pos_the_eleven_events_have_claudes_names_and_parse_back() {
        let names = [
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "PermissionRequest",
            "Notification",
            "Stop",
            "StopFailure",
            "PreCompact",
            "PostCompact",
            "SessionEnd",
        ];
        assert_eq!(HookEventName::ALL.map(HookEventName::as_str), names);
        for (event, name) in HookEventName::ALL.into_iter().zip(names) {
            assert_eq!(HookEventName::parse(name), Some(event), "{name}");
        }
    }

    #[test]
    fn neg_session_start_and_other_names_are_not_events() {
        for name in [
            "SessionStart",
            "",
            "stop",
            "STOP",
            "Stop ",
            " Stop",
            "Stop\n",
            "Stops",
            "PreToolUse/x",
        ] {
            assert_eq!(HookEventName::parse(name), None, "{name:?}");
        }
    }

    #[test]
    fn pos_permission_request_timeout_is_600_and_the_others_10() {
        for event in HookEventName::ALL {
            let expected = if event == HookEventName::PermissionRequest {
                600
            } else {
                10
            };
            assert_eq!(event.timeout_secs(), expected, "{event:?}");
        }
    }

    #[test]
    fn pos_parse_hook() {
        let bytes = body("Stop", &json!({"background_tasks": [{"id": "b1"}]}));
        let hook = parse_hook("Stop", &bytes).unwrap();
        assert_eq!(hook.event, HookEventName::Stop);
        assert_eq!(hook.body["background_tasks"], json!([{"id": "b1"}]));
        assert_eq!(hook.body["hook_event_name"], "Stop");
        // Every event of the list parses under its own name.
        for event in HookEventName::ALL {
            let hook = parse_hook(event.as_str(), &body(event.as_str(), &json!({}))).unwrap();
            assert_eq!(
                hook,
                ClaudeHook {
                    event,
                    body: json!({"session_id": "s", "hook_event_name": event.as_str(), "cwd": "c"}),
                }
            );
        }
    }

    #[test]
    fn pos_a_body_of_exactly_one_mib_is_taken() {
        // A JSON object padded to the cap with spaces.
        let mut bytes = body("Stop", &json!({}));
        bytes.resize(MAX_HOOK_BODY_BYTES, b' ');
        assert_eq!(bytes.len(), 1 << 20);
        assert!(parse_hook("Stop", &bytes).is_ok());
    }

    #[test]
    fn neg_parse_hook() {
        let stop = body("Stop", &json!({}));
        // The event name of the path is not Claude's name of the body.
        assert_eq!(
            parse_hook("PreToolUse", &stop),
            Err(HookParseError::EventMismatch)
        );
        // The body has no event name at all, or one that is not text.
        for text in [r#"{"cwd":"c"}"#, r#"{"hook_event_name":7}"#] {
            assert_eq!(
                parse_hook("Stop", text.as_bytes()),
                Err(HookParseError::EventMismatch),
                "{text}"
            );
        }
        // Not an object.
        for text in ["[]", "null", "1", r#""Stop""#, "true"] {
            assert_eq!(
                parse_hook("Stop", text.as_bytes()),
                Err(HookParseError::NotObject),
                "{text}"
            );
        }
        // Not JSON.
        for bytes in [
            &b""[..],
            b"{",
            b"{} {}",
            b"{\"a\":1}x",
            b"\xff\xfe",
            b"Stop",
        ] {
            assert_eq!(
                parse_hook("Stop", bytes),
                Err(HookParseError::NotJson),
                "{bytes:?}"
            );
        }
        // An event that the list does not have, in the path, even when the body agrees.
        let start = body("SessionStart", &json!({}));
        assert_eq!(
            parse_hook("SessionStart", &start),
            Err(HookParseError::UnknownEvent)
        );
        assert_eq!(parse_hook("", &stop), Err(HookParseError::UnknownEvent));
        // 1 MiB + 1, refused before anything is parsed.
        let mut big = body("Stop", &json!({}));
        big.resize(MAX_HOOK_BODY_BYTES + 1, b' ');
        assert_eq!(parse_hook("Stop", &big), Err(HookParseError::TooLarge));
    }

    #[test]
    fn neg_a_body_nested_past_the_parsers_limit_is_not_json() {
        let deep = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
        assert_eq!(
            parse_hook("Stop", deep.as_bytes()),
            Err(HookParseError::NotJson)
        );
    }
}
