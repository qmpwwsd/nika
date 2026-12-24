//! Who a connection is, what it may ask and how often: the `identity`, `caps` and `rate` stages of
//! the pipeline, and the table of agents.
//!
//! `identity` reads the client's process once, when its connection is accepted, and at `hello`
//! fixes the connection's caller from that reading for as long as the connection lasts. `caps`
//! applies the role table of `domain::caps` to every request, and `rate` counts it for the caller.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nika_kernel::error::{ConflictReason, ErrorCode};
use nika_kernel::ids::{AgentId, AgentName, AgentToken, ProjectKey};
use nika_kernel::ops::OpName;
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::{AgentRow, AgentStatus, ClientKind, HelloArgs};
use serde_json::from_value;

use crate::features::sessions::domain::agent::{AgentRecord, OwnedSession};
use crate::features::sessions::domain::caps;
use crate::features::sessions::domain::identity::{
    AcceptedView, AgentLookup, AgentRoot, IdentityError, PeerFacts, PeerIdentity, resolve_caller,
};
use crate::features::sessions::domain::runtime::{AgentRuntime, HookOutcome, RawHook};
use crate::features::sessions::domain::status::{AgentEvent, AgentState, next_state};
use crate::shared::caller::{AgentRole, Caller};
use crate::shared::limiter::{CallerKey, RateLimiter};
use crate::shared::pipeline::{RequestCtx, Stage, StageResult, refusal};

mod start;
mod terminal;
mod viewers;

pub(crate) use start::{StartLog, StartPorts};
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use terminal::Terminal;
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use viewers::{EndReason, Next, Viewer};

/// The agents the host started, kept after they end so `status` can still list them.
///
/// The table is shared behind an `Arc` by the pipeline, the hook router and the spawner. One lock
/// guards it, and no method holds the lock while it calls out of the table.
///
/// A token finds an agent only while the agent is live and its tokens were not taken back with
/// [`revoke`](Self::revoke): an agent that ended has no token that works, whether or not anyone
/// revoked it.
pub(crate) struct Sessions {
    slots: Mutex<Vec<Slot>>,
    /// The agents' terminals, under a lock of their own.
    terminals: terminal::Terminals,
}

/// An agent of the table, and whether its tokens were taken back.
struct Slot {
    record: AgentRecord,
    revoked: bool,
}

impl Slot {
    /// Whether the tokens still prove the agent: it runs and they were not taken back.
    const fn trusts_tokens(&self) -> bool {
        self.record.is_live() && !self.revoked
    }
}

impl Sessions {
    /// A host that knows no agent.
    pub(crate) fn new() -> Self {
        Self {
            slots: Mutex::new(Vec::new()),
            terminals: terminal::Terminals::default(),
        }
    }

    fn slots(&self) -> MutexGuard<'_, Vec<Slot>> {
        // A panic of another thread leaves the table whole: no method stops half way.
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What starting agents, hooks and the hook listener use: the start road inserts, sets the process
/// and revokes, the hook router applies the events, the hook listener looks hook tokens up and
/// the identity stage asks for the roots.
impl Sessions {
    /// Adds `record` to the table.
    ///
    /// # Errors
    ///
    /// [`ConflictReason::NameTaken`] when a live agent of the same project has the same name, and
    /// when the table knows the id already, which would be a mistake of the caller.
    pub(crate) fn insert(&self, record: AgentRecord) -> Result<(), ConflictReason> {
        let mut slots = self.slots();
        let taken = slots.iter().any(|slot| {
            let known = &slot.record;
            known.id == record.id
                || (known.is_live() && known.project == record.project && known.name == record.name)
        });
        if taken {
            return Err(ConflictReason::NameTaken);
        }
        slots.push(Slot {
            record,
            revoked: false,
        });
        Ok(())
    }

    /// Lets `event` happen to the agent `id` at `now_ms` and gives its new state; `None` when the
    /// table does not know the agent. `hook` is Claude's name for the event, when a hook brought
    /// it (see [`next_state`]).
    pub(crate) fn apply(
        &self,
        id: &AgentId,
        event: AgentEvent,
        hook: Option<&'static str>,
        now_ms: u64,
    ) -> Option<AgentState> {
        let mut slots = self.slots();
        let record = &mut slots.iter_mut().find(|slot| slot.record.id == *id)?.record;
        record.state = next_state(&record.state, &event, hook, now_ms);
        Some(record.state.clone())
    }

