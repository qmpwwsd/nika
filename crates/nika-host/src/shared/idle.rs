//! How long the host may still idle: the clock runs only while no connection is open and no agent
//! runs.

use std::time::{Duration, Instant};

/// Counts the open connections and the live agents, and remembers since when neither was there.
pub(crate) struct IdleClock {
    open: usize,
    agents: usize,
    since: Instant,
}

impl IdleClock {
    /// A clock with no connection open and no agent: the host idles from `now`.
    pub(crate) const fn new(now: Instant) -> Self {
        Self {
            open: 0,
            agents: 0,
            since: now,
        }
    }

    /// Takes the number of live agents the agent table now says. The last agent to end, with no
    /// connection open, starts the clock again at `now`.
    pub(crate) fn agents_changed(&mut self, live: usize, now: Instant) {
        let last_ended = self.agents > 0 && live == 0;
        self.agents = live;
        if last_ended && self.open == 0 {
            self.since = now;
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
    /// open or an agent runs.
    pub(crate) fn left(&self, limit: Duration, now: Instant) -> Option<Duration> {
        let idle = now.saturating_duration_since(self.since);
        (self.open == 0 && self.agents == 0).then(|| limit.saturating_sub(idle))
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
    fn neg_a_live_agent_stops_the_clock_with_no_connection_open() {
        let start = Instant::now();
        let mut clock = IdleClock::new(start);
        clock.agents_changed(1, after(start, 5));
        assert_eq!(clock.left(LIMIT, after(start, 500)), None);
        // Two agents, one ends: one still runs.
        clock.agents_changed(2, after(start, 6));
        clock.agents_changed(1, after(start, 7));
        assert_eq!(clock.left(LIMIT, after(start, 500)), None);
    }

    #[test]
    fn pos_the_last_agent_to_end_starts_the_whole_limit_again() {
        let start = Instant::now();
        let mut clock = IdleClock::new(start);
        clock.agents_changed(1, after(start, 5));

        clock.agents_changed(0, after(start, 100));

        assert_eq!(clock.left(LIMIT, after(start, 100)), Some(LIMIT));
        assert_eq!(
            clock.left(LIMIT, after(start, 130)),
            Some(Duration::from_secs(30))
        );
    }

    #[test]
    fn neg_an_agent_and_a_connection_each_hold_the_clock() {
        let start = Instant::now();
        let mut clock = IdleClock::new(start);
        clock.opened();
        clock.agents_changed(1, after(start, 1));

        // The connection closes, the agent runs on.
        clock.closed(after(start, 2));
        assert_eq!(clock.left(LIMIT, after(start, 500)), None);
        // The agent ends: the limit starts from there, not from the close.
        clock.agents_changed(0, after(start, 600));
        assert_eq!(clock.left(LIMIT, after(start, 600)), Some(LIMIT));
    }

    #[test]
    fn neg_an_agent_that_ends_while_a_connection_is_open_does_not_start_the_clock() {
        let start = Instant::now();
        let mut clock = IdleClock::new(start);
        clock.opened();
        clock.agents_changed(1, after(start, 1));

        clock.agents_changed(0, after(start, 50));
        assert_eq!(clock.left(LIMIT, after(start, 90)), None);
        // The connection is the one that ends it.
        clock.closed(after(start, 100));
        assert_eq!(clock.left(LIMIT, after(start, 100)), Some(LIMIT));
    }

    #[test]
    fn pos_the_same_count_twice_changes_nothing() {
        let start = Instant::now();
        let mut clock = IdleClock::new(start);
        clock.agents_changed(0, after(start, 10));
        assert_eq!(
            clock.left(LIMIT, after(start, 20)),
            Some(Duration::from_secs(40)),
            "no agent ever ran: the idle time is still from the start"
        );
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
