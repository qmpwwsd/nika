//! The host's hook plumbing: the loopback listener, the router behind it and the threads between
//! them. The host starts it once it has the claim and drops it on every way out. Dropping it stops
//! new hooks, lets go every held permission request with `{}` and waits, within a bound, until the
//! answers are on their sockets (Ruling P4): Claude falls back to its own dialog, and no request
//! waits on a host that has gone.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::features::agents::HookTargets;
use crate::features::hooks::{
    ChannelIngress, H1Handle, H1Limits, H1Listener, H1Wiring, HookAuth, HookChannel, HookLog,
    HookRefusals, HookRouter, Parker,
};
use crate::features::sessions::{ClaudeRuntime, ExitObserver, HookTarget, Sessions};
use crate::shared::clock::Clock;
use crate::shared::log::{HostLog, LogEvent};
use crate::shared::throttle::Throttle;
use crate::{HostError, Transport};

/// The most the exit waits for the parker thread to write the answers it still has. A bound, not a
/// pause: the wait ends when the last answer is written.
const DRAIN: Duration = Duration::from_secs(3);

/// How often the ticker lets go the holds that have run out.
const TICK: Duration = Duration::from_secs(1);

/// Where the hooks of the agents the host starts go: a value of the transport and the port, which
/// the spawner asks with the path of the `nika` it found.
#[derive(Debug, Clone, Copy)]
pub(super) struct HookWiring {
    transport: Transport,
    port: u16,
}

impl HookTargets for HookWiring {
    fn target(&self, nika: &Path) -> HookTarget {
        match self.transport {
            Transport::H1 => HookTarget::Http { port: self.port },
            Transport::H2 => HookTarget::Command {
                nika: nika.to_path_buf(),
            },
        }
    }
}

/// The listener and the router of a running host.
pub(super) struct Hooks {
    port: u16,
    listener: H1Handle,
    router: Arc<HookRouter>,
    channel: HookChannel,
    closed: Arc<AtomicBool>,
}

impl Hooks {
    /// Starts the hook plumbing on the listener `bind` gave: the parker, the router thread, the
    /// ticker and the accept thread. A hold lasts `hold_timeout`.
    ///
    /// # Errors
    ///
    /// [`HostError::Hooks`] when the listener could not be bound or a thread could not be started:
    /// the host then does not serve, so that no agent is given a hook URL for a port that nobody
    /// listens on.
    pub(super) fn start(
        sessions: Arc<Sessions>,
        clock: Arc<dyn Clock>,
        log: Arc<HostLog>,
        hold_timeout: Duration,
        bind: io::Result<H1Listener>,
    ) -> Result<Self, HostError> {
        let fail = |error: io::Error| HostError::Hooks(error.kind());
        let listener = bind.map_err(fail)?;
        let port = listener.port();
        let refusals = refusal_log(Arc::clone(&log), Arc::clone(&clock));
        let to_log: HookLog = Arc::new(move |event| log.write(event));
        let router = Arc::new(HookRouter::new(
            Arc::clone(&sessions) as _,
            Arc::new(ClaudeRuntime),
            clock,
            to_log,
            Arc::clone(&refusals),
            hold_timeout,
        ));
        let (ingress, sink) = ChannelIngress::new();
        let parker = Parker::start().map_err(fail)?;
        let closed = Arc::new(AtomicBool::new(false));
        let routing = Arc::clone(&router);
        thread::Builder::new()
            .name("hook-router".to_owned())
            .spawn(move || routing.run(&ingress))
            .map_err(fail)?;
        let ticking = Arc::clone(&router);
        let stopped = Arc::clone(&closed);
        thread::Builder::new()
            .name("hook-ticker".to_owned())
            .spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    thread::sleep(TICK);
                    ticking.tick();
                }
            })
            .map_err(fail)?;
        let channel = HookChannel::new(sink.clone(), parker.clone());
        let wiring = H1Wiring {
            sink,
            auth: token_check(sessions),
            parker,
            refusals,
            limits: H1Limits::default(),
        };
        let listener = listener.start(wiring).map_err(fail)?;
        Ok(Self {
            port,
            listener,
            router,
            channel,
            closed,
        })
    }

    /// The front of the second transport, `hook.deliver` over the local channel.
    pub(super) fn channel(&self) -> HookChannel {
        self.channel.clone()
    }

    /// The port that hooks are posted to, `127.0.0.1:<port>`.
    pub(super) fn port(&self) -> u16 {
        self.port
    }

    /// Where the hooks of an agent go when the host uses `transport`: the listener's port for H1,
    /// the host's own `nika` for H2. The value holds no reference to the listener, so the host
    /// keeps the listener where it can close it.
    pub(super) fn wiring(&self, transport: Transport) -> HookWiring {
        HookWiring {
            transport,
            port: self.port(),
        }
    }

    /// Told when an agent's process is gone: it lets go the agent's held permission request.
    pub(super) fn exit(&self) -> Arc<dyn ExitObserver> {
        Arc::clone(&self.router) as Arc<dyn ExitObserver>
    }

    /// Stops new hooks, lets go every hold with `{}` and waits for the answers to be written, for
    /// at most [`DRAIN`]. Calling it again does nothing.
    pub(super) fn close(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        // In this order: nothing new reaches the router, then the holds go, then the parker thread
        // writes them while this waits. A call that was already on its way meets a router that is
        // closed and is answered `{}` at once.
        self.listener.stop();
        self.router.release_all();
        drain(
            DRAIN,
            [
                &|left| {
                    let _ = self.listener.wait_replies(left);
                },
                &|left| {
                    let _ = self.channel.wait_replies(left);
                },
            ],
        );
    }
}

/// Runs both waits against one deadline, `limit` from now: each is given what is left of it.
fn drain(limit: Duration, waits: [&dyn Fn(Duration); 2]) {
    let started = Instant::now();
    for wait in waits {
        wait(limit.saturating_sub(started.elapsed()));
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
pub(super) mod tests;

/// The token check of the listener: the agent table is the one place a hook token is compared.
fn token_check(sessions: Arc<Sessions>) -> HookAuth {
    Arc::new(move |token| sessions.by_hook_token(token))
}

/// The sink that writes every refused hook to the log, for the listener and the router alike. A
/// client can cause refusals as often as it likes, so at most one line is written in each
/// `LOG_WINDOW` of 10 seconds, and it says how many were left out since the one before (see
/// `shared::throttle`).
fn refusal_log(log: Arc<HostLog>, clock: Arc<dyn Clock>) -> HookRefusals {
    let throttle = Throttle::new(clock);
    Arc::new(move |status, reason| {
        if let Some(suppressed) = throttle.admit() {
            log.write(LogEvent::HookRefused {
                status,
                reason,
                suppressed,
            });
        }
    })
}
