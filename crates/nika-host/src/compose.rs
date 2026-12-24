//! The composition root: builds the op table and the pipeline from the features, serves the
//! channel with them and runs the host's life around it. It is the one place that knows which
//! stages there are and in what order.

use std::convert::Infallible;
use std::env::consts::EXE_SUFFIX;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::proto::{HostInfo, PROTO, Proto};
use nika_platform::channel::{Listener, ServerCheck};
use nika_platform::hardening::{HardeningPolicy, yama_ptrace_scope};
use nika_platform::paths::{Paths, home_from_process_env};
use nika_platform::private_fs::{FsError, ensure_top_folders};
use nika_platform::procinfo::own_exe_realpath;
#[cfg(windows)]
use nika_platform::pty::host_job;
use nika_platform::pty::host_job_kill_on_close;
use nika_platform::user::{Owner, current_owner};

#[cfg(not(feature = "test-fakes"))]
use crate::features::agents::NoClaude;
#[cfg(feature = "test-fakes")]
use crate::features::agents::SiblingFakeClaude;
use crate::features::agents::{
    self, AgentSpawner, ClaudeLocator, PathedEnv, RegisteredProjects, RunBinNika, SpawnPorts,
};
use crate::features::hooks::{self as hook_ops, H1Listener, HookChannel};
use crate::features::host::{
    self, Hardening, HardeningError, HostService, PlatformHardening, ViewService, harden_then,
};
use crate::features::projects::{self, OsFolders, Projects};
use crate::features::sessions::{
    Caps, ClaudeRuntime, Identity, NoAgents, OsPeerIdentity, PeerIdentity, PortablePtySpawn,
    RandomMinter, Rate, Sessions, StartLog, StartPorts,
};
use crate::features::settings::{self, KindsFile, Lists, OsTemplates, SettingsService};
use crate::shared::caller::ChainResult;
use crate::shared::clock::{Clock, SystemClock};
use crate::shared::idle::IdleClock;
use crate::shared::instance::{Change, Instance, Notice, NoticeSink, Terms};
use crate::shared::limiter::{RATE_BURST, RATE_PER_SEC, RateLimiter};
use crate::shared::log::{HostLog, LogEvent};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::Pipeline;
use crate::shared::server::{
    AppCheck, Connection, ConnectionWatch, RefusalSink, Refused, Server, ServerLimits, StopHook,
};
use crate::shared::stages::{Args, Decode, Version};
use crate::shared::throttle::Throttle;
use crate::{HostConfig, HostError, RunOutcome};

mod config;
mod exit;
mod hooks;
mod index;
mod reading;

use exit::{exit_observer, peer_exit};
use hooks::Hooks;
use reading::{Reading, ReadingPorts, reading};

/// Serves the clients that come in on `listener`, for ever, on the calling thread. Only
/// connections of `owner` are served; any other is dropped unread.
pub(crate) fn serve(listener: &Listener, owner: &Owner) -> Infallible {
    // No configuration comes this way, so no client is the verified app.
    assemble(
        owner.clone(),
        PROTO,
        os_identity(None),
        Arc::new(SystemClock),
    )
    .serve(listener)
}

/// What wakes the host's main thread.
enum Event {
    Connection(Connection),
    Claim(Change),
    /// An agent started or ended: the idle clock reads the agent table again.
    Agents,
    /// The host was asked to stop, and has answered.
    Shutdown,
}

/// What the host does to its own process (S3): the DACL on Windows. Linux keeps the host dumpable
/// and relies on Yama (owner's pick L2); macOS has nothing until the binaries are signed.
const POLICY: HardeningPolicy = if cfg!(windows) {
    HardeningPolicy::WindowsDacl
} else {
    HardeningPolicy::None
};

/// Runs a host until it has idled for its limit, is shut down or gives way. The caller ends its
/// process on return: that closes the connections that are still open and ends the thread that
/// accepts.
pub(crate) fn run(config: &HostConfig, check: &dyn ServerCheck) -> Result<RunOutcome, HostError> {
    run_with(config, check, &PlatformHardening(POLICY))
}

/// [`run`] with the hardening the caller gives. It comes first (S3): the sooner the process is
/// closed to the user's other programs the better, and a host that cannot be hardened claims and
/// binds nothing. It leaves one trace: a `hardening_failed` line in the log (Ruling F1), so the
/// folder of the logs and `host.log` are all it may make. A log that cannot be opened for that
/// does not change the error.
fn run_with(
    config: &HostConfig,
    check: &dyn ServerCheck,
    hardening: &dyn Hardening,
) -> Result<RunOutcome, HostError> {
    let policy = hardening.policy();
    harden_then(hardening, || claim_and_serve(config, check, policy)).inspect_err(|error| {
        // A hardening failure is the process's own (the DACL) or the host job's (made after it, in
        // `claim_place`, and refused as a missing host job): both leave nothing claimed or bound,
        // and both write this line. Any other error is not one of them.
        if let HostError::Hardening(failure) = error {
            log_hardening_failed(&config.paths, *failure);
        }
    })
}

/// Writes why the host could not harden itself, as well as it can: no log, no line.
fn log_hardening_failed(paths: &Paths, failure: HardeningError) {
    if let Ok(log) = HostLog::open(paths) {
        log.write(LogEvent::HardeningFailed { code: failure.code });
    }
}

/// Takes the host's place, which binds the listener, and serves until the run ends. `policy` is
/// the name of the hardening that was applied.
fn claim_and_serve(
    config: &HostConfig,
    check: &dyn ServerCheck,
    policy: &'static str,
) -> Result<RunOutcome, HostError> {
    claim_and_serve_with(
        config,
        check,
        policy,
        &Arc::new(Sessions::new()),
        &H1Listener::bind,
    )
}

/// [`claim_and_serve`] over the agent table `sessions` and with `bind` making the hook listener:
/// the two things a test of the host's whole run has to hold on to.
fn claim_and_serve_with(
    config: &HostConfig,
    check: &dyn ServerCheck,
    policy: &'static str,
    sessions: &Arc<Sessions>,
    bind: &dyn Fn() -> io::Result<H1Listener>,
) -> Result<RunOutcome, HostError> {
    claim_and_serve_over(config, check, policy, sessions, bind, &agent_identity)
}

/// Makes the `identity` stage of a host from what reads its processes, its agent table and the
/// desktop app's program.
type MakeIdentity<'a> =
    &'a dyn Fn(&Arc<OsPeerIdentity>, &Arc<Sessions>, Option<PathBuf>) -> Identity;

