//! The error codes of the wire and the body an error carries.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What kind of failure an answer reports. Its wire name is `snake_case`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The request is malformed or a value failed its check.
    Invalid,
    /// The caller is not allowed to do this.
    Forbidden,
    /// What the request names does not exist.
    NotFound,
    /// The request is fine but the state refuses it; [`ConflictReason`] says why.
    Conflict,
    /// The caller sent too many requests.
    RateLimited,
    /// The host cannot do it now (a dependency is missing or not ready).
    Unavailable,
    /// The host does not support this on this system.
    Unsupported,
    /// A fault of the host.
    Internal,
}

impl ErrorCode {
    /// The wire name, for example `not_found`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::Conflict => "conflict",
            Self::RateLimited => "rate_limited",
            Self::Unavailable => "unavailable",
            Self::Unsupported => "unsupported",
            Self::Internal => "internal",
        }
    }
}

/// Why the state refused a request, the `reason` of a [`ErrorCode::Conflict`]. Its wire name is
/// `kebab-case`, as the 0.x API wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConflictReason {
    /// An agent cap is reached.
    Limit,
    /// The parent pane cannot start this (the nesting depth).
    Depth,
    /// The session is not idle.
    NotIdle,
    /// A stop or an end is already running on the session.
    Stopping,
    /// A permission prompt that mentions bypass is open; only the terminal answers it.
    BypassPrompt,
    /// The mode switch ended in bypass.
    StoppedInBypass,
    /// The input cursor is not at the end of the text.
    CursorNotAtEnd,
    /// An agent with that name is already live.
    NameTaken,
    /// The screen's signature is not the one the client saw.
    SigMismatch,
    /// A hook decision is still pending.
    HookPending,
    /// A prompt or dialog is open.
    PromptOpen,
    /// What the request addresses is not a message.
    NotAMessage,
    /// `config.json` would be, or is, larger than nika writes.
    ConfigFull,
    /// The session is a live agent of nika's, which the list always shows.
    Live,
    /// The folder is a nika project, which the list never hides.
    Registered,
    /// No plugin of that name is installed in any scope, so its state cannot be set.
    NotInstalled,
    /// The skill belongs to a plugin, so it has no state of its own.
    PluginSkill,
    /// The skill is not in nika's listing of user and project skills.
    SkillMissing,
    /// The file changed after its preview, so nothing was written.
    Changed,
    /// A project file was refused; the answer's `detail` gives `why`.
    FileRefused,
    /// The agent has ended, or it has no terminal.
    Ended,
    /// No app view of the agent is open.
    NoView,
    /// Another op holds the agent's lock.
    BusySwitching,
    /// The screen or the terminal's input changed since the reading.
    ScreenChanged,
    /// A rating can still be undone, so nika sends no Escape.
    SurveyUndo,
    /// The footer cannot be read, and the window mentions bypass or there is no box.
    ScreenUnclear,
    /// A paste of several lines while Claude has no bracketed paste.
    PasteMode,
    /// Claude works on nothing that could be interrupted.
    NotBusy,
    /// The screen does not show which mode the input editor is in.
    ModeUnknown,
    /// The input box holds text, so nika types no command over it.
    InputNotEmpty,
    /// The input box cannot be read.
    InputUnreadable,
    /// The typed command did not read back.
    NotAtPrompt,
    /// The notes field of a question is open.
    NotesOpen,
    /// No `/exit` of nika's has had ten seconds to end the agent, so it may not be forced.
    NotEndedYet,
}

