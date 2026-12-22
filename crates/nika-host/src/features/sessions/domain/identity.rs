//! Who a connection is (spec 3.4 points 1 to 3): the rule that turns the facts the host read about
//! the client's process into a [`Caller`], and the walk up the process tree that those facts need.
//! It does no I/O: the facts come in as values and the agent table as the [`AgentLookup`] port.
//!
//! It fails closed. Whatever is not proven is `forbidden`, and a token never establishes identity
//! alone: it has to belong to the agent the process tree maps to.

use std::path::{Path, PathBuf};

use nika_kernel::error::ErrorCode;
use nika_kernel::ids::{AgentId, AgentName, ProjectKey};
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::ClientKind;

use crate::shared::caller::{AgentRole, Caller};

/// The most parents [`walk_chain`] reads before it gives up.
#[cfg_attr(
    all(windows, not(test)),
    allow(
        dead_code,
        reason = "only `walk_chain` reads it, which Windows does not call"
    )
)]
pub(crate) const MAX_CHAIN_STEPS: usize = 64;

/// The process an agent runs in. A process below it belongs to the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentRoot {
    /// The agent.
    pub(crate) id: AgentId,
    /// The id of its process.
    pub(crate) pid: u32,
    /// When that process started. An id can be reused, so the two name one process together.
    pub(crate) start: ProcStart,
}

/// The host's own process. A process of the host's tree that no agent holds is not the user's, so
/// a walk that reaches the host before it meets an agent is [`ChainResult::Unresolved`].
#[cfg_attr(
    all(windows, not(test)),
    allow(
        dead_code,
        reason = "Windows asks the host's job, not the process tree; only the tests walk one there"
    )
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HostProcess {
    /// The id of the host's process.
    pub(crate) pid: u32,
    /// When it started; `None` when that could not be read. The id then names the host alone, which
    /// refuses more chains and never fewer.
    pub(crate) start: Option<ProcStart>,
}

impl HostProcess {
    /// Whether the process `pid`, which started at `start`, is the host.
    #[cfg_attr(
        all(windows, not(test)),
        allow(
            dead_code,
            reason = "Windows asks the host's job, not the process tree; only the tests walk one there"
        )
    )]
    fn is(&self, pid: u32, start: ProcStart) -> bool {
        self.pid == pid && self.start.is_none_or(|known| known == start)
    }
}

/// Where the walk up a process tree ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChainResult {
    /// It reached the top of the tree (pid 1 or 0) without meeting an agent.
    Root,
    /// It met the process of this agent.
    Agent(AgentId),
    /// It could not tell: a process could not be read, an id was reused during the walk, the
    /// tree is too deep or loops, or the walk reached the host without meeting an agent.
    Unresolved,
}

/// What the host read about the process on the other end of a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeerFacts {
    /// The process id of the client.
    pub(crate) pid: u32,
    /// Whether the process was there when the host looked.
    pub(crate) alive: bool,
    /// When the process started, if that could be read.
    pub(crate) start: Option<ProcStart>,
    /// When the host accepted the connection, on the same clock as `start`.
    pub(crate) accepted_at: ProcStart,
    /// Where the walk up its process tree ended.
    pub(crate) chain: ChainResult,
    /// Whether a claude that nika does not own is in that tree or on its terminal. Every E1
    /// adapter says `false`; E6 tells.
    pub(crate) outside_claude: bool,
    /// The program the process runs, if that could be read.
    pub(crate) exe: Option<PathBuf>,
}

/// What the host knows of a client when it has just accepted its connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AcceptedView {
    /// The process id of the client.
    pub(crate) pid: u32,
    /// When the connection was accepted, on the clock of the process start times.
    pub(crate) at: ProcStart,
}

/// The port that reads the facts of a client's process.
pub(crate) trait PeerIdentity: Send + Sync {
    /// The facts of the client of `accepted`, whose process is traced to one of `roots`. What
    /// cannot be read is left out, and [`resolve_caller`] refuses it.
    fn facts(&self, accepted: &AcceptedView, roots: &[AgentRoot]) -> PeerFacts;
}