/// [`claim_and_serve_with`] with `make_identity` making the `identity` stage. It is called after
/// the host's job is made (the peer check reads it), so it takes what reads the processes and not
/// a stage made before. Only a test passes another: a client in the host's own process is in the
/// host's job on Windows, which the real check refuses, and production has no such client.
fn claim_and_serve_over(
    config: &HostConfig,
    check: &dyn ServerCheck,
    policy: &'static str,
    sessions: &Arc<Sessions>,
    bind: &dyn Fn() -> io::Result<H1Listener>,
    make_identity: MakeIdentity<'_>,
) -> Result<RunOutcome, HostError> {
    let (events, inbox) = mpsc::channel();
    let (owner, log) = open_folders(&config.paths)?;
    let Some(instance) = claim_place(config, check, policy, &log, &events)? else {
        return Ok(RunOutcome::AnotherHostRunning);
    };
    // Only Windows can fail here: the host has no job, and is then stopped.
    #[cfg(unix)]
    let peers = host_peers();
    #[cfg(windows)]
    let peers = host_peers()?;
    let identity = make_identity(&peers, sessions, config.app_exe.clone());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    // After the claim: the first load carries a 0.x file over, which only the host that won its
    // place may do.
    let parts = features(config, sessions, &clock, &owner, &log)?;
    // The one limiter of the host: the `rate` stage counts with it, and an agent that ends lets go
    // of its buckets through the exit observer.
    let limiter = limiter_over(Arc::clone(&clock));
    // Bound after the claim, so a host that loses it binds nothing. Declared after `instance`, so
    // every way out of here (the outcome, a `?`) drops it first: the holds are let go with `{}`
    // while the host's own files are still in place, and before the process ends.
    let hooks = Hooks::start(
        Arc::clone(sessions),
        Arc::clone(&clock),
        Arc::clone(&log),
        config.hold_timeout,
        bind(),
    )?;
    let spawner = Arc::new(
        Spawning {
            config,
            sessions,
            peers: &peers,
            hooks: &hooks,
            limiter: &limiter,
            log: &log,
            clock: &clock,
            events: &events,
            owner: &owner,
            projects: &parts.projects,
        }
        .spawner(),
    );
    let channel = hooks.channel();
    let extras = Extras::of_the_host(
        &spawner,
        channel,
        &parts.projects,
        &parts.settings,
        &parts.lists,
    )
    .showing(&parts.views.service)
    .with_reading(parts.reading.as_ref());
    let server = Arc::new(
        assemble_over(sessions, owner, config.proto, identity, limiter, extras)
            .events(Arc::clone(&parts.views.bus))
            .limited(limits(config.conn_idle))
            .app_peers(app_peers(config.app_exe.clone()))
            .watched(connection_events(events.clone()))
            .stopped_by(shutdown_events(events))
            .refusing_to(refusal_log(Arc::clone(&log), clock)),
    );
    accept(&server, instance.listener())?;
    index::start_ticker(parts.views.service, parts.views.bus, log)?;
    // `instance` is dropped on the way out, which removes what is still the host's own.
    wait(&inbox, &server, sessions, config.idle_exit)
}

/// The features a host's ops are answered by.
struct Features {
    projects: Arc<Projects>,
    settings: Arc<SettingsService>,
    lists: Arc<Lists>,
    views: index::Views,
    /// `None` when there is no Claude folder to read.
    reading: Option<Reading>,
}

/// Makes the [`Features`] of the host that has won its place.
///
/// # Errors
///
/// With `test-fakes`, the errors of listing the projects the host is started with.
#[cfg_attr(
    not(feature = "test-fakes"),
    expect(
        clippy::unnecessary_wraps,
        reason = "only a build with test-fakes lists projects at the start, which can fail"
    )
)]
fn features(
    config: &HostConfig,
    sessions: &Arc<Sessions>,
    clock: &Arc<dyn Clock>,
    owner: &Owner,
    log: &Arc<HostLog>,
) -> Result<Features, HostError> {
    let (projects, settings) =
        config_features(&config.paths, owner.clone(), Arc::clone(clock), log);
    #[cfg(feature = "test-fakes")]
    config::seed(&config.seed_projects, &projects)?;
    let lists = settings_lists(&config.paths, owner.clone());
    let views = index::views(config, sessions, &projects, &settings, clock, owner, log);
    let reading = reading(ReadingPorts {
        paths: config.paths.clone(),
        owner: owner.clone(),
        claude: views.claude.clone(),
        views: &views,
        projects: Arc::clone(&projects),
        settings: Arc::clone(&settings),
        clock: Arc::clone(clock),
        log: Arc::clone(log),
    });
    Ok(Features {
        projects,
        settings,
        lists,
        views,
        reading,
    })
}

/// Makes the host's folders private and opens its log: the first files of the host, as nothing
/// is written below a folder that is not private. The log is opened before the claim, so that a
/// log that cannot be used stops the host before it takes its place. A host that loses the claim
/// writes nothing to the log; it has at most made the two folders.
fn open_folders(paths: &Paths) -> Result<(Owner, Arc<HostLog>), HostError> {
    let owner = current_owner().map_err(FsError::from)?;
    ensure_top_folders(paths, &owner).map_err(HostError::Folders)?;
    let log = Arc::new(HostLog::open(paths).map_err(HostError::Log)?);
    Ok((owner, log))
}

/// The server's limits, with `idle_close` for a connection that says nothing.
fn limits(idle_close: Duration) -> ServerLimits {
    ServerLimits {
        idle_close,
        ..ServerLimits::default()
    }
}

/// The host's claim of its place, with what must come before it and right after it: the host's
/// job, the claim, and the first line of the log. `None` when another host holds the place.
fn claim_place(
    config: &HostConfig,
    check: &dyn ServerCheck,
    policy: &'static str,
    log: &Arc<HostLog>,
    events: &Sender<Event>,
) -> Result<Option<Instance>, HostError> {
    let terms = Terms {
        proto: config.proto,
        check_every: config.inode_check_every,
        changes: claim_events(events),
    };
    // After the hardening and before the listener binds: what the host starts must not outlive it,
    // and the peer check needs the host's job to tell an agent's stray process from the user's.
    // Windows only: elsewhere this does nothing. A host that cannot be put in it stops.
    host_job_kill_on_close().map_err(|error| host_job_failure(&error))?;
    let claim = Instance::claim(
        &config.paths,
        &config.endpoint,
        check,
        notice_log(Arc::clone(log)),
        terms,
    )?;
    if claim.is_some() {
        // Only the winner of the claim says it started, and it says so before anything else.
        log.write(LogEvent::Started {
            version: env!("CARGO_PKG_VERSION"),
            pid: std::process::id(),
        });
        log_hardening(log, policy, cfg!(target_os = "linux"), yama_ptrace_scope());
    }
    Ok(claim)
}

