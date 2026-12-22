//! Tests of the OS adapter. The ones with real processes run on the OS they are built for: macOS
//! locally, Linux and Windows in CI. The walk over a fake reader and the choice among jobs run
//! everywhere.
//!
//! A helper is this test binary run again on [`helper_runs_a_role`], which takes its role from
//! the environment. No test sleeps: a helper says when it is ready, and blocks on its stdin
//! until the test closes the pipe.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Write};
#[cfg(windows)]
use std::os::windows::io::AsHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
#[cfg(windows)]
use std::sync::Arc;

use nika_kernel::ids::AgentId;
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::ClientKind;
use nika_platform::channel::{Accepted, Conn, Endpoint, Listener};
use nika_platform::procinfo::{self, ProcError};
#[cfg(windows)]
use nika_platform::procinfo::{JobHandle, ProcessHandle};
#[cfg(windows)]
use nika_platform::rand::random_bytes;
use nika_platform::testing::TempDir;
#[cfg(unix)]
use nika_platform::{private_fs::ensure_private_dir, user::current_owner};

use super::{HostJob, OsPeerIdentity, job_chain, job_facts, parents_of, peer_chain, with_host_job};
use crate::features::sessions::domain::identity::{
    AcceptedView, AgentRoot, ChainResult, HostProcess, IdentityError, NoAgents, PeerFacts,
    PeerIdentity, resolve_caller,
};
#[cfg(windows)]
use crate::features::sessions::domain::runtime::ExitObserver;
use crate::shared::caller::Caller;

/// Set only by the tests that start a helper, so a plain `--ignored` run does nothing.
const ROLE_VAR: &str = "NIKA_PEER_HELPER";
/// Where a helper connects.
const ENDPOINT_VAR: &str = "NIKA_PEER_ENDPOINT";
/// What a helper writes before what it says, so it is told apart from libtest's own lines.
const SAY: &str = "peer-helper: ";

/// The helper process's entry point. Started by [`helper_command`] only.
#[test]
#[ignore = "helper process of the peer tests, started by them with NIKA_PEER_HELPER set"]
fn helper_runs_a_role() {
    let Some(role) = std::env::var_os(ROLE_VAR) else {
        return;
    };
    let endpoint = std::env::var_os(ENDPOINT_VAR).unwrap();
    match role.to_str() {
        // Stays until its stdin closes.
        Some("wait") => {
            say("ready");
            until_stdin_closes();
        }
        // Connects, says its process id, and stays until its stdin closes.
        Some("connect") => {
            #[cfg(unix)]
            let endpoint = Endpoint::Unix(endpoint.into());
            #[cfg(windows)]
            let endpoint = Endpoint::Pipe(endpoint.into_string().unwrap());
            let _conn = Conn::connect(&endpoint).unwrap();
            say(&format!("connected {}", std::process::id()));
            until_stdin_closes();
        }
        // Waits to be told "go", then starts a "connect" helper that shares its pipes.
        Some("parent") => {
            say("ready");
            let mut go = String::new();
            std::io::stdin().read_line(&mut go).unwrap();
            assert_eq!(go.trim_end(), "go");
            let mut child = helper_command("connect", &endpoint).spawn().unwrap();
            assert!(child.wait().unwrap().success());
        }
        _ => panic!("unknown role {role:?}"),
    }
}

fn say(what: &str) {
    writeln!(std::io::stdout(), "{SAY}{what}").unwrap();
}

fn until_stdin_closes() {
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
}

/// A helper of the role `role`, with no environment but what it needs. Its pipes are this
/// process's unless the caller sets them.
fn helper_command(role: &str, endpoint: &OsStr) -> Command {
    // `nika_host::features::…` becomes `features::…`, the name libtest knows.
    let (_, module) = module_path!().split_once("::").unwrap();
    let name = format!("{module}::helper_runs_a_role");
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--ignored", "--exact", &name, "--nocapture"])
        .env_clear()
        .env(ROLE_VAR, role)
        .env(ENDPOINT_VAR, endpoint);
    // A Windows process started with no environment at all may fail to load its libraries.
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    command
}