impl ConflictReason {
    /// The wire name, for example `hook-pending`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Limit => "limit",
            Self::Depth => "depth",
            Self::NotIdle => "not-idle",
            Self::Stopping => "stopping",
            Self::BypassPrompt => "bypass-prompt",
            Self::StoppedInBypass => "stopped-in-bypass",
            Self::CursorNotAtEnd => "cursor-not-at-end",
            Self::NameTaken => "name-taken",
            Self::SigMismatch => "sig-mismatch",
            Self::HookPending => "hook-pending",
            Self::PromptOpen => "prompt-open",
            Self::NotAMessage => "not-a-message",
            Self::ConfigFull => "config-full",
            Self::Live => "live",
            Self::Registered => "registered",
            Self::NotInstalled => "not-installed",
            Self::PluginSkill => "plugin-skill",
            Self::SkillMissing => "skill-missing",
            Self::Changed => "changed",
            Self::FileRefused => "file-refused",
            Self::Ended => "ended",
            Self::NoView => "no-view",
            Self::BusySwitching => "busy-switching",
            Self::ScreenChanged => "screen-changed",
            Self::SurveyUndo => "survey-undo",
            Self::ScreenUnclear => "screen-unclear",
            Self::PasteMode => "paste-mode",
            Self::NotBusy => "not-busy",
            Self::ModeUnknown => "mode-unknown",
            Self::InputNotEmpty => "input-not-empty",
            Self::InputUnreadable => "input-unreadable",
            Self::NotAtPrompt => "not-at-prompt",
            Self::NotesOpen => "notes-open",
            Self::NotEndedYet => "not-ended-yet",
        }
    }
}

