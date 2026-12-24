//! The host's clock, which the rate limit and the other parts that take a [`Clock`] read, so a
//! test can move time by hand.

use std::time::{Instant, SystemTime, UNIX_EPOCH};
#[cfg(test)]
use std::{
    sync::{Mutex, PoisonError},
    time::Duration,
};

use nika_platform::backup::iso_stamp;

/// Tells the time.
pub(crate) trait Clock: Send + Sync {
    /// The moment it is now. It never goes back.
    fn now(&self) -> Instant;

    /// The wall-clock time now, in milliseconds since 1970 (UTC). It is for what the host shows
    /// to others, such as the time a status changed; ages are measured with [`now`](Self::now),
    /// which does not jump. A time before 1970 reads as 0.
    fn unix_ms(&self) -> u64;
}

/// The wall-clock time of `clock` as nika's files store it: `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub(crate) fn iso_now(clock: &dyn Clock) -> String {
    iso_stamp(clock.unix_ms())
}

/// The machine's monotonic clock, and its wall clock for [`Clock::unix_ms`].
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn unix_ms(&self) -> u64 {
        unix_ms_of(SystemTime::now())
    }
}

/// `time` in milliseconds since 1970: 0 for a time before 1970, and the largest `u64` for one too
/// far ahead to count.
fn unix_ms_of(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}

/// The wall-clock time of a new [`FakeClock`], in milliseconds since 1970: a fixed moment in
/// 2023, so that no test depends on when it runs.
#[cfg(test)]
const FAKE_UNIX_BASE_MS: u64 = 1_700_000_000_000;

/// A clock for tests: it stands still until [`advance`](Self::advance) moves it. Its wall-clock
/// time starts at a fixed base and moves with it.
#[cfg(test)]
pub(crate) struct FakeClock {
    start: Instant,
    ahead: Mutex<Duration>,
}

#[cfg(test)]
impl FakeClock {
    /// A clock that stands at the moment it is made.
    pub(crate) fn new() -> Self {
        Self {
            start: Instant::now(),
            ahead: Mutex::new(Duration::ZERO),
        }
    }

    /// Moves the clock forward by `by`.
    pub(crate) fn advance(&self, by: Duration) {
        *self.ahead.lock().unwrap_or_else(PoisonError::into_inner) += by;
    }

    /// Moves the clock back by `by`, at most to the moment it was made.
    pub(crate) fn rewind(&self, by: Duration) {
        let mut ahead = self.ahead.lock().unwrap_or_else(PoisonError::into_inner);
        *ahead = ahead.saturating_sub(by);
    }

    /// How far the clock has been moved.
    fn ahead(&self) -> Duration {
        *self.ahead.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.start + self.ahead()
    }

    fn unix_ms(&self) -> u64 {
        let ahead = u64::try_from(self.ahead().as_millis()).unwrap_or(u64::MAX);
        FAKE_UNIX_BASE_MS.saturating_add(ahead)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{Clock, FAKE_UNIX_BASE_MS, FakeClock, SystemClock, iso_now, unix_ms_of};

    #[test]
    fn pos_the_time_of_a_clock_is_written_as_nika_s_files_store_it() {
        assert_eq!(iso_now(&FakeClock::new()), "2023-11-14T22:13:20.000Z");
    }

    /// The milliseconds since 1970 that the standard library gives now.
    fn real_unix_ms() -> u128 {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        since.as_millis()
    }

    #[test]
    fn pos_the_system_clock_gives_the_milliseconds_since_1970() {
        let before = real_unix_ms();
        let read = u128::from(SystemClock.unix_ms());
        let after = real_unix_ms();
        assert!((before..=after).contains(&read), "{before} {read} {after}");
    }

    #[test]
    fn pos_a_time_after_1970_is_its_milliseconds() {
        let at = UNIX_EPOCH + Duration::from_micros(1_500_999);
        assert_eq!(unix_ms_of(at), 1_500);
        assert_eq!(unix_ms_of(UNIX_EPOCH), 0);
    }

    #[test]
    fn neg_a_time_before_1970_is_zero_and_does_not_panic() {
        assert_eq!(unix_ms_of(UNIX_EPOCH - Duration::from_secs(1)), 0);
        assert_eq!(unix_ms_of(UNIX_EPOCH - Duration::from_millis(1)), 0);
    }

    #[test]
    fn pos_the_fake_clock_starts_at_a_fixed_base_and_follows_advance() {
        let clock = FakeClock::new();
        assert_eq!(clock.unix_ms(), FAKE_UNIX_BASE_MS);
        clock.advance(Duration::from_millis(2_500));
        assert_eq!(clock.unix_ms(), FAKE_UNIX_BASE_MS + 2_500);
        clock.advance(Duration::from_secs(600));
        assert_eq!(clock.unix_ms(), FAKE_UNIX_BASE_MS + 602_500);
    }

    #[test]
    fn neg_the_fake_clock_stands_still_and_does_not_read_the_real_time() {
        let first = FakeClock::new();
        std::thread::sleep(Duration::from_millis(5));
        let second = FakeClock::new();
        assert_eq!(first.unix_ms(), second.unix_ms());
        assert_eq!(first.unix_ms(), first.unix_ms());
    }
}