    /// What a hook of the agent `id` does to the table, at `now_ms`.
    ///
    /// `runtime` says what the hook means; the event is then applied with Claude's name for it as
    /// the reason (see [`apply`](Self::apply)). The outcome is [`HookOutcome::Hold`] for a
    /// permission request of a running agent, which the caller keeps open, and
    /// [`HookOutcome::Ignored`] when nothing was applied: the runtime has no meaning for the
    /// event, the table does not know the agent, or the agent has ended or failed, so a late hook
    /// changes nothing and holds nothing.
    pub(crate) fn on_hook(
        &self,
        id: &AgentId,
        raw: &RawHook,
        runtime: &dyn AgentRuntime,
        now_ms: u64,
    ) -> HookOutcome {
        let Some(event) = runtime.map_hook(raw) else {
            return HookOutcome::Ignored;
        };
        let Some(state) = self.apply(id, event, Some(raw.event), now_ms) else {
            return HookOutcome::Ignored;
        };
        // A hook never ends an agent, so a state that is not running was not running before, and
        // `apply` left it as it was.
        if !matches!(state.status, AgentStatus::Working | AgentStatus::Waiting) {
            return HookOutcome::Ignored;
        }
        if event == AgentEvent::PermissionAsked {
            HookOutcome::Hold
        } else {
            HookOutcome::Applied
        }
    }

    /// Notes the root process of the agent `id`, once the host has started it. `false` when the
    /// table does not know the agent.
    pub(crate) fn set_process(&self, id: &AgentId, pid: u32, start: ProcStart) -> bool {
        let mut slots = self.slots();
        let Some(slot) = slots.iter_mut().find(|slot| slot.record.id == *id) else {
            return false;
        };
        slot.record.process = Some((pid, start));
        true
    }

    /// Takes back both tokens of the agent `id`: from now on neither finds an agent. The agent
    /// keeps its row and its state.
    ///
    /// Revoking is a flag on the record, not a removal: in E1 an ended or failed agent stays in
    /// the table, with its row and its (unusable) tokens, for as long as the host runs.
    pub(crate) fn revoke(&self, id: &AgentId) {
        if let Some(slot) = self.slots().iter_mut().find(|slot| slot.record.id == *id) {
            slot.revoked = true;
        }
    }

    /// Whether the tokens of the agent `id` were taken back with [`revoke`](Self::revoke). An
    /// agent that ended has no working token either way, so only this tells the order of the two.
    #[cfg(test)]
    pub(crate) fn is_revoked(&self, id: &AgentId) -> bool {
        self.slots()
            .iter()
            .any(|slot| slot.record.id == *id && slot.revoked)
    }

    /// The agent whose hook token is `token`, compared in constant time.
    pub(crate) fn by_hook_token(&self, token: &str) -> Option<AgentId> {
        self.find_by_token(|record| record.hook_token.ct_eq(token))
    }

    /// The root processes of the live agents that have one.
    pub(crate) fn roots(&self) -> Vec<AgentRoot> {
        let slots = self.slots();
        slots
            .iter()
            .filter(|slot| slot.record.is_live())
            .filter_map(|slot| {
                let (pid, start) = slot.record.process?;
                Some(AgentRoot {
                    id: slot.record.id.clone(),
                    pid,
                    start,
                })
            })
            .collect()
    }
}

impl Sessions {
    /// The id of the agent whose record `matches`, looking only at agents whose tokens still
    /// count.
    ///
    /// Every such agent is compared, also after a match, so the time does not tell which agent
    /// the token belongs to, or whether it belongs to one.
    fn find_by_token(&self, matches: impl Fn(&AgentRecord) -> bool) -> Option<AgentId> {
        let slots = self.slots();
        let mut found = None;
        for slot in slots.iter().filter(|slot| slot.trusts_tokens()) {
            if matches(&slot.record) {
                found = Some(slot.record.id.clone());
            }
        }
        found
    }

    /// The agents `caller` may see, ended and failed ones included: the user and the app see all
    /// of them, an agent only itself, and an outside agent or a hook none.
    pub(crate) fn rows(&self, caller: &Caller) -> Vec<AgentRow> {
        let slots = self.slots();
        let records = slots.iter().map(|slot| &slot.record);
        match caller {
            Caller::User | Caller::VerifiedApp => records.map(AgentRecord::row).collect(),
            Caller::Agent { id, .. } => records
                .filter(|record| record.id == *id)
                .map(AgentRecord::row)
                .collect(),
            Caller::Hook { .. } | Caller::OutsideAgent => Vec::new(),
        }
    }