/// What the rule needs to know of the agents the host started. The agent table implements it.
pub(crate) trait AgentLookup: Send + Sync {
    /// The agent `token` belongs to, compared in constant time. A token that was revoked, as when
    /// its agent ended, belongs to none.
    fn by_token(&self, token: &str) -> Option<AgentId>;

    /// The role of an agent; `None` when the table does not know the agent.
    fn role(&self, id: AgentId) -> Option<AgentRole>;

    /// The project and the name of an agent; `None` when the table does not know the agent.
    fn label(&self, id: AgentId) -> Option<(ProjectKey, AgentName)>;
}

/// The table of a host that starts no agent, which knows none. `serve` and the tests use it; the
/// host that runs agents gives its own table.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NoAgents;

impl AgentLookup for NoAgents {
    fn by_token(&self, _: &str) -> Option<AgentId> {
        None
    }

    fn role(&self, _: AgentId) -> Option<AgentRole> {
        None
    }

    fn label(&self, _: AgentId) -> Option<(ProjectKey, AgentName)> {
        None
    }
}

/// Why a connection gets no caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IdentityError {
    /// The client is remote, which the host does not serve.
    Unsupported,
    /// The facts do not prove who the client is.
    Forbidden,
}

impl IdentityError {
    /// The code of the error the host answers with.
    pub(crate) const fn code(&self) -> ErrorCode {
        match self {
            Self::Unsupported => ErrorCode::Unsupported,
            Self::Forbidden => ErrorCode::Forbidden,
        }
    }
}

/// Walks up the process tree from `pid`, which started at `start`, to the top or to an agent.
///
/// `parent_of` gives a process's parent and when that parent started; one call is one step. A
/// process is an agent's only when both its id and its start are those of a root, so a reused id
/// does not stand for the agent. The walk ends at pid 1 or 0. It takes at most
/// [`MAX_CHAIN_STEPS`] steps, so a tree that loops or is deeper than that is
/// [`ChainResult::Unresolved`], as is one with a process that cannot be read.
/// A parent that started later than its child is a reused id (`Unresolved`); equal starts walk on.
///
/// With the `host` given, a walk that reaches the host's process (its id and its start) without
/// meeting an agent first is [`ChainResult::Unresolved`] too: an agent's root is below the host, so
/// it is met first, and a process of the host's tree that is in no agent is not the user's.
#[cfg_attr(
    all(windows, not(test)),
    allow(
        dead_code,
        reason = "Windows asks the agents' jobs, not the process tree; only the tests walk one there"
    )
)]
pub(crate) fn walk_chain(
    pid: u32,
    start: ProcStart,
    parent_of: &dyn Fn(u32) -> Result<(u32, ProcStart), ()>,
    roots: &[AgentRoot],
    host: Option<&HostProcess>,
) -> ChainResult {
    let (mut pid, mut start) = (pid, start);
    let mut steps = 0;
    loop {
        if pid <= 1 {
            return ChainResult::Root;
        }
        if let Some(root) = roots.iter().find(|r| r.pid == pid && r.start == start) {
            return ChainResult::Agent(root.id.clone());
        }
        if host.is_some_and(|host| host.is(pid, start)) {
            return ChainResult::Unresolved;
        }
        if steps == MAX_CHAIN_STEPS {
            return ChainResult::Unresolved;
        }
        let Ok(parent) = parent_of(pid) else {
            return ChainResult::Unresolved;
        };
        // A real parent started first: this id now belongs to a newer process.
        if parent.1 > start {
            return ChainResult::Unresolved;
        }
        (pid, start) = parent;
        steps += 1;
    }
}

