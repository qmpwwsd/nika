//! How long the host may still idle: the clock runs only while no connection is open.

use std::time::{Duration, Instant};

/// Counts the open connections and remembers when the last one closed.
pub(crate) struct IdleClock {
    open: usize,
    since: Instant,
}

impl IdleClock {
    /// A clock with no connection open: the host idles from `now`.
    pub(crate) const fn new(now: Instant) -> Self {
        Self {
            open: 0,
            since: now,
        }
    }

    /// Counts a connection that opened.
    pub(crate) fn opened(&mut self) {
        self.open += 1;
    }

    /// Counts a connection that closed; the last one starts the clock again at `now`.
    pub(crate) fn closed(&mut self, now: Instant) {
        self.open = self.open.saturating_sub(1);
        if self.open == 0 {
            self.since = now;
        }
    }

    /// The time left of `limit` at `now`, zero when it has passed; `None` while a connection is
    /// open.
    pub(crate) fn left(&self, limit: Duration, now: Instant) -> Option<Duration> {
        let idle = now.saturating_duration_since(self.since);
        (self.open == 0).then(|| limit.saturating_sub(idle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_secs(60);

    fn after(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn pos_a_new_clock_idles_from_its_start() {
        let start = Instant::now();
        let clock = IdleClock::new(start);
        assert_eq!(clock.left(LIMIT, start), Some(LIMIT));
        assert_eq!(
            clock.left(LIMIT, after(start, 20)),
            Some(Duration::from_secs(40))
        );
        assert_eq!(clock.left(LIMIT, after(start, 90)), Some(Duration::ZERO));
    }

    #[test]
    fn neg_an_open_connection_stops_the_clock() {
        let start = Instant::now();
        let mut clock = IdleClock::new(start);
        clock.opened();
        clock.opened();
        assert_eq!(clock.left(LIMIT, after(start, 90)), None);
        clock.closed(after(start, 91));
        assert_eq!(clock.left(LIMIT, after(start, 200)), None);
    }

    #[test]
    fn pos_the_clock_starts_again_when_the_last_connection_closes() {
        let start = Instant::now();
        let mut clock = IdleClock::new(start);
        clock.opened();
        clock.closed(after(start, 100));
        assert_eq!(
            clock.left(LIMIT, after(start, 130)),
            Some(Duration::from_secs(30))
        );
    }
}
