//! The seam between the host and the program an agent runs (spec 3.2).
//!
//! The host asks an [`AgentRuntime`] how to start an agent and what a hook of the program means.
//! Claude Code is the only runtime in 1.0 (`infra::claude`); nothing else of the host knows
//! Claude's flags or hook shapes. The types here are plain values and carry no secret in their
//! `Debug` text: a spec's env holds the hook token, and its brief is the user's prompt.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use nika_kernel::ids::{AgentId, Brief, ModelId, SessionId};
use serde_json::Value;

use crate::features::sessions::domain::status::AgentEvent;

/// A hook as the host sees it, with nothing of Claude's types: the name of the event and the
/// body the program sent.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RawHook {
    /// The program's own name for the event. It becomes the reason `hook:<Event>`.
    pub(crate) event: &'static str,
    /// The body, a JSON object that a transport has checked.
    pub(crate) body: Value,
}

/// Where the program posts its hooks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HookTarget {
    /// To the host's listener on `127.0.0.1`.
    Http {
        /// The listener's port.
        port: u16,
    },
    /// By running `nika hook <Event>`.
    Command {
        /// The absolute path of the `nika` to run.
        nika: PathBuf,
    },
}

/// Everything the host decided about starting one agent.
///
/// Built with [`LaunchSpec::builder`], which checks that every field is set.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LaunchSpec {
    /// The program to run.
    pub(crate) claude: PathBuf,
    /// The folder the agent works in.
    pub(crate) cwd: PathBuf,
    /// The model the agent runs.
    pub(crate) model: ModelId,
    /// The session the agent runs in.
    pub(crate) session: SessionId,
    /// The prompt the agent starts from.
    pub(crate) brief: Brief,
    /// Where its hooks go.
    pub(crate) hooks: HookTarget,
    /// The whole env the program starts in, tokens included.
    pub(crate) env: Vec<(OsString, OsString)>,
}

impl LaunchSpec {
    /// A builder with no field set.
    pub(crate) const fn builder() -> LaunchSpecBuilder {
        LaunchSpecBuilder {
            claude: None,
            cwd: None,
            model: None,
            session: None,
            brief: None,
            hooks: None,
            env: None,
        }
    }
}

/// The names of an env's variables, which are safe to show, in order.
fn env_names(env: &[(OsString, OsString)]) -> Vec<&OsString> {
    env.iter().map(|(name, _)| name).collect()
}

impl fmt::Debug for LaunchSpec {
    /// Shows no env value and no brief text.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LaunchSpec")
            .field("claude", &self.claude)
            .field("cwd", &self.cwd)
            .field("model", &self.model)
            .field("session", &self.session)
            .field("brief_bytes", &self.brief.as_str().len())
            .field("hooks", &self.hooks)
            .field("env_names", &env_names(&self.env))
            .finish()
    }
}

/// Why a [`LaunchSpec`] cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LaunchSpecError {
    /// This field was never set.
    Missing(&'static str),
    /// The `nika` of a command hook is not an absolute UTF-8 path: Claude would look a relative
    /// one up along its own `PATH` and cwd, and a file of the project could run in its place.
    NikaPath,
}

/// A [`LaunchSpec`] being made. Every field is set once; [`build`](Self::build) names the first
/// that is not.
///
/// It has no `Debug`: its env holds the hook token.
pub(crate) struct LaunchSpecBuilder {
    claude: Option<PathBuf>,
    cwd: Option<PathBuf>,
    model: Option<ModelId>,
    session: Option<SessionId>,
    brief: Option<Brief>,
    hooks: Option<HookTarget>,
    env: Option<Vec<(OsString, OsString)>>,
}

impl LaunchSpecBuilder {
    /// The program to run.
    pub(crate) fn claude(mut self, claude: PathBuf) -> Self {
        self.claude = Some(claude);
        self
    }

    /// The folder the agent works in.
    pub(crate) fn cwd(mut self, cwd: PathBuf) -> Self {
        self.cwd = Some(cwd);
        self
    }

    /// The model the agent runs.
    pub(crate) fn model(mut self, model: ModelId) -> Self {
        self.model = Some(model);
        self
    }

    /// The session the agent runs in.
    pub(crate) fn session(mut self, session: SessionId) -> Self {
        self.session = Some(session);
        self
    }

    /// The prompt the agent starts from.
    pub(crate) fn brief(mut self, brief: Brief) -> Self {
        self.brief = Some(brief);
        self
    }

    /// Where its hooks go.
    pub(crate) fn hooks(mut self, hooks: HookTarget) -> Self {
        self.hooks = Some(hooks);
        self
    }

