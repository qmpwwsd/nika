//! The `identity`, `caps` and `rate` stages of the pipeline.

use std::path::PathBuf;
use std::sync::Arc;

use nika_kernel::error::ErrorCode;
use nika_kernel::ids::{AgentName, AgentToken, ProjectKey};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{ClientKind, HelloArgs};
use serde_json::from_value;

use crate::features::sessions::domain::caps;
use crate::features::sessions::domain::identity::{
    AcceptedView, AgentLookup, AgentRoot, IdentityError, PeerFacts, PeerIdentity, resolve_caller,
};
use crate::shared::caller::Caller;
use crate::shared::limiter::{CallerKey, RateLimiter};
use crate::shared::pipeline::{RequestCtx, Stage, StageResult, refusal};

/// The agents' root processes as they are at the moment of asking.
pub(crate) type Roots = Arc<dyn Fn() -> Vec<AgentRoot> + Send + Sync>;

/// Decides who the connection is, from its `hello` and what was read of the client's process.
///
/// The process is read once, when the connection is accepted ([`arrive`](Self::arrive)). Any op
/// but `hello` before a `hello` is `forbidden`. At `hello` [`resolve_caller`] makes the caller of
/// the connection from those facts; an agent's caller also takes the agent's project and name. A
/// `remote` client is `unsupported`, a client that the facts do not prove is `forbidden` and its
/// connection ends, and a second `hello` is `invalid`. A refused `hello` makes no caller.
#[derive(Clone)]
pub(crate) struct Identity {
    peers: Arc<dyn PeerIdentity>,
    agents: Arc<dyn AgentLookup>,
    roots: Roots,
    app_exe: Option<PathBuf>,
}

impl Identity {
    /// The stage that reads the client's process through `peers`, knows the agents of `agents`,
    /// whose processes `roots` gives, and takes `app_exe` for the desktop app.
    pub(crate) fn new(
        peers: Arc<dyn PeerIdentity>,
        agents: Arc<dyn AgentLookup>,
        roots: Roots,
        app_exe: Option<PathBuf>,
    ) -> Self {
        Self {
            peers,
            agents,
            roots,
            app_exe,
        }
    }

    /// What the host reads of a client it has just accepted, traced to the agents' processes as
    /// they are now.
    pub(crate) fn arrive(&self, accepted: &AcceptedView) -> PeerFacts {
        self.peers.facts(accepted, &(self.roots)())
    }

    /// The caller the client's process makes it and, for an agent or its hook, that agent's
    /// project and name. An agent the table cannot name is not proven: `forbidden`.
    fn identify(
        &self,
        facts: &PeerFacts,
        args: &HelloArgs,
    ) -> Result<(Caller, Option<(ProjectKey, AgentName)>), IdentityError> {
        let caller = resolve_caller(
            facts,
            args.client,
            args.agent_token.as_ref().map(AgentToken::as_str),
            self.app_exe.as_deref(),
            self.agents.as_ref(),
        )?;
        let label = match &caller {
            Caller::Agent { id, .. } | Caller::Hook { agent: id } => {
                let label = self.agents.label(id.clone());
                Some(label.ok_or(IdentityError::Forbidden)?)
            }
            Caller::VerifiedApp | Caller::User | Caller::OutsideAgent => None,
        };
        Ok((caller, label))
    }
}

impl Stage for Identity {
    fn name(&self) -> &'static str {
        "identity"
    }

    fn run(&self, ctx: &mut RequestCtx) -> StageResult {
        let (Some(op), Some(req)) = (ctx.op, ctx.req.as_ref()) else {
            return StageResult::Reject(refusal(ErrorCode::Internal));
        };
        if op != OpName::Hello {
            return if ctx.caller.is_some() {
                StageResult::Continue
            } else {
                StageResult::Reject(refusal(ErrorCode::Forbidden))
            };
        }
        if ctx.caller.is_some() {
            return StageResult::Reject(refusal(ErrorCode::Invalid));
        }
        let Ok(args) = from_value::<HelloArgs>(req.args.clone()) else {
            return StageResult::Reject(refusal(ErrorCode::Invalid));
        };
        // The rule refuses a remote client too; refused here, the connection stays open.
        if args.client == ClientKind::Remote {
            return StageResult::Reject(refusal(ErrorCode::Unsupported));
        }
        match self.identify(&ctx.conn.facts, &args) {
            Ok((caller, label)) => {
                ctx.caller = Some(caller);
                ctx.label = label;
                StageResult::Continue
            }
            // Nothing a later frame says changes what the client's process is.
            Err(error) => StageResult::RejectAndClose(refusal(error.code())),
        }
    }
}

/// Whom the limits count `caller` for.
fn key_of(caller: &Caller) -> CallerKey {
    match caller {
        Caller::User => CallerKey::User,
        Caller::VerifiedApp => CallerKey::App,
        Caller::Agent { id, .. } => CallerKey::Agent(id.clone()),
        Caller::Hook { agent } => CallerKey::Hook(agent.clone()),
        Caller::OutsideAgent => CallerKey::Outside,
    }
}

/// Lets a caller ask only so often (S7): every request of a connection with a caller takes a
/// token from that caller's bucket, and with none left it is `rate_limited`. It also notes the
/// caller's key on the request, where the server reads it for the connection limits.
pub(crate) struct Rate {
    limiter: Arc<RateLimiter>,
}

impl Rate {
    /// A stage that counts with `limiter`, which the host keeps a hand on to let go of the buckets
    /// of an agent that has ended.
    pub(crate) fn new(limiter: Arc<RateLimiter>) -> Self {
        Self { limiter }
    }
}

impl Stage for Rate {
    fn name(&self) -> &'static str {
        "rate"
    }

    fn run(&self, ctx: &mut RequestCtx) -> StageResult {
        // `identity` refuses every request of a connection with no caller before this stage.
        let Some(caller) = ctx.caller.as_ref() else {
            return StageResult::Reject(refusal(ErrorCode::Internal));
        };
        let key = key_of(caller);
        ctx.key = Some(key.clone());
        if self.limiter.take(key) {
            StageResult::Continue
        } else {
            StageResult::Reject(refusal(ErrorCode::RateLimited))
        }
    }
}

/// Refuses the ops a caller may not ask, and any op of a connection with no caller.
pub(crate) struct Caps;

impl Stage for Caps {
    fn name(&self) -> &'static str {
        "caps"
    }

    fn run(&self, ctx: &mut RequestCtx) -> StageResult {
        let Some(op) = ctx.op else {
            return StageResult::Reject(refusal(ErrorCode::Internal));
        };
        match ctx.caller.as_ref() {
            Some(caller) if caps::allowed(caller, op) => StageResult::Continue,
            _ => StageResult::Reject(refusal(ErrorCode::Forbidden)),
        }
    }
}

#[cfg(test)]
mod tests;