/// What the spawner of a host is made of: the host's own pieces, which it lends for the moment of
/// building.
struct Spawning<'a> {
    config: &'a HostConfig,
    sessions: &'a Arc<Sessions>,
    peers: &'a OsPeerIdentity,
    hooks: &'a Hooks,
    limiter: &'a Arc<RateLimiter>,
    log: &'a Arc<HostLog>,
    clock: &'a Arc<dyn Clock>,
    events: &'a Sender<Event>,
    owner: &'a Owner,
    projects: &'a Arc<Projects>,
}

impl Spawning<'_> {
    /// The spawner that records agents in the host's table, starts them in the host's terminals
    /// and, when one has ended, tells the one exit observer: the hook router, the rate limiter and
    /// what the peer check keeps for the agent.
    fn spawner(&self) -> AgentSpawner {
        // A program whose path cannot be read has no trusted path to `nika`: every spawn is then
        // refused as unavailable, and the rest of the host serves as usual.
        let own_exe = own_exe_realpath().unwrap_or_default();
        let claude = claude_of(&own_exe);
        let start = self.start_ports();
        let world = SpawnPorts {
            projects: Arc::new(RegisteredProjects::new(Arc::clone(self.projects))),
            claude,
            bin: Arc::new(self.run_bin(own_exe)),
            env: Arc::new(PathedEnv::of_process()),
            hooks: Arc::new(self.hooks.wiring(self.config.transport)),
        };
        AgentSpawner::new(Arc::clone(self.sessions), start, world)
    }
}

impl Spawning<'_> {
    /// The ports of the start road, with the one exit observer it tells when an agent has ended
    /// (Ruling T6-2): the hook router, then the rate limiter, then what the peer check keeps for
    /// the agent. They are made here, and not inline in [`Self::spawner`], so that a test reaches
    /// what the running host really hands the start road.
    fn start_ports(&self) -> StartPorts {
        StartPorts {
            runtime: Arc::new(ClaudeRuntime),
            pty: Arc::new(PortablePtySpawn::new(self.peers)),
            minter: Arc::new(RandomMinter),
            exit: exit_observer(self.hooks.exit(), self.limiter, peer_exit(self.peers)),
            log: lifecycle_log(Arc::clone(self.log), self.events.clone()),
            clock: Arc::clone(self.clock),
        }
    }

    /// The link to `nika` an agent runs. On Unix it says in the host's log how much it swept out
    /// of its folder; Windows has no folder of links.
    fn run_bin(&self, own_exe: PathBuf) -> RunBinNika {
        let bin = RunBinNika::new(self.config.paths.clone(), own_exe, self.owner.clone());
        #[cfg(unix)]
        let bin = {
            let log = Arc::clone(self.log);
            bin.with_log(Arc::new(move |event| log.write(event)))
        };
        bin
    }
}

/// The `claude` the host runs: the fake one beside the host's program.
#[cfg(feature = "test-fakes")]
fn claude_of(own_exe: &Path) -> Arc<dyn ClaudeLocator> {
    Arc::new(SiblingFakeClaude::beside(own_exe))
}

/// The `claude` the host runs: none yet, so every `agent.spawn` of a listed project is refused.
#[cfg(not(feature = "test-fakes"))]
fn claude_of(_own_exe: &Path) -> Arc<dyn ClaudeLocator> {
    Arc::new(NoClaude)
}

/// The log of the start road: it writes every event to the host's log, and an agent that starts or
/// ends also wakes the main thread, which reads the agent table again for the idle clock. Every
/// agent that is put in the table says `agent_started` and, when it is over, `agent_ended`, so the
/// two are never apart.
fn lifecycle_log(log: Arc<HostLog>, events: Sender<Event>) -> StartLog {
    Arc::new(move |event| {
        let lifecycle = matches!(
            event,
            LogEvent::AgentStarted { .. } | LogEvent::AgentEnded { .. }
        );
        log.write(event);
        if lifecycle {
            // The main thread has gone when the run is over, and there is nobody to wake.
            let _ = events.send(Event::Agents);
        }
    })
}

/// Writes each notice of the claim's watcher to the log.
fn notice_log(log: Arc<HostLog>) -> NoticeSink {
    Arc::new(move |Notice::Rebound { what }| log.write(LogEvent::Rebound { what }))
}

/// The sink that writes what the server refuses to the log. A client can cause these as often as
/// it likes, so each kind writes at most one line in each `LOG_WINDOW` of 10 seconds, and the line
/// says how many of its kind were left out since the one before (see `shared::throttle`).
fn refusal_log(log: Arc<HostLog>, clock: Arc<dyn Clock>) -> RefusalSink {
    let connections = Throttle::new(Arc::clone(&clock));
    let forbidden = Throttle::new(clock);
    Arc::new(move |refused| match refused {
        Refused::Connection { reason } => {
            if let Some(suppressed) = connections.admit() {
                log.write(LogEvent::ConnRefused { reason, suppressed });
            }
        }
        Refused::Forbidden { op, caller } => {
            if let Some(suppressed) = forbidden.admit() {
                log.write(LogEvent::Forbidden {
                    op,
                    caller,
                    suppressed,
                });
            }
        }
    })
}

/// Writes what the host did to its own process, and the Yama setting. On Linux, where Yama is what
/// keeps the user's other programs out, a setting of 0 or no Yama also gets a notice line.
fn log_hardening(log: &HostLog, policy: &'static str, linux: bool, yama: Option<u8>) {
    log.write(LogEvent::Hardening { policy, yama });
    if linux && matches!(yama, None | Some(0)) {
        log.write(LogEvent::YamaOff);
    }
}

/// What [`crate::default_app_exe`] gives.
pub(crate) fn default_app_exe() -> Option<PathBuf> {
    resolved_app(&own_exe_realpath().ok()?)
}

/// Where the desktop app is installed for a host that runs the program `host_exe`: next to it.
fn app_beside(host_exe: &Path) -> PathBuf {
    host_exe.with_file_name(format!("nika-app{EXE_SUFFIX}"))
}