/// A test's own place to listen: a folder of its own with a socket in it (Unix), or a pipe name
/// of its own (Windows).
struct Place {
    _tmp: TempDir,
    endpoint: Endpoint,
    /// The endpoint as a helper reads it from its environment.
    text: OsString,
}

impl Place {
    fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        #[cfg(unix)]
        let (endpoint, text) = {
            let run = tmp.path().join("run");
            ensure_private_dir(&run, &current_owner().unwrap()).unwrap();
            let socket = run.join("host.sock");
            (Endpoint::Unix(socket.clone()), socket.into_os_string())
        };
        #[cfg(windows)]
        let (endpoint, text) = {
            let random = u64::from_be_bytes(random_bytes::<8>().unwrap());
            let name = format!(r"\\.\pipe\nika-test-{random:016x}");
            (Endpoint::Pipe(name.clone()), OsString::from(name))
        };
        Self {
            _tmp: tmp,
            endpoint,
            text,
        }
    }
}

/// A helper process and the pipes to it. Dropping it closes its stdin and waits for it, so no
/// failure leaves one behind.
struct Helper {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl Helper {
    fn start(role: &str, place: &Place) -> Self {
        let mut child = helper_command(role, &place.text)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
        }
    }

    /// Waits until the helper, or one it started, says `word`, and gives what follows it.
    fn heard(&mut self, word: &str) -> String {
        let mut seen = String::new();
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).unwrap();
            assert!(
                read > 0,
                "the helper ended before it said {word:?}; its output: {seen:?}"
            );
            let said = line
                .split_once(SAY)
                .and_then(|(_, said)| said.trim_end().strip_prefix(word));
            if let Some(rest) = said {
                return rest.trim().to_owned();
            }
            seen.push_str(&line);
        }
    }

    fn tell(&mut self, line: &str) {
        writeln!(self.stdin.as_mut().unwrap(), "{line}").unwrap();
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Lets the helper end and waits for it.
    fn finish(&mut self) {
        self.stdin = None;
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stdin = None;
        let _ = self.child.wait();
    }
}

/// Who the rule says a `cli` client with these facts is.
fn caller(facts: &PeerFacts) -> Result<Caller, IdentityError> {
    resolve_caller(
        facts,
        ClientKind::Cli,
        None,
        Some(Path::new("/nika-app")),
        &NoAgents,
    )
}

/// What the adapter says of the client of `accepted`, as the host asks it.
fn facts_of(identity: &OsPeerIdentity, accepted: &Accepted, roots: &[AgentRoot]) -> PeerFacts {
    identity.facts(&view_of(accepted), roots)
}

/// What the host hands the adapter for a connection: what the pin of its accept says.
fn view_of(accepted: &Accepted) -> AcceptedView {
    AcceptedView {
        pid: accepted.peer.pid,
        at: accepted.at,
        start: accepted.pin.start(),
        exe: accepted.pin.verified_program(accepted.at),
    }
}

#[test]
fn neg_exe_is_read_from_the_pinned_process_not_by_pid() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let _client = Conn::connect(&place.endpoint).unwrap();
    let accepted = listener.accept().unwrap();
    // The pin's answer, made to differ from what a read by the id would give (E1.3 Minor 8).
    let mut view = view_of(&accepted);
    view.exe = Some(PathBuf::from("/what-the-pin-read"));

    let found = OsPeerIdentity::default().facts(&view, &[]);

    assert_eq!(found.exe, Some(PathBuf::from("/what-the-pin-read")));
}

#[test]
fn neg_a_walk_that_reads_another_start_than_the_pin_is_unresolved() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let _client = Conn::connect(&place.endpoint).unwrap();
    let accepted = listener.accept().unwrap();
    // As if the id belonged to another process now than at the accept.
    let mut view = view_of(&accepted);
    assert!(view.start.is_some(), "the pin read no start");
    view.start = view.start.map(|start| ProcStart(start.0 - 1));

    let found = OsPeerIdentity::default().facts(&view, &[]);

    assert_eq!(found.chain, ChainResult::Unresolved);
    assert!(!found.alive, "{found:?}");
}

