//! A bound on how often the host logs one kind of event that a client can cause as often as it
//! likes: a refused connection, a forbidden op.
//!
//! A [`Throttle`] lets one line through per [`LOG_WINDOW`] and counts the events it holds back, so
//! the next line can say how many there were. A burst therefore costs one line, not one line per
//! event, and a client cannot fill the log (or rotate the older lines out of it) by refusing
//! itself in a loop.
//!
//! The events held back at the end of a burst are written only by a later event: when none comes,
//! the last `suppressed` events of the burst are never written. The log prefers to lose that tail
//! to a timer thread that exists only to flush it.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::shared::clock::Clock;

/// How long after a line the same kind of event writes its next one.
pub(crate) const LOG_WINDOW: Duration = Duration::from_secs(10);

/// What a [`Throttle`] remembers.
struct State {
    /// When the last line was let through; none before the first event.
    written_at: Option<Instant>,
    /// The events held back since that line.
    suppressed: u64,
}

/// The throttle of one kind of event.
pub(crate) struct Throttle {
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

impl Throttle {
    /// A throttle that has seen no event, reading the time from `clock`.
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            state: Mutex::new(State {
                written_at: None,
                suppressed: 0,
            }),
        }
    }

    /// Tells what to do with an event that just happened: `Some(n)` writes its line with
    /// `suppressed=n`, `None` holds it back and counts it.
    pub(crate) fn admit(&self) -> Option<u64> {
        let now = self.clock.now();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let open = state
            .written_at
            .is_none_or(|at| now.saturating_duration_since(at) >= LOG_WINDOW);
        if open {
            state.written_at = Some(now);
            Some(std::mem::take(&mut state.suppressed))
        } else {
            state.suppressed = state.suppressed.saturating_add(1);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::shared::clock::FakeClock;

    use super::*;

    fn throttle() -> (Arc<FakeClock>, Throttle) {
        let clock = Arc::new(FakeClock::new());
        (Arc::clone(&clock), Throttle::new(clock))
    }

    #[test]
    fn pos_the_first_event_is_written_with_nothing_suppressed() {
        let (_clock, throttle) = throttle();

        assert_eq!(throttle.admit(), Some(0));
    }

    #[test]
    fn neg_1000_events_in_one_window_write_one_line() {
        let (_clock, throttle) = throttle();

        let written: Vec<u64> = (0..1000).filter_map(|_| throttle.admit()).collect();

        assert_eq!(written, [0]);
    }

    #[test]
    fn pos_the_next_event_after_the_window_writes_with_the_count() {
        let (clock, throttle) = throttle();
        for _ in 0..1000 {
            let _ = throttle.admit();
        }

        clock.advance(LOG_WINDOW);

        assert_eq!(throttle.admit(), Some(999));
        // The count starts again.
        assert_eq!(throttle.admit(), None);
        clock.advance(LOG_WINDOW);
        assert_eq!(throttle.admit(), Some(1));
    }

    #[test]
    fn neg_an_event_just_before_the_window_ends_is_held_back() {
        let (clock, throttle) = throttle();
        assert_eq!(throttle.admit(), Some(0));

        clock.advance(LOG_WINDOW.saturating_sub(Duration::from_millis(1)));

        assert_eq!(throttle.admit(), None);
        clock.advance(Duration::from_millis(1));
        assert_eq!(throttle.admit(), Some(1));
    }

    #[test]
    fn pos_the_window_runs_from_the_last_line_not_from_the_last_event() {
        let (clock, throttle) = throttle();
        assert_eq!(throttle.admit(), Some(0));
        clock.advance(Duration::from_secs(6));
        assert_eq!(throttle.admit(), None);

        clock.advance(Duration::from_secs(4));

        assert_eq!(throttle.admit(), Some(1));
    }

    #[test]
    fn pos_a_quiet_window_writes_with_nothing_suppressed() {
        let (clock, throttle) = throttle();
        assert_eq!(throttle.admit(), Some(0));

        clock.advance(LOG_WINDOW * 3);

        assert_eq!(throttle.admit(), Some(0));
    }

    #[test]
    fn pos_each_throttle_counts_on_its_own() {
        let clock = Arc::new(FakeClock::new());
        let one = Throttle::new(Arc::clone(&clock) as Arc<dyn Clock>);
        let other = Throttle::new(clock);
        for _ in 0..5 {
            let _ = one.admit();
        }

        assert_eq!(other.admit(), Some(0));
    }
}
