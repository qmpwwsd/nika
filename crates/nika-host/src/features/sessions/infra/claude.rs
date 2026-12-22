//! Claude Code as the agent program: the one place of the host that knows its flags and the
//! shapes of its hooks.

use nika_claude::argv::claude_args;
use nika_claude::hook::{ClaudeHook, HookEventName};
use nika_claude::settings::{HookCommandTarget, hooks_settings};
use serde_json::Value;

use crate::features::sessions::domain::runtime::{
    AgentRuntime, HookTarget, LaunchPlan, LaunchSpec, RawHook,
};
use crate::features::sessions::domain::status::AgentEvent;

/// Claude Code, started with its hooks inline in `--settings`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClaudeRuntime;

impl AgentRuntime for ClaudeRuntime {
    fn launch(&self, spec: &LaunchSpec) -> LaunchPlan {
        let target = match &spec.hooks {
            HookTarget::Http { port } => HookCommandTarget::Http { port: *port },
            HookTarget::Command { nika } => HookCommandTarget::Command { nika: nika.clone() },
        };
        let settings = hooks_settings(&target);
        LaunchPlan {
            program: spec.claude.clone(),
            args: claude_args(&spec.model, &spec.session, &settings, &spec.brief),
            env: spec.env.clone(),
            cwd: spec.cwd.clone(),
        }
    }

    fn map_hook(&self, ev: &RawHook) -> Option<AgentEvent> {
        match HookEventName::parse(ev.event)? {
            HookEventName::UserPromptSubmit => Some(AgentEvent::PromptSubmitted),
            HookEventName::PreToolUse => Some(AgentEvent::ToolStarted),
            HookEventName::Stop => Some(AgentEvent::Stopped {
                background: has_background_tasks(&ev.body),
            }),
            HookEventName::StopFailure => Some(AgentEvent::StopFailed),
            HookEventName::Notification => {
                let kind = ev.body.get("notification_type").and_then(Value::as_str);
                (kind == Some("idle_prompt")).then_some(AgentEvent::IdlePrompt)
            }
            HookEventName::PermissionRequest => Some(AgentEvent::PermissionAsked),
            HookEventName::SessionEnd => Some(AgentEvent::SessionEnded),
            // The tool ran or failed, or a compaction started or ended: nothing of E1's status.
            HookEventName::PostToolUse
            | HookEventName::PostToolUseFailure
            | HookEventName::PreCompact
            | HookEventName::PostCompact => None,
        }
    }
}

/// Whether a `Stop` body lists background tasks that still run: `background_tasks` is a list with
/// something in it. Any other shape reads as no task, so the turn counts as over.
fn has_background_tasks(body: &Value) -> bool {
    body.get("background_tasks")
        .and_then(Value::as_array)
        .is_some_and(|tasks| !tasks.is_empty())
}