fn agent(digit: &str, pid: u32, start: ProcStart) -> AgentRoot {
    AgentRoot {
        id: AgentId::parse(&digit.repeat(16)).unwrap(),
        pid,
        start,
    }
}

/// The root of an agent whose first process is `pid`. Its start comes from the reader and the
/// clock the walk uses (`start_time` reads what `parent_and_start` reads), as E1.4 must.
fn root_of(pid: u32) -> AgentRoot {
    agent("1", pid, procinfo::start_time(pid).unwrap())
}

/// Puts `process` in the job of the agent `root`, as the PTY adapter does.
#[cfg(windows)]
fn enter_a_job(identity: &OsPeerIdentity, root: &AgentRoot, process: &Helper) {
    let job = JobHandle::create().unwrap();
    let handle = ProcessHandle::duplicate(process.child.as_handle()).unwrap();
    job.assign(&handle).unwrap();
    identity.jobs().insert(root.id.clone(), Arc::new(job));
}

#[test]
fn pos_this_process_is_alive_with_a_root_chain() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let _client = Conn::connect(&place.endpoint).unwrap();
    let accepted = listener.accept().unwrap();
    let me = std::process::id();

    let found = facts_of(&OsPeerIdentity::default(), &accepted, &[]);

    assert_eq!(found.pid, me);
    assert!(found.alive, "{found:?}");
    assert_eq!(found.start, procinfo::start_time(me).ok());
    assert_eq!(found.accepted_at, accepted.at);
    assert!(found.start.unwrap() <= found.accepted_at, "{found:?}");
    assert_eq!(found.chain, ChainResult::Root);
    assert!(!found.outside_claude);
    assert_eq!(found.exe, procinfo::own_exe_realpath().ok());
    assert_eq!(caller(&found), Ok(Caller::User));
}

/// A client in the host's own process, read as the host's adapter reads it: the tree it is in
/// reaches the host at once, and no agent holds it. Unix only: Windows asks the host's job.
#[cfg(unix)]
#[test]
fn neg_a_client_in_the_hosts_own_process_is_unresolved_once_the_adapter_is_the_hosts() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let _client = Conn::connect(&place.endpoint).unwrap();
    let accepted = listener.accept().unwrap();

    let found = facts_of(&OsPeerIdentity::for_host(), &accepted, &[]);

    assert!(found.alive, "{found:?}");
    assert_eq!(found.chain, ChainResult::Unresolved);
    assert_eq!(caller(&found), Err(IdentityError::Forbidden));
}

/// A process this process started, which no agent holds, is the host's own and not the user's. When
/// an agent's root names it, it is that agent's. Unix only.
#[cfg(unix)]
#[test]
fn neg_a_process_the_host_started_is_unresolved_unless_an_agent_holds_it() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let identity = OsPeerIdentity::for_host();
    let mut client = Helper::start("connect", &place);
    client.heard("connected");
    let accepted = listener.accept().unwrap();

    let no_agent_holds_it = facts_of(&identity, &accepted, &[]);
    let root = root_of(client.pid());
    let an_agent_holds_it = facts_of(&identity, &accepted, std::slice::from_ref(&root));

    assert_eq!(no_agent_holds_it.chain, ChainResult::Unresolved);
    assert_eq!(an_agent_holds_it.chain, ChainResult::Agent(root.id));
}

#[test]
fn pos_a_grandchild_maps_to_its_agent_root() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let identity = OsPeerIdentity::default();
    // The agent's first process. It starts its child only when told, so that on Windows it is
    // in the agent's job first and the child is born into it. Its root's start comes from the
    // same reader and clock as the walk's starts (`root_of`), or the two would never match.
    let mut first = Helper::start("parent", &place);
    first.heard("ready");
    let root = root_of(first.pid());
    #[cfg(windows)]
    enter_a_job(&identity, &root, &first);
    first.tell("go");
    let grandchild: u32 = first.heard("connected").parse().unwrap();
    let accepted = listener.accept().unwrap();
    assert_eq!(accepted.peer.pid, grandchild);
    assert_ne!(grandchild, first.pid());

    let found = facts_of(&identity, &accepted, std::slice::from_ref(&root));

    assert!(found.alive, "{found:?}");
    assert_eq!(found.chain, ChainResult::Agent(root.id));
}