    /// Every agent the host started with the Claude session it was started in, ended and failed
    /// ones included.
    pub(crate) fn owned(&self) -> Vec<OwnedSession> {
        self.slots()
            .iter()
            .map(|slot| OwnedSession {
                row: slot.record.row(),
                session: slot.record.session.clone(),
            })
            .collect()
    }

    /// Whether the agent `id` still runs: it is Working or Waiting. An agent the table does not
    /// know does not.
    pub(crate) fn is_live(&self, id: &AgentId) -> bool {
        self.slots()
            .iter()
            .any(|slot| slot.record.id == *id && slot.record.is_live())
    }

    /// How many agents run: those that are Working or Waiting.
    pub(crate) fn agent_count(&self) -> u32 {
        let live = self
            .slots()
            .iter()
            .filter(|slot| slot.record.is_live())
            .count();
        u32::try_from(live).unwrap_or(u32::MAX)
    }
}

impl AgentLookup for Sessions {
    fn by_token(&self, token: &str) -> Option<AgentId> {
        self.find_by_token(|record| record.agent_token.ct_eq(token))
    }

    fn role(&self, id: AgentId) -> Option<AgentRole> {
        let slots = self.slots();
        slots
            .iter()
            .find(|slot| slot.record.id == id)
            .map(|slot| slot.record.role)
    }

    fn is_live(&self, id: &AgentId) -> bool {
        Sessions::is_live(self, id)
    }

    fn label(&self, id: AgentId) -> Option<(ProjectKey, AgentName)> {
        let slots = self.slots();
        let record = &slots.iter().find(|slot| slot.record.id == id)?.record;
        Some((record.project.clone(), record.name.clone()))
    }
}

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
mod runtime_tests;

#[cfg(test)]
mod start_tests;

#[cfg(test)]
mod table_tests;

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use nika_kernel::ids::AgentId;
    use nika_kernel::proc::ProcStart;
    use serde_json::{Value, json};

    use super::*;
    use crate::features::sessions::domain::identity::{
        AcceptedView, ChainResult, NoAgents, PeerFacts,
    };
    use crate::shared::caller::AgentRole;
    use crate::shared::clock::FakeClock;
    use crate::shared::limiter::{RATE_BURST, RATE_PER_SEC};
    use crate::shared::pipeline::ConnInfo;

    /// The facts of a live client outside every agent's tree.
    fn user_facts() -> PeerFacts {
        PeerFacts {
            pid: 900,
            alive: true,
            start: Some(ProcStart(10)),
            accepted_at: ProcStart(20),
            chain: ChainResult::Root,
            outside_claude: false,
            exe: None,
        }
    }

    /// The stage of a host with no agent and no app, that reads its client as a user's.
    fn identity() -> Identity {
        let peers = Arc::new(Recording::default());
        Identity::new(peers, Arc::new(NoAgents), Arc::new(Vec::new), None)
    }

    /// A port that reads every client as a user's, and keeps what it was asked: the accept's
    /// facts and the roots.
    #[derive(Default)]
    struct Recording(Mutex<Vec<(AcceptedView, Vec<AgentRoot>)>>);

    impl PeerIdentity for Recording {
        fn facts(&self, accepted: &AcceptedView, roots: &[AgentRoot]) -> PeerFacts {
            let asked = (accepted.clone(), roots.to_vec());
            self.0.lock().unwrap().push(asked);
            user_facts()
        }
    }

    fn ctx(op: OpName, args: Value) -> RequestCtx {
        let mut ctx = RequestCtx::new(ConnInfo::test());
        ctx.conn.facts = user_facts();
        ctx.begin(Vec::new());
        ctx.op = Some(op);
        ctx.req = Some(nika_kernel::proto::Request::new(1, op.as_str(), args));
        ctx
    }

    fn hello_as(client: &str) -> RequestCtx {
        let args = json!({"proto": [1, 0], "client": client, "version": "1"});
        ctx(OpName::Hello, args)
    }

    fn refused(code: ErrorCode) -> StageResult {
        StageResult::Reject(refusal(code))
    }

    #[test]
    fn pos_a_host_that_starts_no_agent_knows_none() {
        let sessions = Sessions::new();
        assert_eq!(sessions.rows(&Caller::User), Vec::new());
        assert_eq!(sessions.agent_count(), 0);
    }

