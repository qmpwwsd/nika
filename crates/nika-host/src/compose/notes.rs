use std::sync::Arc;
use std::sync::mpsc::Sender;

use nika_platform::paths::Paths;

use super::Event;
use crate::features::host::HardeningError;
use crate::features::sessions::StartLog;
use crate::shared::clock::Clock;
use crate::shared::instance::{Change, Notice, NoticeSink};
use crate::shared::log::{HostLog, LogEvent};
use crate::shared::server::{ConnectionWatch, RefusalSink, Refused, StopHook};
use crate::shared::throttle::Throttle;

/// Writes why the host could not harden itself, as well as it can: no log, no line.
pub(super) fn log_hardening_failed(paths: &Paths, failure: HardeningError) {
    if let Ok(log) = HostLog::open(paths) {
        log.write(LogEvent::HardeningFailed { code: failure.code });
    }
}

/// The log of the start road: it writes every event to the host's log, and an agent that starts or
/// ends also wakes the main thread, which reads the agent table again for the idle clock. Every
/// agent that is put in the table says `agent_started` and, when it is over, `agent_ended`, so the
/// two are never apart.
pub(super) fn lifecycle_log(log: Arc<HostLog>, events: Sender<Event>) -> StartLog {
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
pub(super) fn notice_log(log: Arc<HostLog>) -> NoticeSink {
    Arc::new(move |Notice::Rebound { what }| log.write(LogEvent::Rebound { what }))
}

/// The sink that writes what the server refuses to the log. A client can cause these as often as
/// it likes, so each kind writes at most one line in each `LOG_WINDOW` of 10 seconds, and the line
/// says how many of its kind were left out since the one before (see `shared::throttle`).
pub(super) fn refusal_log(log: Arc<HostLog>, clock: Arc<dyn Clock>) -> RefusalSink {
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
pub(super) fn log_hardening(log: &HostLog, policy: &'static str, linux: bool, yama: Option<u8>) {
    log.write(LogEvent::Hardening { policy, yama });
    if linux && matches!(yama, None | Some(0)) {
        log.write(LogEvent::YamaOff);
    }
}

/// Sends what the claim's watcher says to the main thread. A send can only fail after `run` has
/// gone.
pub(super) fn claim_events(events: &Sender<Event>) -> Box<dyn Fn(Change) + Send> {
    let events = events.clone();
    Box::new(move |change| drop(events.send(Event::Claim(change))))
}

/// Sends each connection that opens or closes to the main thread.
pub(super) fn connection_events(events: Sender<Event>) -> ConnectionWatch {
    Arc::new(move |change| drop(events.send(Event::Connection(change))))
}

/// Sends the server's call to stop to the main thread.
pub(super) fn shutdown_events(events: Sender<Event>) -> StopHook {
    Arc::new(move || drop(events.send(Event::Shutdown)))
}