#[test]
fn neg_connect_then_exit_is_not_alive() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let mut client = Helper::start("connect", &place);
    client.heard("connected");
    let accepted = listener.accept().unwrap();
    client.finish();

    // On Windows `accepted.process` keeps the id from another process; on Unix a reuse in this
    // moment is not expected.
    let found = facts_of(&OsPeerIdentity::default(), &accepted, &[]);

    assert!(!found.alive, "{found:?}");
    assert_eq!(found.start, None);
    assert_eq!(found.exe, None);
    assert_eq!(found.chain, ChainResult::Unresolved);
    assert_eq!(caller(&found), Err(IdentityError::Forbidden));
}

#[test]
fn neg_unrelated_process_is_not_mapped_to_a_root() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let identity = OsPeerIdentity::default();
    // An agent's process that is no parent of the client.
    let mut other = Helper::start("wait", &place);
    other.heard("ready");
    let root = root_of(other.pid());
    #[cfg(windows)]
    enter_a_job(&identity, &root, &other);
    let mut client = Helper::start("connect", &place);
    client.heard("connected");
    let accepted = listener.accept().unwrap();

    let found = facts_of(&identity, &accepted, std::slice::from_ref(&root));

    assert!(found.alive, "{found:?}");
    assert_eq!(found.chain, ChainResult::Root);
}

/// A reader over (process, parent, start) rows that counts each process's reads.
struct Table {
    rows: Vec<(u32, u32, u64)>,
    reads: RefCell<HashMap<u32, usize>>,
}

impl Table {
    fn new(rows: &[(u32, u32, u64)]) -> Self {
        Self {
            rows: rows.to_vec(),
            reads: RefCell::default(),
        }
    }

    fn read(&self, pid: u32) -> Result<(u32, ProcStart), ProcError> {
        *self.reads.borrow_mut().entry(pid).or_default() += 1;
        self.rows
            .iter()
            .find(|(known, ..)| *known == pid)
            .map(|&(_, parent, start)| (parent, ProcStart(start)))
            .ok_or(ProcError::Gone)
    }
}

/// 900 is a child of 800, a child of 700, a child of pid 1.
const LINE: [(u32, u32, u64); 3] = [(900, 800, 30), (800, 700, 20), (700, 1, 10)];

#[test]
fn pos_each_process_is_read_once_per_walk() {
    let to_an_agent = vec![agent("1", 700, ProcStart(10))];
    let id = to_an_agent[0].id.clone();
    for (roots, end) in [
        (to_an_agent, ChainResult::Agent(id)),
        // To the top: pid 1 is not read.
        (Vec::new(), ChainResult::Root),
    ] {
        let table = Table::new(&LINE);
        let walked = peer_chain(900, &|pid| table.read(pid), &roots, None);
        assert_eq!(walked, (Some(ProcStart(30)), end));
        let once = HashMap::from([(900, 1), (800, 1), (700, 1)]);
        assert_eq!(table.reads.into_inner(), once);
    }
}

#[test]
fn pos_a_client_that_is_the_agents_first_process_is_that_agent() {
    // No walk is needed: the client's own id and start are the root's. Not the user.
    let roots = [agent("1", 700, ProcStart(10))];
    let table = Table::new(&LINE);
    assert_eq!(
        peer_chain(700, &|pid| table.read(pid), &roots, None),
        (Some(ProcStart(10)), ChainResult::Agent(roots[0].id.clone()))
    );
}

#[test]
fn neg_a_process_that_changes_between_reads_is_not_followed() {
    // The id 800 is reused after its first read: a second read of it would say that its parent
    // is the agent's process. The walk keeps to the one read, so it never sees that.
    let reads = RefCell::new(0);
    let read = |pid: u32| match pid {
        900 => Ok((800, ProcStart(30))),
        800 => {
            *reads.borrow_mut() += 1;
            if *reads.borrow() == 1 {
                Ok((1, ProcStart(20)))
            } else {
                Ok((700, ProcStart(25)))
            }
        }
        700 => Ok((1, ProcStart(10))),
        _ => Err(ProcError::Gone),
    };
    let walked = peer_chain(900, &read, &[agent("1", 700, ProcStart(10))], None);
    assert_eq!(walked, (Some(ProcStart(30)), ChainResult::Root));
}