    #[test]
    fn pos_hello_of_a_cli_or_app_client_outside_every_agent_makes_the_user() {
        for name in ["cli", "app"] {
            let mut ctx = hello_as(name);
            assert_eq!(identity().run(&mut ctx), StageResult::Continue, "{name}");
            assert_eq!(ctx.caller, Some(Caller::User), "{name}");
        }
    }

    #[test]
    fn neg_hello_of_a_hook_outside_every_agent_is_forbidden_and_closes() {
        let mut ctx = hello_as("hook");
        assert_eq!(
            identity().run(&mut ctx),
            StageResult::RejectAndClose(refusal(ErrorCode::Forbidden))
        );
        assert_eq!(ctx.caller, None);
    }

    #[test]
    fn pos_arrive_asks_the_port_with_the_accept_facts_and_the_roots_of_that_moment() {
        let root = AgentRoot {
            id: AgentId::from_bytes([0x11; 8]),
            pid: 700,
            start: ProcStart(5),
        };
        let started: Arc<Mutex<Vec<AgentRoot>>> = Arc::default();
        let now = Arc::clone(&started);
        let peers = Arc::new(Recording::default());
        let identity = Identity::new(
            Arc::clone(&peers) as _,
            Arc::new(NoAgents),
            Arc::new(move || now.lock().unwrap().clone()),
            None,
        );
        // An agent that starts after the stage was built is still asked about.
        started.lock().unwrap().push(root.clone());
        let accepted = AcceptedView {
            pid: 900,
            at: ProcStart(20),
            start: Some(ProcStart(10)),
            exe: None,
        };

        let facts = identity.arrive(&accepted);

        assert_eq!(facts, user_facts());
        assert_eq!(*peers.0.lock().unwrap(), [(accepted, vec![root])]);
    }

    #[test]
    fn pos_hello_decides_with_the_facts_of_the_accept_and_reads_none_again() {
        let peers = Arc::new(Recording::default());
        let identity = Identity::new(
            Arc::clone(&peers) as _,
            Arc::new(NoAgents),
            Arc::new(Vec::new),
            None,
        );
        let mut ctx = hello_as("cli");
        // Facts that differ from what the port would answer: a client that is gone.
        ctx.conn.facts = PeerFacts::unread(900, ProcStart(20));

        let got = identity.run(&mut ctx);

        assert_eq!(
            got,
            StageResult::RejectAndClose(refusal(ErrorCode::Forbidden))
        );
        assert_eq!(*peers.0.lock().unwrap(), []);
    }

    #[test]
    fn neg_hello_of_a_remote_client_is_unsupported_and_makes_no_caller() {
        let mut ctx = hello_as("remote");
        assert_eq!(identity().run(&mut ctx), refused(ErrorCode::Unsupported));
        assert_eq!(ctx.caller, None);
    }

    #[test]
    fn neg_hello_arguments_of_the_wrong_shape_are_invalid_and_make_no_caller() {
        for args in [
            json!({}),
            json!({"proto": [1, 0], "client": "cli"}),
            json!({"proto": [1, 0], "client": "browser", "version": "1"}),
            json!({"proto": [1, 0], "client": "cli", "version": "1", "extra": 1}),
            json!([1, 0]),
            Value::Null,
        ] {
            let mut ctx = ctx(OpName::Hello, args.clone());
            assert_eq!(
                identity().run(&mut ctx),
                refused(ErrorCode::Invalid),
                "{args}"
            );
            assert_eq!(ctx.caller, None, "{args}");
        }
    }

    #[test]
    fn neg_a_second_hello_is_invalid_and_keeps_the_caller() {
        let identity = identity();
        let mut ctx = hello_as("cli");
        assert_eq!(identity.run(&mut ctx), StageResult::Continue);
        assert_eq!(identity.run(&mut ctx), refused(ErrorCode::Invalid));
        assert_eq!(ctx.caller, Some(Caller::User));
    }

    #[test]
    fn neg_any_op_but_hello_before_hello_is_forbidden() {
        for op in [
            OpName::Ping,
            OpName::Status,
            OpName::Shutdown,
            OpName::AgentSpawn,
            OpName::HookDeliver,
        ] {
            let mut ctx = ctx(op, json!({}));
            assert_eq!(
                identity().run(&mut ctx),
                refused(ErrorCode::Forbidden),
                "{op:?}"
            );
            assert_eq!(ctx.caller, None);
        }
    }

