//! What the host does when an agent's process has ended, beyond what the agent table does.
//!
//! The start road knows one [`ExitObserver`] (Ruling T6-2). This is the host's: the hook router
//! first, which answers the agent's held permission request at once, then the rate limiter, which
//! lets go of the agent's two buckets, then whatever the OS adapter keeps for the agent (the job of
//! an agent, on Windows). Each of them keeps something for an agent for as long as the host runs, so
//! without this every agent that ever ran would leave an entry behind in each.

use std::sync::Arc;

use nika_kernel::ids::AgentId;

use crate::features::sessions::{ExitObserver, OsPeerIdentity};
use crate::shared::limiter::RateLimiter;

/// Tells each of its observers, in order, that an agent has ended: the composite the start road
/// holds as its one exit observer.
pub(super) struct ExitChain {
    observers: Vec<Arc<dyn ExitObserver>>,
}

impl ExitChain {
    /// A chain that tells `observers`, first to last.
    pub(super) fn new(observers: Vec<Arc<dyn ExitObserver>>) -> Self {
        Self { observers }
    }
}

impl ExitObserver for ExitChain {
    fn exited(&self, id: &AgentId) {
        for observer in &self.observers {
            observer.exited(id);
        }
    }
}

/// Lets go of the rate buckets of an agent that has ended.
struct ForgetBuckets {
    limiter: Arc<RateLimiter>,
}

impl ExitObserver for ForgetBuckets {
    fn exited(&self, id: &AgentId) {
        self.limiter.forget_agent(id);
    }
}

/// The one exit observer of a host: `hooks` first, then the buckets of `limiter`, then `peers`.
pub(super) fn exit_observer(
    hooks: Arc<dyn ExitObserver>,
    limiter: &Arc<RateLimiter>,
    peers: Vec<Arc<dyn ExitObserver>>,
) -> Arc<dyn ExitObserver> {
    let mut observers = vec![
        hooks,
        Arc::new(ForgetBuckets {
            limiter: Arc::clone(limiter),
        }) as Arc<dyn ExitObserver>,
    ];
    observers.extend(peers);
    Arc::new(ExitChain::new(observers))
}

/// What `peers` keeps for each agent and lets go of when it ends: the job of the agent, on
/// Windows.
#[cfg(windows)]
pub(super) fn peer_exit(peers: &OsPeerIdentity) -> Vec<Arc<dyn ExitObserver>> {
    vec![peers.jobs() as Arc<dyn ExitObserver>]
}

/// What `peers` keeps for each agent and lets go of when it ends: nothing, off Windows (the process
/// tree is read from the OS each time).
#[cfg(not(windows))]
pub(super) fn peer_exit(_peers: &OsPeerIdentity) -> Vec<Arc<dyn ExitObserver>> {
    Vec::new()
}

#[cfg(test)]
mod tests;