#[test]
fn neg_a_parent_younger_than_the_client_is_unresolved() {
    // 800 started after its child: the parent's id belongs to a newer process now.
    let table = Table::new(&[(900, 800, 30), (800, 700, 31), (700, 1, 10)]);
    let walked = peer_chain(
        900,
        &|pid| table.read(pid),
        &[agent("1", 700, ProcStart(10))],
        None,
    );
    assert_eq!(walked, (Some(ProcStart(30)), ChainResult::Unresolved));
}

#[test]
fn neg_a_process_that_cannot_be_read_leaves_the_walk_unresolved() {
    let table = Table::new(&[(900, 800, 30)]);
    // Its parent cannot be read: the client's own start is still known.
    assert_eq!(
        peer_chain(900, &|pid| table.read(pid), &[], None),
        (Some(ProcStart(30)), ChainResult::Unresolved)
    );
    // The client cannot be read at all.
    assert_eq!(
        peer_chain(901, &|pid| table.read(pid), &[], None),
        (None, ChainResult::Unresolved)
    );
}

/// The host of the `LINE` tree: process 800, started at 20.
fn host_800() -> HostProcess {
    HostProcess {
        pid: 800,
        start: Some(ProcStart(20)),
    }
}

#[test]
fn neg_chain_through_the_host_without_an_agent_is_unresolved_for_the_adapter() {
    // 900 -> 800 (the host) -> 700 -> 1, and no agent below the host.
    let table = Table::new(&LINE);
    let walked = peer_chain(900, &|pid| table.read(pid), &[], Some(&host_800()));
    assert_eq!(walked, (Some(ProcStart(30)), ChainResult::Unresolved));
}

#[test]
fn pos_an_agent_below_the_host_still_resolves_to_the_agent() {
    // The client is the agent's own process, and the host is above it: the agent is met first.
    let table = Table::new(&LINE);
    let roots = [agent("1", 900, ProcStart(30))];
    let walked = peer_chain(900, &|pid| table.read(pid), &roots, Some(&host_800()));
    assert_eq!(
        walked,
        (Some(ProcStart(30)), ChainResult::Agent(roots[0].id.clone()))
    );
}

#[test]
fn pos_a_chain_outside_the_host_is_root_though_the_host_is_known() {
    // The host is a process the chain never meets.
    let table = Table::new(&LINE);
    let elsewhere = HostProcess {
        pid: 5000,
        start: Some(ProcStart(1)),
    };
    let walked = peer_chain(900, &|pid| table.read(pid), &[], Some(&elsewhere));
    assert_eq!(walked, (Some(ProcStart(30)), ChainResult::Root));
}

#[test]
fn neg_the_parent_of_a_process_the_walk_did_not_reach_is_not_given() {
    let table = Table::new(&LINE);
    let read = |pid| table.read(pid);
    let parents = parents_of(900, 800, &read);
    // 900 is the process whose parent is known: not 700, which was not read at all.
    assert_eq!(parents(700), Err(()));
    assert_eq!(parents(900), Ok((800, ProcStart(20))));
    // The walk is at 800 now.
    assert_eq!(parents(900), Err(()));
    assert_eq!(parents(800), Ok((700, ProcStart(10))));
}

#[test]
fn pos_a_client_that_stays_keeps_what_its_job_said() {
    let agent = ChainResult::Agent(AgentId::from_bytes([0x11; 8]));
    assert_eq!(
        job_facts(|| agent.clone(), || Ok(ProcStart(30))),
        (Some(ProcStart(30)), agent.clone())
    );
}