/// The real path of the app next to `host_exe`, resolved as the host's own path is, so it compares
/// equal with the program the OS names for a client. `None` when it does not resolve.
fn resolved_app(host_exe: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(app_beside(host_exe)).ok()
}

/// Sends what the claim's watcher says to the main thread. A send can only fail after `run` has
/// gone.
fn claim_events(events: &Sender<Event>) -> Box<dyn Fn(Change) + Send> {
    let events = events.clone();
    Box::new(move |change| drop(events.send(Event::Claim(change))))
}

/// Sends each connection that opens or closes to the main thread.
fn connection_events(events: Sender<Event>) -> ConnectionWatch {
    Arc::new(move |change| drop(events.send(Event::Connection(change))))
}

/// Sends the server's call to stop to the main thread.
fn shutdown_events(events: Sender<Event>) -> StopHook {
    Arc::new(move || drop(events.send(Event::Shutdown)))
}

/// Serves `listener` on a thread of its own, which ends with the process.
fn accept(server: &Arc<Server>, listener: Arc<Listener>) -> Result<(), HostError> {
    let server = Arc::clone(server);
    let started = thread::Builder::new()
        .name("nika-host-accept".to_owned())
        .spawn(move || server.serve(&listener))
        .map_err(|e| HostError::Channel(e.kind()))?;
    drop(started);
    Ok(())
}

/// Waits until no connection has been open and no agent has run for `limit`, until a shutdown or
/// until the claim ends. A listener the watcher binds again is served like the first. Each time an
/// agent starts or ends it reads how many run from `sessions`, so the host stays up for as long as
/// an agent does.
fn wait(
    inbox: &Receiver<Event>,
    server: &Arc<Server>,
    sessions: &Sessions,
    limit: Duration,
) -> Result<RunOutcome, HostError> {
    let mut clock = IdleClock::new(Instant::now());
    loop {
        let event = match clock.left(limit, Instant::now()) {
            Some(left) => inbox.recv_timeout(left),
            None => inbox.recv().map_err(RecvTimeoutError::from),
        };
        match event {
            Ok(Event::Connection(Connection::Opened)) => clock.opened(),
            Ok(Event::Connection(Connection::Closed)) => clock.closed(Instant::now()),
            Ok(Event::Agents) => {
                let live = usize::try_from(sessions.agent_count()).unwrap_or(usize::MAX);
                clock.agents_changed(live, Instant::now());
            }
            Ok(Event::Claim(Change::Rebound(listener))) => accept(server, listener)?,
            Ok(Event::Claim(Change::Replaced)) => return Ok(RunOutcome::AnotherHostRunning),
            Ok(Event::Claim(Change::Failed(error))) => return Err(error),
            // A `shutdown`, or the limit passed: the channel cannot close, the server holds a
            // sender.
            Ok(Event::Shutdown) | Err(_) => return Ok(RunOutcome::Exited),
        }
    }
}

/// What reads this machine's processes to tell who a client is, for a server that starts no agent
/// (`serve`): it knows no host, so a client in this process reads as the OS says. Windows uses the
/// host's job when there is one.
fn os_peers() -> Arc<OsPeerIdentity> {
    let peers = OsPeerIdentity::default();
    // On Windows the host's job holds every process of the host, so a client that is in it and in
    // no agent's job is not the user's.
    #[cfg(windows)]
    if let Some(job) = host_job() {
        peers.jobs().set_host_job(job);
    }
    Arc::new(peers)
}

/// What reads this machine's processes for the running host, which starts agents: a client whose
/// process tree reaches the host's own process without meeting an agent is unresolved on every OS
/// (Unix reads the tree, Windows asks the host's job). Unix has nothing here that can fail, so it
/// answers with the adapter itself; Windows can, and has its own `host_peers`.
#[cfg(unix)]
fn host_peers() -> Arc<OsPeerIdentity> {
    Arc::new(OsPeerIdentity::for_host())
}

/// What reads this machine's processes for the running host, which starts agents: a client whose
/// process tree reaches the host's own process without meeting an agent is unresolved on every OS
/// (Unix reads the tree, Windows asks the host's job). The host's job must exist by now
/// (`claim_place` makes it): without it every client of the host's own processes would read as the
/// user's, so a host without one stops as a hardening failure.
#[cfg(windows)]
fn host_peers() -> Result<Arc<OsPeerIdentity>, HostError> {
    let peers = OsPeerIdentity::default();
    peers.jobs().set_host_job(require_host_job(host_job())?);
    Ok(Arc::new(peers))
}

/// The host's job, or the hardening failure of a host that has none (fail closed: no job would
/// leave a client in an agent's stray process taken for the user).
#[cfg(any(windows, test))]
fn require_host_job<T>(job: Option<T>) -> Result<T, HostError> {
    job.ok_or_else(|| host_job_failure(&io::Error::from(io::ErrorKind::NotFound)))
}

/// The `identity` stage of a host that starts agents: it reads this machine's processes through
/// `peers`, knows the agents of `sessions`, and takes their live processes as the roots under which
/// a client counts as an agent's. `app_exe` is the desktop app.
fn agent_identity(
    peers: &Arc<OsPeerIdentity>,
    sessions: &Arc<Sessions>,
    app_exe: Option<PathBuf>,
) -> Identity {
    identity_over(Arc::clone(peers) as _, sessions, app_exe)
}

/// [`agent_identity`] over any reader of processes: what a test of the wiring puts in place of the
/// OS, so that it fails when the stage is built with no agents or with no roots.
fn identity_over(
    peers: Arc<dyn PeerIdentity>,
    sessions: &Arc<Sessions>,
    app_exe: Option<PathBuf>,
) -> Identity {
    let table = Arc::clone(sessions);
    Identity::new(
        peers,
        Arc::clone(sessions) as _,
        Arc::new(move || table.roots()),
        app_exe,
    )
}

/// The `identity` stage of a server that starts no agent (`serve`, and the tests of the stages):
/// it reads this machine's processes, and there is no agent to know and no root process. `app_exe`
/// is the desktop app.
fn os_identity(app_exe: Option<PathBuf>) -> Identity {
    Identity::new(os_peers(), Arc::new(NoAgents), Arc::new(Vec::new), app_exe)
}

/// Why the host stops when it cannot put itself in its job: the job is part of what keeps its
/// agents' processes apart from the user's, so it is reported as a hardening failure, which
/// leaves the host nothing claimed or bound, with the kind and the number the OS gave.
fn host_job_failure(error: &io::Error) -> HostError {
    HostError::Hardening(HardeningError {
        kind: error.kind(),
        code: error.raw_os_error(),
    })
}