    /// The whole env the program starts in. An empty list is a value too.
    pub(crate) fn env(mut self, env: Vec<(OsString, OsString)>) -> Self {
        self.env = Some(env);
        self
    }

    /// One more variable of the env, after the ones given so far (an env that was never given
    /// starts with this one). A variable of the same name that is there is replaced, so a name
    /// stays once.
    pub(crate) fn env_var(mut self, name: &str, value: &str) -> Self {
        let env = self.env.get_or_insert_with(Vec::new);
        let name = OsString::from(name);
        let value = OsString::from(value);
        match env.iter_mut().find(|(have, _)| *have == name) {
            Some(slot) => slot.1 = value,
            None => env.push((name, value)),
        }
        self
    }

    /// The spec.
    ///
    /// # Errors
    ///
    /// [`LaunchSpecError::Missing`] with the name of the first field never set (in the order of
    /// the struct), and [`LaunchSpecError::NikaPath`] for a command hook whose `nika` is not an
    /// absolute UTF-8 path.
    pub(crate) fn build(self) -> Result<LaunchSpec, LaunchSpecError> {
        let missing = LaunchSpecError::Missing;
        let spec = LaunchSpec {
            claude: self.claude.ok_or(missing("claude"))?,
            cwd: self.cwd.ok_or(missing("cwd"))?,
            model: self.model.ok_or(missing("model"))?,
            session: self.session.ok_or(missing("session"))?,
            brief: self.brief.ok_or(missing("brief"))?,
            hooks: self.hooks.ok_or(missing("hooks"))?,
            env: self.env.ok_or(missing("env"))?,
        };
        match &spec.hooks {
            HookTarget::Command { nika } if !nika.is_absolute() || nika.to_str().is_none() => {
                Err(LaunchSpecError::NikaPath)
            }
            _ => Ok(spec),
        }
    }
}

/// What to run: the program, its argv and env, and the folder.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LaunchPlan {
    /// The program.
    pub(crate) program: PathBuf,
    /// Its arguments, without the program. They hold the brief, so they are not for the log.
    pub(crate) args: Vec<OsString>,
    /// The env it starts in.
    pub(crate) env: Vec<(OsString, OsString)>,
    /// The folder it starts in.
    pub(crate) cwd: PathBuf,
}

impl fmt::Debug for LaunchPlan {
    /// Shows no argument and no env value.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LaunchPlan")
            .field("program", &self.program)
            .field("args", &self.args.len())
            .field("env_names", &env_names(&self.env))
            .field("cwd", &self.cwd)
            .finish()
    }
}

/// What the table did with a hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HookOutcome {
    /// The event was applied to a running agent.
    Applied,
    /// A permission request of a running agent: the caller keeps the hook open until it answers.
    Hold,
    /// Nothing was applied: the agent is unknown or has ended, or the runtime has no meaning for
    /// the event.
    Ignored,
}

/// The program an agent runs.
pub(crate) trait AgentRuntime: Send + Sync {
    /// How to start the agent that `spec` describes.
    fn launch(&self, spec: &LaunchSpec) -> LaunchPlan;

    /// What a hook means for the agent's status, or `None` when it moves nothing.
    fn map_hook(&self, ev: &RawHook) -> Option<AgentEvent>;
}

/// Told when an agent's process is gone, so that whoever keeps something open for the agent lets
/// it go. The hook router is one: it answers the agent's held permission request.
pub(crate) trait ExitObserver: Send + Sync {
    /// The process of the agent `id` ended, or could not be started.
    fn exited(&self, id: &AgentId);
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use nika_kernel::ids::{Brief, ModelId, SessionId};

    use super::{HookTarget, LaunchPlan, LaunchSpec, LaunchSpecBuilder, LaunchSpecError};

    /// An absolute path on this OS.
    fn abs(name: &str) -> PathBuf {
        let root = if cfg!(windows) {
            r"C:\spec-test"
        } else {
            "/spec-test"
        };
        PathBuf::from(root).join(name)
    }

    /// A builder with every field set, with `hooks` as the hook target.
    fn full(hooks: HookTarget) -> LaunchSpecBuilder {
        LaunchSpec::builder()
            .claude(abs("claude"))
            .cwd(abs("project"))
            .model(ModelId::parse("claude-haiku-5-5").unwrap())
            .session(SessionId::from_random([0x31; 16]))
            .brief(Brief::parse("say hello").unwrap())
            .hooks(hooks)
            .env(vec![(OsString::from("PATH"), OsString::from("/bin"))])
    }