#[test]
fn neg_a_client_that_exits_between_the_two_reads_is_not_alive() {
    // The client exits right after the first of the two reads, whichever that is. An exited
    // process may be in no job any more: asked then, the jobs say it is nobody's.
    let exited = Cell::new(false);
    let found = job_facts(
        || {
            if exited.replace(true) {
                ChainResult::Root
            } else {
                ChainResult::Agent(AgentId::from_bytes([0x11; 8]))
            }
        },
        || {
            if exited.replace(true) {
                Err(ProcError::Gone)
            } else {
                Ok(ProcStart(30))
            }
        },
    );
    // Never alive and outside every job, which would be the user.
    assert_eq!(found, (None, ChainResult::Unresolved));
}

/// A member of an agent's job that has exited, its handle still held so its id is not reused.
/// Windows only, so only CI runs it.
#[cfg(windows)]
#[test]
fn neg_a_job_member_that_exited_is_never_the_user() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let identity = OsPeerIdentity::default();
    let mut client = Helper::start("connect", &place);
    let root = agent("1", client.pid(), ProcStart(0));
    enter_a_job(&identity, &root, &client);
    client.heard("connected");
    let accepted = listener.accept().unwrap();
    let _held = ProcessHandle::duplicate(client.child.as_handle()).unwrap();
    client.finish();

    let found = facts_of(&identity, &accepted, std::slice::from_ref(&root));

    assert!(!found.alive, "{found:?}");
    assert_eq!(caller(&found), Err(IdentityError::Forbidden));
}

/// An agent that has ended has no job in the registry any more: its job is let go (and with it,
/// once the last handle is, whatever still runs in it), and a client that is in it is no longer
/// named as that agent's. A root that is still listed with no job leaves every client unresolved,
/// so such a client is nobody's. Windows only, so only CI runs it.
#[cfg(windows)]
#[test]
fn neg_ended_agent_job_resolves_nobody() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let identity = OsPeerIdentity::default();
    let mut client = Helper::start("connect", &place);
    let root = agent("1", client.pid(), ProcStart(0));
    enter_a_job(&identity, &root, &client);
    client.heard("connected");
    let accepted = listener.accept().unwrap();
    let roots = std::slice::from_ref(&root);
    let known = facts_of(&identity, &accepted, roots);
    assert_eq!(known.chain, ChainResult::Agent(root.id.clone()));

    // An agent that was never recorded ending is nothing to it.
    identity.jobs().exited(&AgentId::from_bytes([9; 8]));
    assert_eq!(
        facts_of(&identity, &accepted, roots).chain,
        known.chain,
        "another agent's end leaves this job"
    );

    identity.jobs().exited(&root.id);

    let found = facts_of(&identity, &accepted, roots);
    assert_eq!(found.chain, ChainResult::Unresolved);
    assert_eq!(caller(&found), Err(IdentityError::Forbidden));
}

/// Two agents, whose processes are 700 and 800.
fn two_agents() -> [AgentRoot; 2] {
    [
        agent("1", 700, ProcStart(10)),
        agent("2", 800, ProcStart(20)),
    ]
}

#[test]
fn pos_a_client_is_the_agent_whose_job_holds_it() {
    let roots = two_agents();
    for root in &roots {
        assert_eq!(
            job_chain(&roots, &|asked| Some(asked.pid == root.pid)),
            ChainResult::Agent(root.id.clone())
        );
    }
    assert_eq!(job_chain(&roots, &|_| Some(false)), ChainResult::Root);
    assert_eq!(job_chain(&[], &|_| None), ChainResult::Root);
}

#[test]
fn neg_a_job_that_cannot_be_asked_or_two_jobs_leave_it_unresolved() {
    let roots = two_agents();
    // An agent with no job, or one the OS does not answer for: the client may be in it, also
    // when another agent's job holds the client or none does.
    for other in [false, true] {
        for unknown in [700, 800] {
            assert_eq!(
                job_chain(&roots, &|asked| (asked.pid != unknown).then_some(other)),
                ChainResult::Unresolved,
                "{unknown} {other}"
            );
        }
    }
    // In two agents' jobs: either could be its agent.
    assert_eq!(job_chain(&roots, &|_| Some(true)), ChainResult::Unresolved);
}

