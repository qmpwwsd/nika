//! How often each caller may ask (S7): one token bucket for each caller.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use nika_kernel::ids::AgentId;

use crate::shared::clock::Clock;

/// How many requests a second a caller may go on sending (picked by the owner, R-28).
pub(crate) const RATE_PER_SEC: u32 = 50;

/// How many requests a caller may send at once (picked by the owner, R-28).
pub(crate) const RATE_BURST: u32 = 100;

/// Whom a limit counts for: every connection of the same caller shares it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum CallerKey {
    /// The desktop app.
    App,
    /// The user's command line.
    User,
    /// An agent.
    Agent(AgentId),
    /// An agent's hooks.
    Hook(AgentId),
    /// A claude that nika does not own.
    Outside,
}

/// A token bucket for each caller: it holds `burst` tokens, a request takes one, and `per_sec` of
/// them come back each second.
///
/// A bucket is kept as the moment it will be full again. Each token taken moves that moment one
/// token's time on, so the part of a token that has come back is never lost.
pub(crate) struct RateLimiter {
    /// The time one token takes to come back.
    token: Duration,
    /// How far ahead of now a bucket that still has a token may be full again.
    reach: Duration,
    clock: Arc<dyn Clock>,
    full_at: Mutex<HashMap<CallerKey, Instant>>,
}

impl RateLimiter {
    /// A limiter that lets a caller send `burst` requests at once and `per_sec` a second after
    /// that, by the time of `clock`. A `per_sec` or a `burst` of 0 counts as 1.
    pub(crate) fn new(per_sec: u32, burst: u32, clock: Arc<dyn Clock>) -> Self {
        let token = Duration::from_secs(1) / per_sec.max(1);
        Self {
            token,
            reach: token * burst.saturating_sub(1),
            clock,
            full_at: Mutex::new(HashMap::new()),
        }
    }

    /// Takes a token from the bucket of `key`; `false` when it holds none.
    pub(crate) fn take(&self, key: CallerKey) -> bool {
        let now = self.clock.now();
        let mut buckets = self.full_at.lock().unwrap_or_else(PoisonError::into_inner);
        let full_at = buckets.entry(key).or_insert(now);
        let due = (*full_at).max(now);
        if due.saturating_duration_since(now) > self.reach {
            return false;
        }
        *full_at = due + self.token;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::clock::FakeClock;

    /// The limiter the host has, on a clock that only the test moves.
    fn limiter() -> (RateLimiter, Arc<FakeClock>) {
        let clock = Arc::new(FakeClock::new());
        let limiter = RateLimiter::new(RATE_PER_SEC, RATE_BURST, Arc::clone(&clock) as _);
        (limiter, clock)
    }

    /// How many of `tries` requests of `key` are let through.
    fn passed(limiter: &RateLimiter, key: &CallerKey, tries: u32) -> u32 {
        (0..tries)
            .map(|_| u32::from(limiter.take(key.clone())))
            .sum()
    }

    fn agent(byte: u8) -> CallerKey {
        CallerKey::Agent(AgentId::from_bytes([byte; 8]))
    }

    #[test]
    fn neg_rate_limit_is_per_caller() {
        let (limiter, _clock) = limiter();
        assert_eq!(passed(&limiter, &CallerKey::User, 100), 100);
        assert!(!limiter.take(CallerKey::User), "the 101st at one instant");
        let others = [
            CallerKey::App,
            CallerKey::Outside,
            agent(1),
            agent(2),
            CallerKey::Hook(AgentId::from_bytes([1; 8])),
        ];
        for other in others {
            assert!(limiter.take(other.clone()), "{other:?}");
        }
        assert!(!limiter.take(CallerKey::User), "still over its own limit");
    }

    #[test]
    fn pos_rate_refills_over_time() {
        let (limiter, clock) = limiter();
        assert_eq!(passed(&limiter, &CallerKey::User, 101), 100);
        clock.advance(Duration::from_millis(20));
        assert_eq!(
            passed(&limiter, &CallerKey::User, 2),
            1,
            "one token in 20 ms"
        );
        clock.advance(Duration::from_millis(10));
        assert!(!limiter.take(CallerKey::User), "half a token is none");
        clock.advance(Duration::from_millis(10));
        assert!(limiter.take(CallerKey::User), "the two halves add up");
    }

    #[test]
    fn neg_a_long_pause_fills_the_bucket_to_the_burst_and_no_more() {
        let (limiter, clock) = limiter();
        assert_eq!(passed(&limiter, &CallerKey::User, 101), 100);
        clock.advance(Duration::from_secs(3600));
        assert_eq!(passed(&limiter, &CallerKey::User, 101), 100);
    }
}