/// The body of an error answer. `reason` and `detail` are left out of the JSON when `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    /// What kind of failure it is.
    pub code: ErrorCode,
    /// A finer cause, for a conflict the [`ConflictReason::as_str`] text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Facts about the failure, for example `{ scope, running, max }` of a limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Value>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const CODES: [(ErrorCode, &str); 8] = [
        (ErrorCode::Invalid, "invalid"),
        (ErrorCode::Forbidden, "forbidden"),
        (ErrorCode::NotFound, "not_found"),
        (ErrorCode::Conflict, "conflict"),
        (ErrorCode::RateLimited, "rate_limited"),
        (ErrorCode::Unavailable, "unavailable"),
        (ErrorCode::Unsupported, "unsupported"),
        (ErrorCode::Internal, "internal"),
    ];

    const REASONS: [(ConflictReason, &str); 34] = [
        (ConflictReason::NotEndedYet, "not-ended-yet"),
        (ConflictReason::NotesOpen, "notes-open"),
        (ConflictReason::InputNotEmpty, "input-not-empty"),
        (ConflictReason::InputUnreadable, "input-unreadable"),
        (ConflictReason::NotAtPrompt, "not-at-prompt"),
        (ConflictReason::NotBusy, "not-busy"),
        (ConflictReason::ModeUnknown, "mode-unknown"),
        (ConflictReason::PasteMode, "paste-mode"),
        (ConflictReason::BusySwitching, "busy-switching"),
        (ConflictReason::ScreenChanged, "screen-changed"),
        (ConflictReason::SurveyUndo, "survey-undo"),
        (ConflictReason::ScreenUnclear, "screen-unclear"),
        (ConflictReason::Ended, "ended"),
        (ConflictReason::NoView, "no-view"),
        (ConflictReason::ConfigFull, "config-full"),
        (ConflictReason::Limit, "limit"),
        (ConflictReason::Depth, "depth"),
        (ConflictReason::NotIdle, "not-idle"),
        (ConflictReason::Stopping, "stopping"),
        (ConflictReason::BypassPrompt, "bypass-prompt"),
        (ConflictReason::StoppedInBypass, "stopped-in-bypass"),
        (ConflictReason::CursorNotAtEnd, "cursor-not-at-end"),
        (ConflictReason::NameTaken, "name-taken"),
        (ConflictReason::SigMismatch, "sig-mismatch"),
        (ConflictReason::HookPending, "hook-pending"),
        (ConflictReason::PromptOpen, "prompt-open"),
        (ConflictReason::NotAMessage, "not-a-message"),
        (ConflictReason::Live, "live"),
        (ConflictReason::Registered, "registered"),
        (ConflictReason::NotInstalled, "not-installed"),
        (ConflictReason::PluginSkill, "plugin-skill"),
        (ConflictReason::SkillMissing, "skill-missing"),
        (ConflictReason::Changed, "changed"),
        (ConflictReason::FileRefused, "file-refused"),
    ];

    #[test]
    fn pos_error_code_wire_names() {
        assert_eq!(ErrorCode::NotFound.as_str(), "not_found");
        assert_eq!(ErrorCode::RateLimited.as_str(), "rate_limited");
        assert_eq!(ConflictReason::HookPending.as_str(), "hook-pending");
        assert_eq!(ConflictReason::NotIdle.as_str(), "not-idle");
    }

    #[test]
    fn pos_every_error_code_has_its_wire_name_in_as_str_and_serde() {
        for (code, name) in CODES {
            assert_eq!(code.as_str(), name);
            assert_eq!(serde_json::to_value(code).unwrap(), json!(name));
            assert_eq!(
                serde_json::from_value::<ErrorCode>(json!(name)).unwrap(),
                code
            );
        }
    }

    #[test]
    fn pos_every_conflict_reason_has_its_wire_name_in_as_str_and_serde() {
        for (reason, name) in REASONS {
            assert_eq!(reason.as_str(), name);
            assert_eq!(serde_json::to_value(reason).unwrap(), json!(name));
            assert_eq!(
                serde_json::from_value::<ConflictReason>(json!(name)).unwrap(),
                reason
            );
        }
    }

    #[test]
    fn neg_error_code_and_reason_reject_other_names() {
        for s in [
            "",
            "Invalid",
            "NotFound",
            "not-found",
            "teapot",
            "not_found ",
        ] {
            assert!(
                serde_json::from_value::<ErrorCode>(json!(s)).is_err(),
                "{s:?}"
            );
        }
        for s in [
            "",
            "NotIdle",
            "not_idle",
            "hook_pending",
            "teapot",
            "limit ",
        ] {
            assert!(
                serde_json::from_value::<ConflictReason>(json!(s)).is_err(),
                "{s:?}"
            );
        }
        assert!(serde_json::from_value::<ErrorCode>(json!(3)).is_err());
    }

    #[test]
    fn pos_error_body_omits_reason_and_detail_when_none() {
        let body = ErrorBody {
            code: ErrorCode::NotFound,
            reason: None,
            detail: None,
        };
        assert_eq!(
            serde_json::to_string(&body).unwrap(),
            r#"{"code":"not_found"}"#
        );
    }

    #[test]
    fn pos_error_body_carries_reason_and_detail() {
        let body = ErrorBody {
            code: ErrorCode::Conflict,
            reason: Some(ConflictReason::NotIdle.as_str().to_owned()),
            detail: Some(json!({ "scope": "parent", "running": 5, "max": 5 })),
        };
        let text = serde_json::to_string(&body).unwrap();
        assert_eq!(
            text,
            r#"{"code":"conflict","reason":"not-idle","detail":{"max":5,"running":5,"scope":"parent"}}"#
        );
        assert_eq!(serde_json::from_str::<ErrorBody>(&text).unwrap(), body);
    }

    #[test]
    fn pos_error_body_reads_a_body_without_reason_and_detail() {
        let body: ErrorBody = serde_json::from_str(r#"{"code":"internal"}"#).unwrap();
        assert_eq!(
            body,
            ErrorBody {
                code: ErrorCode::Internal,
                reason: None,
                detail: None
            }
        );
    }

    #[test]
    fn neg_error_body_without_a_known_code_is_refused() {
        for text in [
            "{}",
            r#"{"reason":"limit"}"#,
            r#"{"code":"teapot"}"#,
            r#"{"code":7}"#,
        ] {
            assert!(serde_json::from_str::<ErrorBody>(text).is_err(), "{text}");
        }
    }
}