    #[test]
    fn pos_an_op_after_hello_goes_on() {
        let mut ctx = ctx(OpName::Ping, json!({}));
        ctx.caller = Some(Caller::User);
        assert_eq!(identity().run(&mut ctx), StageResult::Continue);
    }

    #[test]
    fn neg_identity_without_a_decoded_request_is_an_internal_error() {
        let mut ctx = RequestCtx::new(ConnInfo::test());
        assert_eq!(identity().run(&mut ctx), refused(ErrorCode::Internal));
    }

    #[test]
    fn pos_caps_allow_hello_ping_and_status_for_the_user() {
        for op in [OpName::Hello, OpName::Ping, OpName::Status] {
            let mut ctx = ctx(op, json!({}));
            ctx.caller = Some(Caller::User);
            assert_eq!(Caps.run(&mut ctx), StageResult::Continue, "{op:?}");
        }
    }

    #[test]
    fn pos_caps_let_the_verified_app_shut_down() {
        let mut ctx = ctx(OpName::Shutdown, json!({"end_agents": true}));
        ctx.caller = Some(Caller::VerifiedApp);
        assert_eq!(Caps.run(&mut ctx), StageResult::Continue);
    }

    #[test]
    fn neg_caps_refuse_shutdown_for_every_caller_but_the_app() {
        let callers = [
            Caller::User,
            Caller::Agent {
                id: AgentId::from_bytes([0x11; 8]),
                role: AgentRole::Orchestrator,
            },
            Caller::Hook {
                agent: AgentId::from_bytes([0x11; 8]),
            },
            Caller::OutsideAgent,
        ];
        for caller in callers {
            let mut ctx = ctx(OpName::Shutdown, json!({"end_agents": true}));
            ctx.caller = Some(caller.clone());
            assert_eq!(
                Caps.run(&mut ctx),
                refused(ErrorCode::Forbidden),
                "{caller:?}"
            );
        }
    }

    /// The host's `rate` stage on a clock that stands still.
    fn rate() -> Rate {
        let clock = Arc::new(FakeClock::new());
        Rate::new(Arc::new(RateLimiter::new(RATE_PER_SEC, RATE_BURST, clock)))
    }

    fn asks(rate: &Rate, caller: &Caller) -> (StageResult, Option<CallerKey>) {
        let mut ctx = ctx(OpName::Ping, json!({}));
        ctx.caller = Some(caller.clone());
        (rate.run(&mut ctx), ctx.key)
    }

    #[test]
    fn neg_rate_refuses_the_request_over_the_limit_as_rate_limited() {
        let rate = rate();
        for n in 1..=RATE_BURST {
            assert_eq!(asks(&rate, &Caller::User).0, StageResult::Continue, "{n}");
        }
        assert_eq!(
            asks(&rate, &Caller::User).0,
            refused(ErrorCode::RateLimited)
        );
        assert_eq!(asks(&rate, &Caller::VerifiedApp).0, StageResult::Continue);
    }

    #[test]
    fn pos_rate_counts_each_kind_of_caller_for_its_own_key() {
        let id = || AgentId::from_bytes([0x11; 8]);
        let agent = Caller::Agent {
            id: id(),
            role: AgentRole::Agent,
        };
        for (caller, key) in [
            (Caller::User, CallerKey::User),
            (Caller::VerifiedApp, CallerKey::App),
            (agent, CallerKey::Agent(id())),
            (Caller::Hook { agent: id() }, CallerKey::Hook(id())),
            (Caller::OutsideAgent, CallerKey::Outside),
        ] {
            assert_eq!(asks(&rate(), &caller).1, Some(key), "{caller:?}");
        }
    }

    #[test]
    fn neg_rate_without_a_caller_fails_closed() {
        let mut ctx = ctx(OpName::Ping, json!({}));
        assert_eq!(rate().run(&mut ctx), refused(ErrorCode::Internal));
        assert_eq!(ctx.key, None);
    }

    #[test]
    fn neg_caps_without_a_caller_or_an_op_fail_closed() {
        let mut no_caller = ctx(OpName::Ping, json!({}));
        assert_eq!(Caps.run(&mut no_caller), refused(ErrorCode::Forbidden));
        let mut no_op = RequestCtx::new(ConnInfo::test());
        no_op.caller = Some(Caller::User);
        assert_eq!(Caps.run(&mut no_op), refused(ErrorCode::Internal));
    }
}