    #[test]
    fn pos_a_builder_with_every_field_set_makes_the_spec() {
        let spec = full(HookTarget::Http { port: 1111 }).build().unwrap();
        assert_eq!(spec.claude, abs("claude"));
        assert_eq!(spec.cwd, abs("project"));
        assert_eq!(spec.model.as_str(), "claude-haiku-5-5");
        assert_eq!(spec.session, SessionId::from_random([0x31; 16]));
        assert_eq!(spec.brief.as_str(), "say hello");
        assert_eq!(spec.hooks, HookTarget::Http { port: 1111 });
        assert_eq!(spec.env, [(OsString::from("PATH"), OsString::from("/bin"))]);
    }

    #[test]
    fn pos_env_var_adds_to_the_given_env_in_order_and_starts_one_when_none_was_given() {
        let spec = full(HookTarget::Http { port: 1 })
            .env_var("NIKA_AGENT_TOKEN", "aa")
            .env_var("NIKA_HOOK_TOKEN", "bb")
            .build()
            .unwrap();
        let pair = |name: &str, value: &str| (OsString::from(name), OsString::from(value));
        assert_eq!(
            spec.env,
            [
                pair("PATH", "/bin"),
                pair("NIKA_AGENT_TOKEN", "aa"),
                pair("NIKA_HOOK_TOKEN", "bb")
            ]
        );
        let alone = LaunchSpec::builder().env_var("A", "1");
        assert_eq!(alone.env, Some(vec![pair("A", "1")]));
    }

    #[test]
    fn neg_env_var_of_a_name_that_is_set_replaces_it_so_a_name_stays_once() {
        let spec = full(HookTarget::Http { port: 1 })
            .env_var("PATH", "/other")
            .build()
            .unwrap();
        assert_eq!(
            spec.env,
            [(OsString::from("PATH"), OsString::from("/other"))]
        );
    }

    #[test]
    fn pos_an_empty_env_is_a_set_field() {
        let spec = full(HookTarget::Http { port: 1 }).env(Vec::new()).build();
        assert_eq!(spec.unwrap().env.len(), 0);
    }

    #[test]
    fn neg_each_missing_field_is_named() {
        let http = || HookTarget::Http { port: 1111 };
        let cases = [
            (LaunchSpec::builder(), "claude"),
            (LaunchSpec::builder().claude(abs("claude")), "cwd"),
            (
                LaunchSpec::builder().claude(abs("claude")).cwd(abs("p")),
                "model",
            ),
        ];
        for (builder, field) in cases {
            assert_eq!(builder.build(), Err(LaunchSpecError::Missing(field)));
        }
        // Each field of a full builder, left out in turn.
        let leave_out = |field: &str| -> LaunchSpecBuilder {
            let mut builder = full(http());
            match field {
                "claude" => builder.claude = None,
                "cwd" => builder.cwd = None,
                "model" => builder.model = None,
                "session" => builder.session = None,
                "brief" => builder.brief = None,
                "hooks" => builder.hooks = None,
                _ => builder.env = None,
            }
            builder
        };
        for field in ["claude", "cwd", "model", "session", "brief", "hooks", "env"] {
            assert_eq!(
                leave_out(field).build(),
                Err(LaunchSpecError::Missing(field)),
                "{field}"
            );
        }
    }

    #[test]
    fn neg_a_command_hook_needs_an_absolute_nika() {
        for path in ["nika", "./nika", "bin/nika", ""] {
            let hooks = HookTarget::Command {
                nika: PathBuf::from(path),
            };
            assert_eq!(
                full(hooks).build(),
                Err(LaunchSpecError::NikaPath),
                "{path:?}"
            );
        }
        let hooks = HookTarget::Command { nika: abs("nika") };
        assert!(full(hooks).build().is_ok());
    }

    #[test]
    fn neg_the_debug_text_of_a_spec_and_a_plan_holds_no_env_value_and_no_brief() {
        // The env carries the hook token, and the brief is the user's prompt.
        let secret = "ab".repeat(32);
        let spec = full(HookTarget::Http { port: 1111 })
            .env(vec![(
                OsString::from("NIKA_HOOK_TOKEN"),
                OsString::from(&secret),
            )])
            .brief(Brief::parse("private words here").unwrap())
            .build()
            .unwrap();
        let plan = LaunchPlan {
            program: spec.claude.clone(),
            args: vec![
                OsString::from("private words here"),
                OsString::from(&secret),
            ],
            env: spec.env.clone(),
            cwd: spec.cwd.clone(),
        };
        for text in [format!("{spec:?}"), format!("{plan:?}")] {
            assert!(!text.contains(&secret), "{text}");
            assert!(!text.contains("private words"), "{text}");
            assert!(
                text.contains("NIKA_HOOK_TOKEN"),
                "the name is shown: {text}"
            );
        }
    }
}