/// Who the client of a connection is, from what the host read about its process.
///
/// `agent_token` is the secret the client sent in `hello`, and `app_exe` the desktop app next to
/// the host, as a real path; `None` when none is installed, and then no client is the verified app.
/// The checks run in this order:
///
/// 1. A remote client is refused, before any fact is read.
/// 2. The process id must not be 0 or 1: no client is the kernel or init. The process must be
///    alive, have started no later than the connection was accepted, and have a resolved tree.
/// 3. In an agent's tree it is that agent, or its hook for a `hook` client. A token must be that
///    agent's.
/// 4. Outside every agent's tree a token is refused. An outside claude is
///    [`Caller::OutsideAgent`], a hook is refused, and a `cli` or `app` client is the user. The
///    app is verified only when its program is `app_exe`.
///
/// # Errors
///
/// [`IdentityError`] for a remote client, and for whatever the facts do not prove.
pub(crate) fn resolve_caller(
    facts: &PeerFacts,
    client: ClientKind,
    agent_token: Option<&str>,
    app_exe: Option<&Path>,
    agents: &dyn AgentLookup,
) -> Result<Caller, IdentityError> {
    let hook = match client {
        ClientKind::Remote => return Err(IdentityError::Unsupported),
        ClientKind::Hook => true,
        ClientKind::App | ClientKind::Cli => false,
    };
    let started_in_time = facts.start.is_some_and(|start| start <= facts.accepted_at);
    if facts.pid <= 1 || !facts.alive || !started_in_time {
        return Err(IdentityError::Forbidden);
    }
    match &facts.chain {
        ChainResult::Unresolved => Err(IdentityError::Forbidden),
        ChainResult::Agent(id) => {
            if agent_token.is_some_and(|token| agents.by_token(token).as_ref() != Some(id)) {
                return Err(IdentityError::Forbidden);
            }
            // An agent the table does not know gets nothing, whatever the client.
            let Some(role) = agents.role(id.clone()) else {
                return Err(IdentityError::Forbidden);
            };
            let id = id.clone();
            Ok(if hook {
                Caller::Hook { agent: id }
            } else {
                Caller::Agent { id, role }
            })
        }
        ChainResult::Root if agent_token.is_some() => Err(IdentityError::Forbidden),
        ChainResult::Root if facts.outside_claude => Ok(Caller::OutsideAgent),
        ChainResult::Root if hook => Err(IdentityError::Forbidden),
        // No app and an unreadable program are both `None`, so the app has to be there.
        ChainResult::Root
            if client == ClientKind::App
                && app_exe.is_some_and(|app| facts.exe.as_deref() == Some(app)) =>
        {
            Ok(Caller::VerifiedApp)
        }
        ChainResult::Root => Ok(Caller::User),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// The desktop app next to the host.
    const APP: &str = "/opt/nika/nika-app";

    fn id(digit: &str) -> AgentId {
        AgentId::parse(&digit.repeat(16)).unwrap()
    }

    fn a() -> AgentId {
        id("1")
    }

    fn b() -> AgentId {
        id("2")
    }

    fn token_a() -> String {
        "11".repeat(32)
    }

    fn token_b() -> String {
        "22".repeat(32)
    }

    /// The agent table of the tests. It compares tokens plainly; E1.4's table does it in constant
    /// time.
    struct Table {
        tokens: Vec<(String, AgentId)>,
        roles: Vec<(AgentId, AgentRole)>,
    }

    impl AgentLookup for Table {
        fn by_token(&self, token: &str) -> Option<AgentId> {
            let found = self.tokens.iter().find(|(held, _)| held == token);
            found.map(|(_, id)| id.clone())
        }

        fn role(&self, id: AgentId) -> Option<AgentRole> {
            let found = self.roles.iter().find(|(known, _)| *known == id);
            found.map(|(_, role)| *role)
        }

        // The rule does not read the label: the identity stage does.
        fn label(&self, _: AgentId) -> Option<(ProjectKey, AgentName)> {
            None
        }
    }

    /// Agent A is an agent and agent B a sub-orchestrator, each with its token.
    fn table() -> Table {
        Table {
            tokens: vec![(token_a(), a()), (token_b(), b())],
            roles: vec![(a(), AgentRole::Agent), (b(), AgentRole::SubOrchestrator)],
        }
    }

    /// A live client that started before it was accepted, whose walk ended at `chain`.
    fn facts(chain: ChainResult) -> PeerFacts {
        PeerFacts {
            pid: 900,
            alive: true,
            start: Some(ProcStart(10)),
            accepted_at: ProcStart(20),
            chain,
            outside_claude: false,
            exe: None,
        }
    }

    fn root() -> PeerFacts {
        facts(ChainResult::Root)
    }

    fn agent(id: AgentId) -> PeerFacts {
        facts(ChainResult::Agent(id))
    }

    fn running(exe: &str, facts: PeerFacts) -> PeerFacts {
        PeerFacts {
            exe: Some(PathBuf::from(exe)),
            ..facts
        }
    }

    fn rc(
        facts: &PeerFacts,
        client: ClientKind,
        token: Option<&str>,
    ) -> Result<Caller, IdentityError> {
        resolve_caller(facts, client, token, Some(Path::new(APP)), &table())
    }

    fn as_agent(id: AgentId, role: AgentRole) -> Caller {
        Caller::Agent { id, role }
    }

    #[test]
    fn neg_s1_dead_reused_unresolvable_or_token_only_is_forbidden() {
        let token = token_a();
        for base in [root(), agent(a())] {
            assert!(rc(&base, ClientKind::Cli, None).is_ok(), "{base:?}");
            for bad in [
                PeerFacts {
                    alive: false,
                    ..base.clone()
                },
                // The pid was reused: this process started after the connection was accepted.
                PeerFacts {
                    start: Some(ProcStart(21)),
                    ..base.clone()
                },
                PeerFacts {
                    start: None,
                    ..base.clone()
                },
                PeerFacts {
                    chain: ChainResult::Unresolved,
                    ..base.clone()
                },
            ] {
                // A token does not make up for a pid that cannot be used.
                for token in [None, Some(token.as_str())] {
                    assert_eq!(
                        rc(&bad, ClientKind::Cli, token),
                        Err(IdentityError::Forbidden),
                        "{bad:?}, token: {}",
                        token.is_some()
                    );
                }
            }
        }
    }

    #[test]
    fn neg_peer_pid_0_or_1_is_forbidden() {
        // No client is the kernel or init: such an id is a peer that could not be read, or one
        // that another pid namespace hides.
        for pid in [0, 1] {
            for base in [root(), agent(a())] {
                let peer = PeerFacts { pid, ..base };
                for client in [ClientKind::App, ClientKind::Cli, ClientKind::Hook] {
                    assert_eq!(
                        rc(&peer, client, None),
                        Err(IdentityError::Forbidden),
                        "{pid} {client:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn pos_a_client_that_started_as_it_was_accepted_is_allowed() {
        let just_in_time = PeerFacts {
            start: Some(ProcStart(20)),
            ..root()
        };
        assert_eq!(rc(&just_in_time, ClientKind::Cli, None), Ok(Caller::User));
    }

    #[test]
    fn pos_root_chain_without_token_is_the_user() {
        assert_eq!(rc(&root(), ClientKind::Cli, None), Ok(Caller::User));
        assert_eq!(rc(&root(), ClientKind::App, None), Ok(Caller::User));
    }

    #[test]
    fn neg_root_chain_with_any_token_is_forbidden() {
        // An agent's own token, another one's and one that nobody has.
        for token in [token_a(), token_b(), "33".repeat(32)] {
            for client in [ClientKind::App, ClientKind::Cli, ClientKind::Hook] {
                assert_eq!(
                    rc(&root(), client, Some(&token)),
                    Err(IdentityError::Forbidden),
                    "{client:?}"
                );
            }
        }
        // Nor for an outside claude, which is a caller without a token.
        let outside = PeerFacts {
            outside_claude: true,
            ..root()
        };
        assert_eq!(
            rc(&outside, ClientKind::Cli, Some(&token_a())),
            Err(IdentityError::Forbidden)
        );
    }

    #[test]
    fn pos_agent_chain_without_token_is_that_agent() {
        assert_eq!(
            rc(&agent(a()), ClientKind::Cli, None),
            Ok(as_agent(a(), AgentRole::Agent))
        );
        assert_eq!(
            rc(&agent(b()), ClientKind::Cli, None),
            Ok(as_agent(b(), AgentRole::SubOrchestrator))
        );
    }

    #[test]
    fn pos_agent_chain_with_its_own_token() {
        assert_eq!(
            rc(&agent(a()), ClientKind::Cli, Some(&token_a())),
            Ok(as_agent(a(), AgentRole::Agent))
        );
    }

    #[test]
    fn neg_agent_chain_with_another_agents_token_is_forbidden() {
        for client in [ClientKind::App, ClientKind::Cli, ClientKind::Hook] {
            assert_eq!(
                rc(&agent(a()), client, Some(&token_b())),
                Err(IdentityError::Forbidden),
                "{client:?}"
            );
        }
    }

    #[test]
    fn neg_revoked_token_is_forbidden() {
        // Agent A ended: its token belongs to nobody.
        let ended = Table {
            tokens: vec![(token_b(), b())],
            ..table()
        };
        for token in [token_a(), "33".repeat(32)] {
            assert_eq!(
                resolve_caller(
                    &agent(a()),
                    ClientKind::Cli,
                    Some(&token),
                    Some(Path::new(APP)),
                    &ended
                ),
                Err(IdentityError::Forbidden)
            );
        }
    }

    #[test]
    fn neg_agent_chain_unknown_to_the_table_is_forbidden() {
        let gone = id("3");
        // The table still holds a token of agent 3, but no record of it.
        let token = "33".repeat(32);
        let holds_token = Table {
            tokens: vec![(token.clone(), gone.clone())],
            ..table()
        };
        for client in [ClientKind::App, ClientKind::Cli, ClientKind::Hook] {
            for token in [None, Some(token.as_str())] {
                assert_eq!(
                    resolve_caller(
                        &agent(gone.clone()),
                        client,
                        token,
                        Some(Path::new(APP)),
                        &holds_token
                    ),
                    Err(IdentityError::Forbidden),
                    "{client:?}"
                );
            }
        }
    }

    #[test]
    fn pos_hook_client_in_an_agent_chain_is_that_agents_hook() {
        let hook = Ok(Caller::Hook { agent: a() });
        assert_eq!(rc(&agent(a()), ClientKind::Hook, None), hook);
        assert_eq!(rc(&agent(a()), ClientKind::Hook, Some(&token_a())), hook);
    }

    #[test]
    fn neg_hook_client_outside_any_agent_is_forbidden() {
        assert_eq!(
            rc(&root(), ClientKind::Hook, None),
            Err(IdentityError::Forbidden)
        );
    }

    #[test]
    fn neg_remote_client_is_refused() {
        // Before any fact is read: a client that could not be resolved gets the same answer.
        let dead = PeerFacts {
            alive: false,
            chain: ChainResult::Unresolved,
            ..root()
        };
        for facts in [root(), agent(a()), dead] {
            assert_eq!(
                rc(&facts, ClientKind::Remote, None),
                Err(IdentityError::Unsupported),
                "{facts:?}"
            );
        }
        assert_eq!(
            rc(&agent(a()), ClientKind::Remote, Some(&token_a())),
            Err(IdentityError::Unsupported)
        );
    }

    #[test]
    fn neg_the_table_of_no_agents_knows_no_token_role_or_label() {
        assert_eq!(NoAgents.by_token(&token_a()), None);
        assert_eq!(NoAgents.role(a()), None);
        assert_eq!(NoAgents.label(a()), None);
        // So a client the walk took for an agent's gets nothing.
        for client in [ClientKind::App, ClientKind::Cli, ClientKind::Hook] {
            assert_eq!(
                resolve_caller(&agent(a()), client, None, None, &NoAgents),
                Err(IdentityError::Forbidden),
                "{client:?}"
            );
        }
    }

    #[test]
    fn pos_identity_errors_have_their_wire_code() {
        assert_eq!(IdentityError::Forbidden.code(), ErrorCode::Forbidden);
        assert_eq!(IdentityError::Unsupported.code(), ErrorCode::Unsupported);
    }

    #[test]
    fn pos_outside_claude_seam_maps_to_outside_agent() {
        let outside = PeerFacts {
            outside_claude: true,
            ..root()
        };
        // Before the client is looked at, so a hook or the app's program is no exception.
        for client in [ClientKind::App, ClientKind::Cli, ClientKind::Hook] {
            assert_eq!(
                rc(&running(APP, outside.clone()), client, None),
                Ok(Caller::OutsideAgent),
                "{client:?}"
            );
        }
    }

    #[test]
    fn neg_outside_claude_never_overrides_an_agent_chain() {
        let both = PeerFacts {
            outside_claude: true,
            ..agent(a())
        };
        assert_eq!(
            rc(&both, ClientKind::Cli, None),
            Ok(as_agent(a(), AgentRole::Agent))
        );
    }

    #[test]
    fn pos_app_client_running_the_app_exe_is_the_verified_app() {
        assert_eq!(
            rc(&running(APP, root()), ClientKind::App, None),
            Ok(Caller::VerifiedApp)
        );
    }

    #[test]
    fn neg_app_client_running_another_program_or_none_is_only_the_user() {
        for other in ["/opt/nika/nika", "/opt/other/nika-app", "/opt/nika"] {
            assert_eq!(
                rc(&running(other, root()), ClientKind::App, None),
                Ok(Caller::User),
                "{other}"
            );
        }
        assert_eq!(rc(&root(), ClientKind::App, None), Ok(Caller::User));
    }

    #[test]
    fn neg_no_app_exe_means_no_verified_app() {
        // No app is installed. Not even a client whose own program cannot be read is taken for it.
        for facts in [running(APP, root()), root()] {
            assert_eq!(
                resolve_caller(&facts, ClientKind::App, None, None, &table()),
                Ok(Caller::User),
                "{facts:?}"
            );
        }
    }

    #[test]
    fn neg_only_an_app_client_outside_every_agent_is_the_verified_app() {
        assert_eq!(
            rc(&running(APP, root()), ClientKind::Cli, None),
            Ok(Caller::User)
        );
        assert_eq!(
            rc(&running(APP, root()), ClientKind::Hook, None),
            Err(IdentityError::Forbidden)
        );
        assert_eq!(
            rc(&running(APP, agent(a())), ClientKind::App, None),
            Ok(as_agent(a(), AgentRole::Agent))
        );
    }

    /// The parents of a tree written as (process, its parent, when the parent started). Any other
    /// process cannot be read.
    fn tree(links: &[(u32, u32, u64)]) -> impl Fn(u32) -> Result<(u32, ProcStart), ()> + '_ {
        move |pid| {
            let link = links.iter().find(|(child, ..)| *child == pid);
            link.map(|&(_, parent, start)| (parent, ProcStart(start)))
                .ok_or(())
        }
    }

    fn agent_root(id: AgentId, pid: u32, start: u64) -> AgentRoot {
        AgentRoot {
            id,
            pid,
            start: ProcStart(start),
        }
    }

    #[test]
    fn pos_walk_finds_the_agent_root() {
        // 900 -> 800 -> 700 (agent A, started at 5) -> 1
        let parents = tree(&[(900, 800, 8), (800, 700, 5), (700, 1, 0)]);
        let roots = [agent_root(a(), 700, 5)];
        assert_eq!(
            walk_chain(900, ProcStart(9), &parents, &roots, None),
            ChainResult::Agent(a())
        );
        // The agent's own process is the agent.
        assert_eq!(
            walk_chain(700, ProcStart(5), &parents, &roots, None),
            ChainResult::Agent(a())
        );
    }

    #[test]
    fn pos_walk_stops_at_the_nearest_agent() {
        let parents = tree(&[(900, 800, 8), (800, 700, 5), (700, 1, 0)]);
        let roots = [agent_root(a(), 700, 5), agent_root(b(), 800, 8)];
        assert_eq!(
            walk_chain(900, ProcStart(9), &parents, &roots, None),
            ChainResult::Agent(b())
        );
    }

    #[test]
    fn neg_same_pid_other_start_is_not_the_agent() {
        let parents = tree(&[(900, 800, 8), (800, 700, 6), (700, 1, 0)]);
        let roots = [agent_root(a(), 700, 5)];
        assert_eq!(
            walk_chain(900, ProcStart(9), &parents, &roots, None),
            ChainResult::Root
        );
        // The client's own start counts too.
        assert_eq!(
            walk_chain(700, ProcStart(6), &parents, &roots, None),
            ChainResult::Root
        );
        // Nor does the start alone make a process the agent's.
        let elsewhere = [agent_root(a(), 750, 6)];
        assert_eq!(
            walk_chain(900, ProcStart(9), &parents, &elsewhere, None),
            ChainResult::Root
        );
    }

    #[test]
    fn neg_walk_stops_at_64_steps_and_on_a_loop() {
        let reads = Cell::new(0);
        // A line down to pid 1, and one with no end.
        let line = |pid: u32| -> Result<(u32, ProcStart), ()> {
            reads.set(reads.get() + 1);
            Ok((pid - 1, ProcStart(1)))
        };
        let endless = |pid: u32| -> Result<(u32, ProcStart), ()> {
            reads.set(reads.get() + 1);
            Ok((pid + 1, ProcStart(1)))
        };
        // 65 processes above pid 1: one step too many.
        assert_eq!(
            walk_chain(66, ProcStart(1), &line, &[], None),
            ChainResult::Unresolved
        );
        assert_eq!(reads.replace(0), MAX_CHAIN_STEPS);
        assert_eq!(
            walk_chain(1000, ProcStart(1), &endless, &[], None),
            ChainResult::Unresolved
        );
        assert_eq!(reads.get(), MAX_CHAIN_STEPS);
        // 900 -> 800 -> 900, all started in one tick, so only the limit ends the loop.
        let loop_of_two = tree(&[(900, 800, 9), (800, 900, 9)]);
        assert_eq!(
            walk_chain(900, ProcStart(9), &loop_of_two, &[], None),
            ChainResult::Unresolved
        );
    }

    #[test]
    fn neg_parent_younger_than_its_child_is_unresolved() {
        // 900 started at 10, its parent 800 at 11: the parent's id was reused during the walk.
        let parents = tree(&[(900, 800, 11), (800, 1, 0)]);
        assert_eq!(
            walk_chain(900, ProcStart(10), &parents, &[], None),
            ChainResult::Unresolved
        );
        // Not even when the younger process is an agent's.
        let roots = [agent_root(a(), 800, 11)];
        assert_eq!(
            walk_chain(900, ProcStart(10), &parents, &roots, None),
            ChainResult::Unresolved
        );
        // A later step: 700 is younger than 800, though older than the client.
        let later = tree(&[(900, 800, 8), (800, 700, 9), (700, 1, 0)]);
        assert_eq!(
            walk_chain(900, ProcStart(10), &later, &[], None),
            ChainResult::Unresolved
        );
    }

    #[test]
    fn pos_parent_started_in_the_same_tick_is_followed() {
        let parents = tree(&[(900, 800, 10), (800, 700, 10), (700, 1, 0)]);
        let roots = [agent_root(a(), 700, 10)];
        assert_eq!(
            walk_chain(900, ProcStart(10), &parents, &roots, None),
            ChainResult::Agent(a())
        );
    }

    #[test]
    fn pos_walk_resolves_a_chain_of_exactly_64_steps() {
        let line = |pid: u32| -> Result<(u32, ProcStart), ()> { Ok((pid - 1, ProcStart(1))) };
        assert_eq!(
            walk_chain(65, ProcStart(1), &line, &[], None),
            ChainResult::Root
        );
        // An agent that the last step reaches is still found.
        let roots = [agent_root(a(), 2, 1)];
        assert_eq!(
            walk_chain(66, ProcStart(1), &line, &roots, None),
            ChainResult::Agent(a())
        );
    }

    #[test]
    fn neg_walk_lookup_error_is_unresolved() {
        // Process 800 cannot be read, and neither can the parent of 700.
        let parents = tree(&[(900, 800, 8)]);
        for pid in [900, 700] {
            assert_eq!(
                walk_chain(pid, ProcStart(9), &parents, &[], None),
                ChainResult::Unresolved,
                "{pid}"
            );
        }
    }

    #[test]
    fn pos_walk_reaching_pid_1_or_0_is_root() {
        for top in [0, 1] {
            let parents = |pid: u32| -> Result<(u32, ProcStart), ()> {
                match pid {
                    900 => Ok((800, ProcStart(8))),
                    800 => Ok((top, ProcStart(0))),
                    _ => Err(()),
                }
            };
            assert_eq!(
                walk_chain(900, ProcStart(9), &parents, &[], None),
                ChainResult::Root,
                "{top}"
            );
            // The walk never asks for the parent of pid 1 or 0.
            assert_eq!(
                walk_chain(top, ProcStart(0), &parents, &[], None),
                ChainResult::Root,
                "{top}"
            );
        }
    }

    /// The host: process 500, started at 4.
    fn host() -> HostProcess {
        HostProcess {
            pid: 500,
            start: Some(ProcStart(4)),
        }
    }

    #[test]
    fn neg_chain_through_the_host_without_an_agent_is_unresolved() {
        // 900 -> 800 -> 500 (the host) -> 1: a process of the host's own tree that no agent holds.
        let parents = tree(&[(900, 800, 8), (800, 500, 4), (500, 1, 0)]);
        assert_eq!(
            walk_chain(900, ProcStart(9), &parents, &[], Some(&host())),
            ChainResult::Unresolved
        );
        // A client that is the host's own process is in its tree too.
        assert_eq!(
            walk_chain(500, ProcStart(4), &parents, &[], Some(&host())),
            ChainResult::Unresolved
        );
        // A root of an agent that is not on the way changes nothing.
        let elsewhere = [agent_root(a(), 700, 5)];
        assert_eq!(
            walk_chain(900, ProcStart(9), &parents, &elsewhere, Some(&host())),
            ChainResult::Unresolved
        );
    }

    #[test]
    fn pos_an_agent_below_the_host_is_found_before_the_host() {
        // 900 -> 800 (agent A) -> 500 (the host): the agent is met first.
        let parents = tree(&[(900, 800, 8), (800, 500, 4), (500, 1, 0)]);
        let roots = [agent_root(a(), 800, 8)];
        assert_eq!(
            walk_chain(900, ProcStart(9), &parents, &roots, Some(&host())),
            ChainResult::Agent(a())
        );
    }

    #[test]
    fn pos_a_chain_that_does_not_meet_the_host_is_root_with_or_without_one() {
        // 900 -> 800 -> 1: nothing of the host's tree.
        let parents = tree(&[(900, 800, 8), (800, 1, 0)]);
        for host in [Some(host()), None] {
            assert_eq!(
                walk_chain(900, ProcStart(9), &parents, &[], host.as_ref()),
                ChainResult::Root
            );
        }
    }

    #[test]
    fn neg_the_host_is_named_by_its_id_and_its_start_together() {
        // A process with the host's id and another start is not the host: the id was reused.
        let parents = tree(&[(900, 800, 8), (800, 500, 3), (500, 1, 0)]);
        assert_eq!(
            walk_chain(900, ProcStart(9), &parents, &[], Some(&host())),
            ChainResult::Root
        );
    }

    #[test]
    fn neg_a_host_whose_start_is_unknown_is_named_by_its_id_alone() {
        // The start of the host could not be read: refusing more is the only safe way to be wrong.
        let unknown = HostProcess {
            pid: 500,
            start: None,
        };
        let parents = tree(&[(900, 800, 8), (800, 500, 3), (500, 1, 0)]);
        assert_eq!(
            walk_chain(900, ProcStart(9), &parents, &[], Some(&unknown)),
            ChainResult::Unresolved
        );
    }
}
