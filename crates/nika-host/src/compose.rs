//! The composition root: builds the op table and the pipeline from the features, serves the
//! channel with them and runs the host's life around it. It is the one place that knows which
//! stages there are and in what order.

use std::convert::Infallible;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::proto::PROTO;
use nika_platform::channel::{Listener, ServerCheck};
use nika_platform::hardening::{HardeningPolicy, yama_ptrace_scope};
use nika_platform::paths::Paths;
use nika_platform::private_fs::{FsError, ensure_top_folders};
use nika_platform::pty::host_job_kill_on_close;
use nika_platform::user::{Owner, current_owner};

use crate::features::hooks::H1Listener;
use crate::features::host::{Hardening, PlatformHardening, harden_then};
use crate::features::sessions::{Identity, OsPeerIdentity, Sessions};
use crate::shared::clock::{Clock, SystemClock};
use crate::shared::idle::IdleClock;
use crate::shared::instance::{Change, Instance, Terms};
use crate::shared::log::{HostLog, LogEvent};
use crate::shared::server::{Connection, Server, ServerLimits};
use crate::{HostConfig, HostError, RunOutcome};

mod config;
mod exit;
mod features;
mod hooks;
mod index;
mod notes;
mod peers;
mod reading;
mod spawning;
mod table;
mod terminal;

use features::features;
use hooks::Hooks;
use notes::{
    claim_events, connection_events, log_hardening, log_hardening_failed, notice_log, refusal_log,
    shutdown_events,
};
pub(crate) use peers::default_app_exe;
use peers::{agent_identity, app_peers, host_job_failure, host_peers, os_identity};
use spawning::Spawning;
use table::{Extras, assemble, assemble_over, limiter_over};

#[cfg(test)]
use crate::features::sessions::PeerIdentity;
#[cfg(test)]
use crate::features::{
    agents,
    hooks::HookChannel,
    host::{self, HardeningError, HostService},
};
#[cfg(test)]
use crate::shared::instance::Notice;
#[cfg(test)]
use crate::shared::{
    caller::ChainResult,
    optable::OpTable,
    pipeline::Pipeline,
    server::{RefusalSink, Refused},
};
#[cfg(test)]
use features::{config_features, settings_lists};
#[cfg(test)]
use nika_kernel::proto::HostInfo;
#[cfg(test)]
use nika_platform::procinfo::own_exe_realpath;
#[cfg(all(test, unix))]
use peers::os_peers;
#[cfg(test)]
use peers::{app_beside, identity_over, require_host_job, resolved_app};
#[cfg(test)]
use std::path::Path;
#[cfg(test)]
use table::{op_table, pipeline};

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
    let control = terminal::control(sessions, &parts.views.bus, &clock);
    let extras = Extras::of_the_host(
        &spawner,
        channel,
        &parts.projects,
        &parts.settings,
        &parts.lists,
    )
    .showing(&parts.views.service)
    .controlling(&control)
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
mod ops_tests;

#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod reading_tests;

#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod seed_tests;

#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod terminal_probe;
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) mod test_screens;

#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod terminal_tests;

#[cfg(test)]
mod tests;