/// Whether a client runs `app_exe`, which is what gives it one of the app's slots. It is judged
/// by the facts read at the accept, from the process pinned there: the client has to be alive,
/// outside every agent's tree, and started no later than the accept, as `hello` asks of the app
/// too. With no app, no client runs it.
fn app_peers(app_exe: Option<PathBuf>) -> AppCheck {
    Arc::new(move |facts| {
        facts.alive
            && facts.chain == ChainResult::Root
            && facts.start.is_some_and(|start| start <= facts.accepted_at)
            && app_exe.is_some()
            && facts.exe == app_exe
    })
}

/// The server for `owner`: the host's ops and the stages in front of them, announcing `proto`,
/// with `identity` deciding who each connection is and the rate limit counting by `clock`.
fn assemble(owner: Owner, proto: Proto, identity: Identity, clock: Arc<dyn Clock>) -> Server {
    assemble_over(
        &Arc::new(Sessions::new()),
        owner,
        proto,
        identity,
        limiter_over(clock),
        Extras::default(),
    )
}

/// The features over the store of `config.json`, which is read here for the first time. Both get
/// the same store: only it knows what its migration could not carry over.
fn config_features(
    paths: &Paths,
    owner: Owner,
    clock: Arc<dyn Clock>,
    log: &HostLog,
) -> (Arc<Projects>, Arc<SettingsService>) {
    let store = config::start(paths, owner, Arc::clone(&clock), log);
    let home = home_from_process_env().and_then(|home| home.into_os_string().into_string().ok());
    let settings = Arc::new(SettingsService::new(Arc::clone(&store)));
    let projects = Arc::new(Projects::new(store, Arc::new(OsFolders), clock, home));
    (projects, settings)
}

/// The lists of the Settings page over the files of `paths` that are `owner`'s.
fn settings_lists(paths: &Paths, owner: Owner) -> Arc<Lists> {
    let templates = OsTemplates::new(paths.templates_dir(), owner.clone());
    settings::lists(templates, KindsFile::new(paths, owner))
}

/// What a host's table has beyond the ops every server answers.
#[derive(Default)]
struct Extras<'a> {
    /// Adds `agent.spawn`.
    spawner: Option<&'a Arc<AgentSpawner>>,
    /// Adds `hook.deliver`.
    hooks: Option<HookChannel>,
    /// Adds the `projects.*` ops.
    projects: Option<&'a Arc<Projects>>,
    /// Adds `settings.get` and `settings.set`.
    settings: Option<&'a Arc<SettingsService>>,
    /// Adds the ops of the lists the Settings page picks from.
    lists: Option<&'a Arc<Lists>>,
    /// Adds `snapshot.get`, `subscribe` and `unsubscribe`.
    views: Option<&'a Arc<ViewService>>,
    /// Adds the ops of history, commands, plugins, skills and the removed list.
    reading: Option<&'a Reading>,
}

impl<'a> Extras<'a> {
    /// All of them, as the host that serves has them.
    fn of_the_host(
        spawner: &'a Arc<AgentSpawner>,
        hooks: HookChannel,
        projects: &'a Arc<Projects>,
        settings: &'a Arc<SettingsService>,
        lists: &'a Arc<Lists>,
    ) -> Self {
        Self {
            spawner: Some(spawner),
            hooks: Some(hooks),
            projects: Some(projects),
            settings: Some(settings),
            lists: Some(lists),
            views: None,
            reading: None,
        }
    }

    /// These, and the ops of `reading`, when the host has it.
    fn with_reading(self, reading: Option<&'a Reading>) -> Self {
        Self { reading, ..self }
    }

    /// These, and the ops that show the app the list of sessions.
    fn showing(self, views: &'a Arc<ViewService>) -> Self {
        Self {
            views: Some(views),
            ..self
        }
    }
}

/// The rate limiter a host counts with (S7), by the time of `clock`.
fn limiter_over(clock: Arc<dyn Clock>) -> Arc<RateLimiter> {
    Arc::new(RateLimiter::new(RATE_PER_SEC, RATE_BURST, clock))
}

/// The ops a server answers: the ones every server has, and those of the `extras`.
fn op_table(sessions: &Arc<Sessions>, proto: Proto, extras: Extras<'_>) -> OpTable {
    let info = HostInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        pid: std::process::id(),
    };
    let service = Arc::new(HostService::new(info, Arc::clone(sessions), proto));
    let mut ops = host::register(OpTable::new(), &service);
    if let Some(spawner) = extras.spawner {
        ops = agents::register(ops, spawner);
    }
    if let Some(channel) = extras.hooks {
        ops = hook_ops::register(ops, sessions, channel);
    }
    if let Some(list) = extras.projects {
        ops = projects::register(ops, list);
    }
    if let Some(service) = extras.settings {
        ops = settings::register(ops, service);
    }
    if let Some(lists) = extras.lists {
        ops = settings::register_lists(ops, lists);
    }
    if let Some(views) = extras.views {
        ops = host::register_views(ops, views);
    }
    if let Some(reading) = extras.reading {
        ops = reading.register(ops);
    }
    ops
}

/// [`assemble`] over the agent table `sessions`, which the host's hook listener shares, and the
/// rate `limiter`, which the host keeps a hand on. The table also has the ops of the `extras`.
fn assemble_over(
    sessions: &Arc<Sessions>,
    owner: Owner,
    proto: Proto,
    identity: Identity,
    limiter: Arc<RateLimiter>,
    extras: Extras<'_>,
) -> Server {
    let table = Arc::new(op_table(sessions, proto, extras));
    // The server reads each client at its accept as the `identity` stage reads processes.
    let arrivals = identity.clone();
    let pipeline = Arc::new(pipeline(&table, sessions, proto, identity, limiter));
    Server::new(owner, pipeline, table)
        .arriving(Arc::new(move |accepted| arrivals.arrive(accepted)))
}

/// The stages, in the fixed order of the spec's chain: decode, protocol version, caller identity,
/// role cap, rate limit (counting with `limiter`), argument check. The frame size is checked
/// before the pipeline.
fn pipeline(
    table: &Arc<OpTable>,
    sessions: &Arc<Sessions>,
    proto: Proto,
    identity: Identity,
    limiter: Arc<RateLimiter>,
) -> Pipeline {
    let live = Arc::clone(sessions);
    Pipeline::new(vec![
        Box::new(Decode::new(table.ops())),
        Box::new(Version::new(proto, Box::new(move || live.agent_count()))),
        Box::new(identity),
        Box::new(Caps),
        Box::new(Rate::new(limiter)),
        Box::new(Args::new(Arc::clone(table))),
    ])
}