impl From<ClaudeHook> for RawHook {
    /// The transports' step from Claude's types to the host's: the event keeps Claude's own name.
    fn from(hook: ClaudeHook) -> Self {
        Self {
            event: hook.event.as_str(),
            body: hook.body,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use nika_claude::hook::{HookEventName, parse_hook};
    use nika_kernel::ids::{Brief, HookToken, ModelId, SessionId};
    use serde_json::{Value, json};

    use super::ClaudeRuntime;
    use crate::features::sessions::domain::runtime::{
        AgentRuntime, HookTarget, LaunchSpec, RawHook,
    };
    use crate::features::sessions::domain::status::AgentEvent;

    /// An absolute path on this OS.
    fn abs(name: &str) -> PathBuf {
        let root = if cfg!(windows) {
            r"C:\claude-test"
        } else {
            "/claude-test"
        };
        PathBuf::from(root).join(name)
    }

    /// The token that the env of the spec carries: 64 hex digits made at run time.
    fn token() -> String {
        HookToken::from_bytes([0x55; 32]).as_str().to_owned()
    }

    /// A spec for the brief `brief`, with the hook token in its env as the start road puts it there.
    fn spec(hooks: HookTarget, brief: &str) -> LaunchSpec {
        LaunchSpec::builder()
            .claude(abs("claude"))
            .cwd(abs("project"))
            .model(ModelId::parse("claude-haiku-5-5").unwrap())
            .session(SessionId::from_random([0x41; 16]))
            .brief(Brief::parse(brief).unwrap())
            .hooks(hooks)
            .env(vec![
                (OsString::from("PATH"), OsString::from("/bin")),
                (OsString::from("NIKA_HOOK_TOKEN"), OsString::from(token())),
            ])
            .build()
            .unwrap()
    }

    fn raw(event: &'static str, body: &Value) -> RawHook {
        RawHook {
            event,
            body: body.clone(),
        }
    }

    fn map(event: &'static str, extra: &Value) -> Option<AgentEvent> {
        let mut body = json!({"session_id": "s", "hook_event_name": event, "cwd": "c"});
        for (key, field) in extra.as_object().into_iter().flatten() {
            body[key] = field.clone();
        }
        ClaudeRuntime.map_hook(&raw(event, &body))
    }

    #[test]
    fn pos_launch_plan_puts_settings_inline_and_no_token_in_argv() {
        let spec = spec(HookTarget::Http { port: 1111 }, "say hello");
        let plan = ClaudeRuntime.launch(&spec);
        assert_eq!(plan.program, abs("claude"));
        assert_eq!(plan.cwd, abs("project"));
        assert_eq!(plan.env, spec.env, "the env goes through as it is");
        assert_eq!(plan.args.len(), 8);
        assert_eq!(plan.args[0], "--model");
        assert_eq!(plan.args[1], "claude-haiku-5-5");
        assert_eq!(plan.args[2], "--session-id");
        assert_eq!(plan.args[3], spec.session.as_str());
        assert_eq!(plan.args[4], "--settings");
        assert_eq!(plan.args[6], "--");
        assert_eq!(plan.args[7], "say hello");
        // The settings are inline JSON that names the token only by its variable.
        let settings: Value = serde_json::from_str(plan.args[5].to_str().unwrap()).unwrap();
        assert_eq!(
            settings["hooks"]["Stop"][0]["hooks"][0]["url"],
            "http://127.0.0.1:1111/hook/Stop"
        );
        assert_eq!(
            settings["hooks"]["Stop"][0]["hooks"][0]["headers"]["X-Nika-Hook"],
            "$NIKA_HOOK_TOKEN"
        );
        for arg in &plan.args {
            assert!(!arg.to_str().unwrap().contains(&token()), "{arg:?}");
        }
    }

    #[test]
    fn pos_launch_plan_for_a_command_hook_runs_nika_with_args() {
        let nika = abs("nika");
        let plan = ClaudeRuntime.launch(&spec(
            HookTarget::Command { nika: nika.clone() },
            "say hello",
        ));
        let settings: Value = serde_json::from_str(plan.args[5].to_str().unwrap()).unwrap();
        assert_eq!(
            settings["hooks"]["SessionEnd"][0]["hooks"][0],
            json!({"type": "command", "command": nika.to_str().unwrap(),
                   "args": ["hook", "SessionEnd"], "timeout": 10})
        );
    }

    #[test]
    fn pos_brief_with_dash_quotes_newlines_and_unicode_is_one_argv_element_after_double_dash() {
        let brief = "-x \"quoted\" 'single'\nsecond é 日本語 --model $HOME";
        let plan = ClaudeRuntime.launch(&spec(HookTarget::Http { port: 2 }, brief));
        let n = plan.args.len();
        assert_eq!(plan.args[n - 2], "--");
        assert_eq!(plan.args[n - 1], brief);
        assert_eq!(plan.args.iter().filter(|arg| *arg == brief).count(), 1);
    }

    #[test]
    fn pos_map_hook_for_the_e1_events() {
        let cases = [
            ("UserPromptSubmit", json!({}), AgentEvent::PromptSubmitted),
            ("PreToolUse", json!({}), AgentEvent::ToolStarted),
            (
                "Stop",
                json!({"background_tasks": []}),
                AgentEvent::Stopped { background: false },
            ),
            (
                "Stop",
                json!({"background_tasks": [{"id": "b1"}]}),
                AgentEvent::Stopped { background: true },
            ),
            (
                "Notification",
                json!({"notification_type": "idle_prompt"}),
                AgentEvent::IdlePrompt,
            ),
            ("StopFailure", json!({}), AgentEvent::StopFailed),
            ("SessionEnd", json!({}), AgentEvent::SessionEnded),
            ("PermissionRequest", json!({}), AgentEvent::PermissionAsked),
        ];
        for (event, extra, expected) in cases {
            assert_eq!(map(event, &extra), Some(expected), "{event} {extra}");
        }
    }

    #[test]
    fn pos_a_stop_with_no_list_of_background_tasks_is_a_plain_stop() {
        for extra in [
            json!({}),
            json!({"background_tasks": null}),
            json!({"background_tasks": "b1"}),
            json!({"background_tasks": {"id": "b1"}}),
        ] {
            assert_eq!(
                map("Stop", &extra),
                Some(AgentEvent::Stopped { background: false }),
                "{extra}"
            );
        }
    }

    #[test]
    fn neg_map_hook_ignores_post_tool_use_compact_and_other_notifications() {
        for event in [
            "PostToolUse",
            "PostToolUseFailure",
            "PreCompact",
            "PostCompact",
        ] {
            assert_eq!(map(event, &json!({})), None, "{event}");
        }
        for extra in [
            json!({"notification_type": "permission_prompt"}),
            json!({"notification_type": "auth_success"}),
            json!({"notification_type": "idle_prompt "}),
            json!({"notification_type": 7}),
            json!({"notification_type": null}),
            json!({"message": "idle_prompt"}),
            json!({}),
        ] {
            assert_eq!(map("Notification", &extra), None, "{extra}");
        }
    }

    #[test]
    fn neg_map_hook_ignores_a_name_that_is_not_an_event() {
        for event in ["SessionStart", "Bogus", "", "stop"] {
            assert_eq!(map(event, &json!({})), None, "{event:?}");
        }
    }

    #[test]
    fn pos_a_claude_hook_becomes_a_raw_hook_with_claudes_own_name() {
        for event in HookEventName::ALL {
            let bytes = json!({"hook_event_name": event.as_str(), "cwd": "c"}).to_string();
            let hook = parse_hook(event.as_str(), bytes.as_bytes()).unwrap();
            let body = hook.body.clone();
            let raw = RawHook::from(hook);
            assert_eq!(raw.event, event.as_str());
            assert_eq!(raw.body, body);
        }
    }

    #[test]
    fn pos_the_start_road_puts_the_hook_token_in_the_variable_the_settings_expand() {
        // The settings of a launch tell Claude to send the header `${NIKA_HOOK_TOKEN}`, and the
        // start road is a layer that may not use `nika_claude`, so it names the variable itself:
        // the two must stay the same name, or Claude sends an empty token and every hook is refused.
        assert_eq!(
            crate::features::sessions::domain::start::HOOK_TOKEN_ENV,
            nika_claude::settings::HOOK_TOKEN_ENV
        );
    }

    #[test]
    fn neg_the_agent_token_is_not_the_variable_of_the_hook_settings() {
        // The agent's own token must never be what Claude sends in a hook header.
        assert_ne!(
            crate::features::sessions::domain::start::AGENT_TOKEN_ENV,
            nika_claude::settings::HOOK_TOKEN_ENV
        );
    }
}
