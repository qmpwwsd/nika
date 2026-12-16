//! The composition root: builds the op table and the pipeline from the features, serves the
//! channel with them and runs the host's life around it. It is the one place that knows which
//! stages there are and in what order.

use std::convert::Infallible;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::proto::{HostInfo, PROTO, Proto};
use nika_platform::channel::{Listener, ServerCheck};
use nika_platform::private_fs::FsError;
use nika_platform::user::{Owner, current_owner};

use crate::features::host::{self, HostService};
use crate::features::sessions::{Caps, Identity, Sessions};
use crate::shared::idle::IdleClock;
use crate::shared::instance::{Change, Instance, NoticeSink, Terms};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::Pipeline;
use crate::shared::server::{Connection, ConnectionWatch, Server};
use crate::shared::stages::{Args, Decode, Version};
use crate::{HostConfig, HostError, RunOutcome};

/// Serves the clients that come in on `listener`, for ever, on the calling thread. Only
/// connections of `owner` are served; any other is dropped unread.
pub(crate) fn serve(listener: &Listener, owner: &Owner) -> Infallible {
    assemble(owner.clone(), PROTO).serve(listener)
}

/// What wakes the host's main thread.
enum Event {
    Connection(Connection),
    Claim(Change),
}

/// Runs a host until it has idled for its limit or gives way.
pub(crate) fn run(config: &HostConfig, check: &dyn ServerCheck) -> Result<RunOutcome, HostError> {
    let (events, inbox) = mpsc::channel();
    let terms = Terms {
        proto: config.proto,
        check_every: config.inode_check_every,
        changes: claim_events(&events),
    };
    // E1.3 logs these notices.
    let silent: NoticeSink = Arc::new(|_| {});
    let claim = Instance::claim(&config.paths, &config.endpoint, check, silent, terms)?;
    let Some(instance) = claim else {
        return Ok(RunOutcome::AnotherHostRunning);
    };
    let owner = current_owner().map_err(FsError::from)?;
    let server = Arc::new(assemble(owner, config.proto).watched(connection_events(events)));
    accept(&server, instance.listener())?;
    // `instance` is dropped on the way out, which removes what is still the host's own.
    wait(&inbox, &server, config.idle_exit)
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

/// Waits until no connection has been open for `limit`, or until the claim ends. A listener the
/// watcher binds again is served like the first.
fn wait(
    inbox: &Receiver<Event>,
    server: &Arc<Server>,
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
            Ok(Event::Claim(Change::Rebound(listener))) => accept(server, listener)?,
            Ok(Event::Claim(Change::Replaced)) => return Ok(RunOutcome::AnotherHostRunning),
            Ok(Event::Claim(Change::Failed(error))) => return Err(error),
            // The limit passed. The channel cannot close: the server holds a sender.
            Err(_) => return Ok(RunOutcome::Exited),
        }
    }
}

/// The server for `owner`: the host's ops and the stages in front of them, announcing `proto`.
fn assemble(owner: Owner, proto: Proto) -> Server {
    let sessions = Arc::new(Sessions::new());
    let info = HostInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        pid: std::process::id(),
    };
    let service = Arc::new(HostService::new(info, Arc::clone(&sessions), proto));
    let table = Arc::new(host::register(OpTable::new(), &service));
    let pipeline = Arc::new(pipeline(&table, &sessions, proto));
    Server::new(owner, pipeline, table)
}

/// The stages, in the fixed order of the spec's chain: decode, protocol version, caller identity,
/// role cap, argument check. The frame size is checked before the pipeline, and E1.3 puts the
/// rate limit between the cap and the argument check.
fn pipeline(table: &Arc<OpTable>, sessions: &Arc<Sessions>, proto: Proto) -> Pipeline {
    let live = Arc::clone(sessions);
    Pipeline::new(vec![
        Box::new(Decode::new(table.ops())),
        Box::new(Version::new(proto, Box::new(move || live.agent_count()))),
        Box::new(Identity),
        Box::new(Caps),
        Box::new(Args::new(Arc::clone(table))),
    ])
}

#[cfg(test)]
mod tests {
    use nika_kernel::ops::OpName;

    use super::*;

    #[test]
    fn pos_stage_order_is_fixed() {
        let server = assemble(Owner::Uid(1000), PROTO);
        assert_eq!(
            server.stage_names(),
            ["decode", "version", "identity", "caps", "args"]
        );
    }

    #[test]
    fn pos_the_host_serves_exactly_its_four_ops() {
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
        // The ops without a handler in E1.2 are not served.
        assert!(table.get(OpName::AgentSpawn).is_none());
        assert!(table.get(OpName::HookDeliver).is_none());
    }
}
