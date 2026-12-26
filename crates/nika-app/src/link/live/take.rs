//! Which operation gets a connection of the pair, and how long it waits for it.

use std::sync::PoisonError;
use std::time::Instant;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::proto::PROTO_REASON;

use super::super::events::{Side, closed};
use super::super::state::LinkState;
use super::{LiveLink, unavailable};
use crate::commands::refusal;

impl LiveLink {
    /// Takes the connection `slot` for one request. Only a `ping` starts a host, and all the
    /// pings that wait share one try. The wait has one end for all of it: nothing is taken, and
    /// so nothing is sent, after it.
    pub(super) fn take(&self, ping: bool, slot: usize) -> Result<(u64, Side), ErrorBody> {
        let since = Instant::now();
        let mut core = self.lock();
        let mut tried = false;
        loop {
            // Looked at before the connection is, which may have come free in the same moment.
            let left = self.limits.take.saturating_sub(since.elapsed());
            if left.is_zero() {
                return Err(closed());
            }
            match core.state {
                LinkState::Online => {
                    let number = core.number;
                    let side = core.pair.as_mut().and_then(|pair| pair.sides[slot].take());
                    if let Some(side) = side {
                        return Ok((number, side));
                    }
                }
                LinkState::Connecting => tried |= core.starting,
                LinkState::Offline { reason } => {
                    if !ping || tried {
                        return Err(unavailable(reason));
                    }
                    tried = true;
                    self.begin(&mut core, true, None);
                    continue;
                }
                LinkState::Mismatch { .. } => {
                    return Err(refusal(ErrorCode::Unsupported, Some(PROTO_REASON)));
                }
            }
            #[cfg(all(test, feature = "test-fakes"))]
            {
                core.waiting += 1;
            }
            core = self
                .changed
                .wait_timeout(core, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            #[cfg(all(test, feature = "test-fakes"))]
            {
                core.waiting -= 1;
            }
        }
    }

    pub(super) fn put_back(&self, number: u64, slot: usize, side: Side) {
        let mut core = self.lock();
        if number == core.number
            && let Some(pair) = core.pair.as_mut()
        {
            pair.sides[slot] = Some(side);
            self.changed.notify_all();
        }
    }
}
