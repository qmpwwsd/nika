//! A wait for a request that itself waits on the test clock.

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use super::WAIT;
use crate::features::sessions::Rig;

/// Moves the test clock in steps until the answer arrives, and gives it with the time moved, in
/// ms. However late the request's thread starts, its wait runs out. Fails after `WAIT`.
pub(in crate::features::control::app) fn on_the_test_clock<T>(
    rig: &Rig,
    answer: &Receiver<T>,
) -> (T, u64) {
    let since = Instant::now();
    let mut moved = 0;
    loop {
        rig.advance(500);
        moved += 500;
        if let Ok(answer) = answer.recv_timeout(Duration::from_millis(20)) {
            return (answer, moved);
        }
        assert!(since.elapsed() < WAIT, "no answer after {moved} ms");
    }
}