#[cfg(test)]
mod h2_tests;

#[cfg(test)]
mod hello_tests;

#[cfg(test)]
mod idle_tests;

#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod index_tests;

#[cfg(test)]
mod limits_tests;

#[cfg(test)]
mod log_tests;

#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod reading_tests;

#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod seed_tests;

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::io;

    use nika_kernel::ids::AgentId;
    use nika_kernel::ops::OpName;
    use nika_kernel::proc::ProcStart;
    use nika_platform::channel::{Endpoint, FakeServerCheck};
    use nika_platform::private_fs::ensure_private_dir;
    use nika_platform::testing::TempDir;

    use super::*;
    use crate::features::sessions::PeerFacts;

    /// Folders of a host inside `temp`.
    pub(super) fn temp_paths(temp: &TempDir) -> Paths {
        let state = temp.path().join("s");
        Paths {
            config: temp.path().join("c"),
            run: state.join("run"),
            state,
        }
    }

    /// A host inside `temp` that leaves after a moment with no client.
    pub(super) fn temp_config(temp: &TempDir) -> HostConfig {
        let paths = temp_paths(temp);
        let endpoint = if cfg!(windows) {
            let name = temp.path().file_name().unwrap().to_string_lossy();
            Endpoint::Pipe(format!(r"\\.\pipe\nika-test-compose-{name}"))
        } else {
            Endpoint::Unix(paths.run.join("host.sock"))
        };
        HostConfig {
            paths,
            endpoint,
            idle_exit: Duration::from_millis(100),
            inode_check_every: Duration::from_secs(60),
            proto: PROTO,
            app_exe: None,
            conn_idle: Duration::from_secs(60),
            hold_timeout: crate::DEFAULT_HOLD_TIMEOUT,
            transport: crate::Transport::H1,
            claude_dir: Some(temp.path().join("claude")),
            #[cfg(feature = "test-fakes")]
            seed_projects: Vec::new(),
        }
    }

    /// A check for which no other host runs.
    pub(super) fn no_other_host() -> FakeServerCheck {
        FakeServerCheck {
            allowed: Vec::new(),
        }
    }

    /// A hardening port that answers `result` and notes whether the host's run folder, which the
    /// claim makes, was there when it was applied. A test never applies the real one: it would
    /// harden the test process.
    pub(super) struct FakeHardening {
        run: PathBuf,
        result: Result<(), HardeningError>,
        pub(super) claimed_first: Cell<Option<bool>>,
    }

    impl FakeHardening {
        pub(super) fn new(config: &HostConfig, result: Result<(), HardeningError>) -> Self {
            Self {
                run: config.paths.run.clone(),
                result,
                claimed_first: Cell::new(None),
            }
        }
    }

    impl Hardening for FakeHardening {
        fn apply(&self) -> Result<(), HardeningError> {
            self.claimed_first.set(Some(self.run.exists()));
            self.result
        }

        fn policy(&self) -> &'static str {
            "test-policy"
        }
    }

    /// The events of the host's log, without their times.
    pub(super) fn log_events(paths: &Paths) -> Vec<String> {
        let text = fs::read_to_string(paths.state.join("logs").join("host.log")).unwrap();
        text.lines()
            .filter_map(|line| Some(line.split_once(' ')?.1.to_owned()))
            .collect()
    }

    /// The line the winner of the claim logs first.
    pub(super) fn started_line() -> String {
        format!(
            "started version={} pid={}",
            env!("CARGO_PKG_VERSION"),
            std::process::id()
        )
    }

    /// The ops of the lists.
    const LIST_OPS: [OpName; 5] = [
        OpName::ModelsList,
        OpName::ModesList,
        OpName::TemplatesList,
        OpName::KindsList,
        OpName::KindsSave,
    ];

    #[test]
    fn pos_a_table_with_the_lists_has_their_ops_and_one_without_has_none() {
        let temp = TempDir::new().unwrap();
        let lists = settings_lists(&temp_paths(&temp), current_owner().unwrap());
        let sessions = Arc::new(Sessions::new());

        let with = op_table(
            &sessions,
            PROTO,
            Extras {
                lists: Some(&lists),
                ..Extras::default()
            },
        );
        let without = op_table(&sessions, PROTO, Extras::default());

        for op in LIST_OPS {
            assert!(with.get(op).is_some(), "{}", op.as_str());
            assert!(without.get(op).is_none(), "{}", op.as_str());
        }
    }

    #[test]
    fn pos_a_run_hardens_the_host_before_it_claims_and_logs_it_after_started() {
        let temp = TempDir::new().unwrap();
        let config = temp_config(&temp);
        let hardening = FakeHardening::new(&config, Ok(()));

        let outcome = run_with(&config, &no_other_host(), &hardening);

        assert!(matches!(outcome, Ok(RunOutcome::Exited)), "{outcome:?}");
        assert_eq!(hardening.claimed_first.get(), Some(false));
        // The policy is the one the port applied, whatever this OS would pick.
        let yama = yama_ptrace_scope();
        let value = yama.map_or_else(|| "none".to_owned(), |v| v.to_string());
        let mut expected = vec![
            started_line(),
            format!("hardening policy=test-policy yama={value}"),
        ];
        if cfg!(target_os = "linux") && matches!(yama, None | Some(0)) {
            expected.push("yama_off".to_owned());
        }
        assert_eq!(log_events(&config.paths), expected);
    }

    /// The names in `dir`, sorted.
    pub(super) fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Ruling F1: a host that cannot harden itself leaves its reason in `host.log`, and makes the
    /// logs folder and that file and nothing else: no run folder, lock, socket or `host.json`.
    #[test]
    fn neg_a_run_that_cannot_harden_claims_nothing_and_leaves_only_its_trace() {
        let temp = TempDir::new().unwrap();
        let config = temp_config(&temp);
        let refused = HardeningError {
            kind: io::ErrorKind::PermissionDenied,
            code: Some(5),
        };
        let hardening = FakeHardening::new(&config, Err(refused));

        let outcome = run_with(&config, &no_other_host(), &hardening);

        assert!(
            matches!(outcome, Err(HostError::Hardening(e)) if e == refused),
            "{outcome:?}"
        );
        assert!(!config.paths.run.exists(), "nothing was claimed");
        assert_eq!(names_in(&config.paths.state), ["logs"]);
        assert_eq!(
            names_in(&config.paths.state.join("logs")),
            ["host.log"],
            "only the log was made"
        );
        assert_eq!(log_events(&config.paths), ["hardening_failed code=5"]);
    }

    #[test]
    fn neg_a_host_that_loses_the_claim_logs_neither_started_nor_hardening() {
        let temp = TempDir::new().unwrap();
        let config = temp_config(&temp);
        let terms = Terms {
            proto: PROTO,
            check_every: config.inode_check_every,
            changes: Box::new(|_| {}),
        };
        let first = Instance::claim(
            &config.paths,
            &config.endpoint,
            &no_other_host(),
            Arc::new(|_| {}),
            terms,
        );
        let first = first.unwrap().expect("the first host takes the place");
        let hardening = FakeHardening::new(&config, Ok(()));

        let outcome = run_with(&config, &no_other_host(), &hardening);

        assert!(
            matches!(outcome, Ok(RunOutcome::AnotherHostRunning)),
            "{outcome:?}"
        );
        assert_eq!(log_events(&config.paths), Vec::<String>::new());
        drop(first);
    }

    #[test]
    fn pos_a_linux_host_that_yama_does_not_guard_gets_a_notice() {
        for (yama, value) in [(None, "none"), (Some(0), "0")] {
            let temp = TempDir::new().unwrap();
            let paths = temp_paths(&temp);
            let log = HostLog::open(&paths).unwrap();

            log_hardening(&log, "none", true, yama);

            let hardening = format!("hardening policy=none yama={value}");
            assert_eq!(log_events(&paths), [hardening, "yama_off".to_owned()]);
        }
    }

    #[test]
    fn neg_no_notice_where_yama_guards_or_is_not_what_guards() {
        for (policy, linux, yama, line) in [
            ("none", true, Some(1), "hardening policy=none yama=1"),
            ("none", false, None, "hardening policy=none yama=none"),
            (
                "windows-dacl",
                false,
                None,
                "hardening policy=windows-dacl yama=none",
            ),
        ] {
            let temp = TempDir::new().unwrap();
            let paths = temp_paths(&temp);
            let log = HostLog::open(&paths).unwrap();

            log_hardening(&log, policy, linux, yama);

            assert_eq!(log_events(&paths), [line]);
        }
    }

    #[test]
    fn pos_a_notice_of_the_claim_is_written_to_the_log() {
        let temp = TempDir::new().unwrap();
        let paths = temp_paths(&temp);
        let sink = notice_log(Arc::new(HostLog::open(&paths).unwrap()));

        sink(Notice::Rebound { what: "lock" });
        sink(Notice::Rebound { what: "socket" });

        let text = fs::read_to_string(paths.state.join("logs").join("host.log")).unwrap();
        let events: Vec<&str> = text
            .lines()
            .filter_map(|line| Some(line.split_once(' ')?.1))
            .collect();
        assert_eq!(events, ["rebound what=lock", "rebound what=socket"]);
    }

    #[test]
    fn neg_a_host_whose_log_cannot_be_opened_does_not_claim_its_place() {
        let temp = TempDir::new().unwrap();
        let config = temp_config(&temp);
        let paths = &config.paths;
        let owner = current_owner().unwrap();
        let logs = paths.state.join("logs");
        ensure_private_dir(&paths.state, &owner).unwrap();
        ensure_private_dir(&logs, &owner).unwrap();
        fs::create_dir(logs.join("host.log")).unwrap();
        let hardening = FakeHardening::new(&config, Ok(()));

        let outcome = run_with(&config, &no_other_host(), &hardening);

        assert!(matches!(outcome, Err(HostError::Log(_))), "{outcome:?}");
        assert!(!paths.run.exists(), "nothing was claimed");
    }

    /// The folders are made and judged before anything is written below them: a linked config
    /// folder stops the run with no log, lock or `host.json`.
    #[test]
    fn neg_a_linked_config_folder_stops_the_run_before_any_file_is_written() {
        let temp = TempDir::new().unwrap();
        let config = temp_config(&temp);
        let paths = &config.paths;
        let outside = temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &paths.config).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&outside, &paths.config).unwrap();
        let hardening = FakeHardening::new(&config, Ok(()));

        let outcome = run_with(&config, &no_other_host(), &hardening);

        assert!(
            matches!(outcome, Err(HostError::Folders(FsError::Link))),
            "{outcome:?}"
        );
        assert!(!paths.state.join("logs").exists(), "no log");
        assert!(!paths.run.join("host.lock").exists(), "no lock");
        assert!(!paths.run.join("host.json").exists(), "no record");
        assert_eq!(names_in(&outside), Vec::<String>::new());
    }

    /// The app's file name on this OS.
    const APP_NAME: &str = if cfg!(windows) {
        "nika-app.exe"
    } else {
        "nika-app"
    };

    #[test]
    fn pos_the_app_is_named_next_to_the_host_binary() {
        let host = Path::new("/opt/nika/bin/nika");
        assert_eq!(app_beside(host), Path::new("/opt/nika/bin").join(APP_NAME));
    }

    #[test]
    fn pos_default_app_exe_is_the_sibling_of_the_host_binary() {
        let temp = TempDir::new().unwrap();
        let app = temp.path().join(APP_NAME);
        fs::write(&app, "").unwrap();

        let found = resolved_app(&temp.path().join("nika"));

        assert_eq!(found, Some(fs::canonicalize(&app).unwrap()));
    }

    #[test]
    #[cfg(unix)]
    fn pos_a_linked_app_is_named_by_its_real_path() {
        let temp = TempDir::new().unwrap();
        let installed = temp.path().join("installed");
        fs::write(&installed, "").unwrap();
        std::os::unix::fs::symlink(&installed, temp.path().join(APP_NAME)).unwrap();

        let found = resolved_app(&temp.path().join("nika"));

        assert_eq!(found, Some(fs::canonicalize(&installed).unwrap()));
    }

    #[test]
    fn neg_default_app_exe_is_none_when_the_sibling_is_missing() {
        let temp = TempDir::new().unwrap();
        let host = temp.path().join("nika");
        fs::write(&host, "").unwrap();
        // Another name next to the host is not the app.
        fs::write(temp.path().join("nika-app-old"), "").unwrap();

        assert_eq!(resolved_app(&host), None);
    }

    /// A live client outside every agent's tree that started before its accept and runs `exe`.
    fn client_running(exe: PathBuf) -> PeerFacts {
        PeerFacts {
            pid: 900,
            alive: true,
            start: Some(ProcStart(10)),
            accepted_at: ProcStart(20),
            chain: ChainResult::Root,
            outside_claude: false,
            exe: Some(exe),
        }
    }

    #[test]
    fn pos_the_process_that_runs_the_app_is_an_app_peer() {
        let app = own_exe_realpath().unwrap();
        assert!(app_peers(Some(app.clone()))(&client_running(app.clone())));
        // Started in the very tick of the accept.
        let at_accept = PeerFacts {
            start: Some(ProcStart(20)),
            ..client_running(app.clone())
        };
        assert!(app_peers(Some(app))(&at_accept));
    }

    #[test]
    fn neg_no_peer_is_an_app_peer_without_an_app_or_with_another_program() {
        let temp = TempDir::new().unwrap();
        let app = own_exe_realpath().unwrap();
        let other = temp.path().join(APP_NAME);
        assert!(!app_peers(None)(&client_running(app.clone())));
        assert!(!app_peers(Some(other))(&client_running(app.clone())));
        let unnamed = PeerFacts {
            exe: None,
            ..client_running(app.clone())
        };
        assert!(!app_peers(Some(app))(&unnamed));
    }

    #[test]
    fn neg_a_peer_that_the_facts_do_not_prove_is_not_an_app_peer() {
        let app = own_exe_realpath().unwrap();
        let proven = client_running(app.clone());
        let unproven = [
            PeerFacts {
                alive: false,
                ..proven.clone()
            },
            PeerFacts {
                start: None,
                ..proven.clone()
            },
            // Started after the accept: not the process that connected.
            PeerFacts {
                start: Some(ProcStart(21)),
                ..proven.clone()
            },
            PeerFacts {
                chain: ChainResult::Unresolved,
                ..proven.clone()
            },
            PeerFacts {
                chain: ChainResult::Agent(AgentId::from_bytes([1; 8])),
                ..proven
            },
        ];
        for facts in unproven {
            assert!(!app_peers(Some(app.clone()))(&facts), "{facts:?}");
        }
    }

    #[test]
    fn pos_a_shutdown_ends_the_wait_while_a_client_is_connected() {
        let (events, inbox) = mpsc::channel();
        let clock = Arc::new(SystemClock);
        let server = Arc::new(assemble(Owner::Uid(1000), PROTO, os_identity(None), clock));
        events.send(Event::Connection(Connection::Opened)).unwrap();
        events.send(Event::Shutdown).unwrap();
        // Read only by a wait that went past the shutdown; it ends that wait with another outcome.
        events.send(Event::Claim(Change::Replaced)).unwrap();

        let outcome = wait(&inbox, &server, &Sessions::new(), Duration::from_secs(60));

        assert!(matches!(outcome, Ok(RunOutcome::Exited)), "{outcome:?}");
    }

    #[test]
    fn neg_a_host_job_that_cannot_be_made_stops_the_host_as_a_hardening_failure() {
        // 2 is `ENOENT` on Unix and `ERROR_FILE_NOT_FOUND` on Windows: `NotFound` on both.
        assert_eq!(
            host_job_failure(&io::Error::from_raw_os_error(2)),
            HostError::Hardening(HardeningError {
                kind: io::ErrorKind::NotFound,
                code: Some(2),
            })
        );
        assert_eq!(
            host_job_failure(&io::Error::from(io::ErrorKind::PermissionDenied)),
            HostError::Hardening(HardeningError {
                kind: io::ErrorKind::PermissionDenied,
                code: None,
            })
        );
    }

    /// This process, as a client the host has just accepted.
    #[cfg(unix)]
    fn this_process() -> crate::features::sessions::AcceptedView {
        crate::features::sessions::AcceptedView {
            pid: std::process::id(),
            at: nika_kernel::proc::ProcStart(u64::MAX),
            start: nika_platform::procinfo::start_time(std::process::id()).ok(),
            exe: None,
        }
    }

    #[test]
    #[cfg(unix)]
    fn neg_the_host_reads_a_client_in_its_own_tree_as_unresolved_and_serve_does_not() {
        // The adapter of the running host knows the host's own process: this one.
        let host = host_peers();
        assert_eq!(
            host.facts(&this_process(), &[]).chain,
            ChainResult::Unresolved
        );
        // `serve` starts no agent, so nothing of its process is an agent's stray: the plain
        // adapter reads the same client as the user's.
        assert_eq!(
            os_peers().facts(&this_process(), &[]).chain,
            ChainResult::Root
        );
    }

    #[test]
    fn neg_a_host_with_no_job_is_refused_as_a_hardening_failure_not_taken_for_a_root() {
        assert_eq!(
            require_host_job(None::<u8>),
            Err(HostError::Hardening(HardeningError {
                kind: io::ErrorKind::NotFound,
                code: None,
            }))
        );
        assert_eq!(require_host_job(Some(7_u8)), Ok(7));
    }

    #[test]
    fn pos_the_host_job_is_made_once_and_asking_again_is_not_an_error() {
        // On Windows the first call puts this test process in the job, and the second changes
        // nothing; elsewhere both do nothing.
        assert!(host_job_kill_on_close().is_ok());
        assert!(host_job_kill_on_close().is_ok());
    }

    #[test]
    fn pos_stage_order() {
        let server = assemble(
            Owner::Uid(1000),
            PROTO,
            os_identity(None),
            Arc::new(SystemClock),
        );
        assert_eq!(
            server.stage_names(),
            ["decode", "version", "identity", "caps", "rate", "args"]
        );
    }

    #[test]
    fn pos_the_host_feature_registers_exactly_its_four_ops() {
        let table = Arc::new(host::register(
            OpTable::new(),
            &Arc::new(HostService::new(
                HostInfo {
                    version: "1".to_owned(),
                    pid: 1,
                },
                Arc::new(Sessions::new()),
                PROTO,
            )),
        ));
        assert_eq!(
            table.ops(),
            [
                OpName::Hello,
                OpName::Ping,
                OpName::Status,
                OpName::Shutdown
            ]
        );
        // The ops of the other features are not among them: they register their own.
        assert!(table.get(OpName::AgentSpawn).is_none());
        assert!(table.get(OpName::HookDeliver).is_none());
    }
}