#[test]
fn neg_peer_in_the_host_job_but_no_agent_job_is_unresolved() {
    let roots = two_agents();
    // No agent's job holds the client, so the agents' jobs alone would call it the user's.
    let outside = job_chain(&roots, &|_| Some(false));
    assert_eq!(outside, ChainResult::Root);

    // The host's job holds it: a process an agent started before it was in its job (the PTY
    // adapter cannot start one suspended), so it is not the user's. A host job that cannot be
    // asked leaves it the same.
    for host in [HostJob::Holds, HostJob::Unknown] {
        assert_eq!(
            with_host_job(outside.clone(), || host),
            ChainResult::Unresolved,
            "{host:?}"
        );
    }
}

#[test]
fn neg_the_host_job_changes_nothing_for_a_client_an_agent_job_holds_or_that_is_unresolved() {
    let roots = two_agents();
    let agent = job_chain(&roots, &|asked| Some(asked.pid == 800));
    assert_eq!(agent, ChainResult::Agent(roots[1].id.clone()));
    for host in [
        HostJob::NoJob,
        HostJob::Holds,
        HostJob::DoesNotHold,
        HostJob::Unknown,
    ] {
        // Agents' jobs are inside the host's, so the host's job holds an agent's client too.
        assert_eq!(with_host_job(agent.clone(), || host), agent, "{host:?}");
        assert_eq!(
            with_host_job(ChainResult::Unresolved, || host),
            ChainResult::Unresolved,
            "{host:?}"
        );
    }
}

#[test]
fn pos_peer_in_no_job_at_all_is_root() {
    let roots = two_agents();
    let outside = job_chain(&roots, &|_| Some(false));

    // The host's job does not hold it, or the host has none (a host not started by `run`).
    for host in [HostJob::DoesNotHold, HostJob::NoJob] {
        assert_eq!(
            with_host_job(outside.clone(), || host),
            ChainResult::Root,
            "{host:?}"
        );
    }
}

#[test]
fn pos_the_host_job_is_asked_only_when_the_agents_jobs_leave_it_open() {
    let asked = Cell::new(0);
    let ask = || {
        asked.set(asked.get() + 1);
        HostJob::DoesNotHold
    };

    with_host_job(ChainResult::Agent(AgentId::from_bytes([0x11; 8])), ask);
    with_host_job(ChainResult::Unresolved, ask);
    assert_eq!(asked.get(), 0);

    assert_eq!(with_host_job(ChainResult::Root, ask), ChainResult::Root);
    assert_eq!(asked.get(), 1);
}

/// Puts `process` in `job`, which stands for the host's.
#[cfg(windows)]
fn enter_host_job(identity: &OsPeerIdentity, job: JobHandle, process: &Helper) {
    let handle = ProcessHandle::duplicate(process.child.as_handle()).unwrap();
    job.assign(&handle).unwrap();
    identity.jobs().set_host_job(Arc::new(job));
}

/// A client the host's job holds and no agent's job does is nobody's: not the user's. Windows
/// only, so only CI runs it.
#[cfg(windows)]
#[test]
fn neg_a_client_in_the_host_job_but_in_no_agent_job_is_unresolved() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let identity = OsPeerIdentity::default();
    let mut client = Helper::start("connect", &place);
    enter_host_job(&identity, JobHandle::create().unwrap(), &client);
    client.heard("connected");
    let accepted = listener.accept().unwrap();

    let found = facts_of(&identity, &accepted, &[]);

    assert!(found.alive, "{found:?}");
    assert_eq!(found.chain, ChainResult::Unresolved);
    assert_eq!(caller(&found), Err(IdentityError::Forbidden));
}

/// A client outside the host's job and every agent's is the user. Windows only, so only CI runs
/// it.
#[cfg(windows)]
#[test]
fn pos_a_client_outside_the_host_job_is_the_user() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let identity = OsPeerIdentity::default();
    // A job that holds nobody, standing for the host's.
    identity
        .jobs()
        .set_host_job(Arc::new(JobHandle::create().unwrap()));
    let _client = Conn::connect(&place.endpoint).unwrap();
    let accepted = listener.accept().unwrap();

    let found = facts_of(&identity, &accepted, &[]);

    assert_eq!(found.chain, ChainResult::Root);
    assert_eq!(caller(&found), Ok(Caller::User));
}
