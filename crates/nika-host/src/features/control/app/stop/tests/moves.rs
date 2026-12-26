//! A Stop while the screen moves on its own: the turn that ends, output without a pause, and what
//! comes between the two Escapes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;
use crate::shared::clock::Clock;

/// Opens a frame that nothing closes: the output that has arrived is never all shown.
const BEGIN_FRAME: &[u8] = b"\x1b[?2026h";

#[test]
fn neg_a_turn_that_ends_after_the_reading_gets_no_escape() {
    let agent = Agent::with(busy());
    agent
        .rig
        .after_readings(&writer(&agent), |n| (n == 1).then_some(Act::Busy(false)));

    assert_eq!(reason(stop(&agent)), "not-busy");

    assert_eq!(log(&agent), b"");
}

#[test]
fn neg_a_turn_that_ends_before_the_second_escape_gets_none() {
    let agent = Agent::with(insert());
    agent
        .rig
        .after_readings(&writer(&agent), |n| (n == 2).then_some(Act::Busy(false)));

    assert_eq!(stop(&agent), stopped(1));

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_screen_lost_before_the_second_escape_says_that_one_went_out() {
    let agent = Agent::over(Rig::breaks_on(insert(), b"boom"));
    agent
        .rig
        .after_readings(&writer(&agent), |n| (n == 2).then(|| typed("boom")));

    assert_eq!(reason_after_one(stop(&agent)), "unavailable");

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_an_undo_hold_that_begins_before_the_second_escape_says_that_one_went_out() {
    let agent = Agent::with(insert());
    let writer = writer(&agent);
    let rated = Arc::downgrade(&writer);
    agent.rig.after_readings(&writer, move |n| {
        if n == 2 {
            rated.upgrade().unwrap().hold_undo();
        }
        None
    });

    assert_eq!(reason_after_one(stop(&agent)), "survey-undo");

    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_a_screen_unread_before_the_second_escape_is_no_success() {
    let agent = Agent::with(insert());
    let terminal = Arc::downgrade(&agent.rig.terminal);
    agent.rig.after_readings(&writer(&agent), move |n| {
        if n == 2 {
            let rows = [
                "\u{2500}".repeat(120),
                "  Allow external CLAUDE.md file imports?".to_owned(),
                "  \u{276f} No, disable external imports".to_owned(),
                "    Yes, allow external imports".to_owned(),
                "  enter to confirm \u{b7} esc to disable".to_owned(),
            ];
            let drawn = format!("\x1b[2J\x1b[H{}", rows.join("\r\n"));
            terminal.upgrade().unwrap().feed(drawn.as_bytes());
        }
        None
    });

    assert_eq!(reason_after_one(stop(&agent)), "screen-unclear");

    assert_eq!(log(&agent), ESC);
}

// The time limit of one Stop.

/// After reading `n` the test clock moves by `steps[n - 1]` ms, and the screen changes; a step of
/// 0 changes nothing. It counts the readings.
fn slow_changes(agent: &Agent, steps: &'static [u64]) -> Arc<AtomicUsize> {
    let readings = Arc::new(AtomicUsize::new(0));
    let (count, clock) = (Arc::clone(&readings), Arc::clone(&agent.rig.clock));
    agent.rig.after_readings(&writer(agent), move |n| {
        count.store(n, Ordering::SeqCst);
        let step = steps.get(n - 1).copied().filter(|step| *step > 0)?;
        clock.advance(Duration::from_millis(step));
        Some(typed("x"))
    });
    readings
}

#[test]
fn neg_after_3_seconds_of_changes_no_further_round_begins() {
    let agent = Agent::with(busy());
    let readings = slow_changes(&agent, &[900; 5]);

    // Only the changes move the clock.
    assert_eq!(reason(agent.service.stop(&agent.id)), "screen-changed");

    assert_eq!(readings.load(Ordering::SeqCst), 4);
    assert_eq!(log(&agent), b"");
}

#[test]
fn neg_the_time_of_the_first_escape_counts_for_the_second() {
    let agent = Agent::with(insert());
    // The second reading lets the first Escape out. The fifth passes the 3 s.
    let readings = slow_changes(&agent, &[900, 0, 900, 900, 900, 900]);

    assert_eq!(reason_after_one(stop(&agent)), "screen-changed");

    let made = readings.load(Ordering::SeqCst);
    assert!(made <= 5, "{made} readings");
    assert_eq!(log(&agent), ESC);
}

#[test]
fn neg_the_wait_for_unread_output_ends_with_the_time_limit() {
    let agent = Agent::with(busy());
    let clock = Arc::clone(&agent.rig.clock);
    let terminal = Arc::downgrade(&agent.rig.terminal);
    let since = clock.now();
    let moving = Arc::clone(&clock);
    agent.rig.after_readings(&writer(&agent), move |n| {
        // The third reading stands at 2.95 s, and output that is never shown follows it.
        moving.advance(Duration::from_millis(if n < 3 { 1000 } else { 950 }));
        if n < 3 {
            return Some(typed("x"));
        }
        terminal.upgrade().unwrap().feed(BEGIN_FRAME);
        None
    });

    assert_eq!(reason(stop(&agent)), "screen-changed");

    // Without the limit it waits until that reading is a second old.
    let took = clock.now() - since;
    assert!(took < Duration::from_millis(3700), "{took:?}");
    assert_eq!(log(&agent), b"");
}

#[test]
fn pos_the_second_escape_has_its_first_round_after_the_time_is_over() {
    let agent = Agent::with(insert());
    let clock = Arc::clone(&agent.rig.clock);
    agent.rig.after_readings(&writer(&agent), move |n| match n {
        1..=4 => {
            clock.advance(Duration::from_millis(500));
            Some(typed("x"))
        }
        5 => {
            // The screen is calm now, and the first Escape goes out when the 3 s are over.
            clock.advance(Duration::from_millis(1000));
            None
        }
        _ => None,
    });

    assert_eq!(stop(&agent), stopped(2));

    assert_eq!(log(&agent), b"\x1b\x1b");
}

#[test]
fn pos_a_claude_that_writes_every_10_ms_is_stopped() {
    // In a test build one reading of the real model takes most of the 10 ms.
    let agent = Agent::over(Rig::reads_fast(busy()));
    let (terminal, machine) = (agent.rig.terminal.clone(), agent.rig.machine.clone());
    let done = Arc::new(AtomicBool::new(false));
    let enough = Arc::clone(&done);
    let (first, writes) = mpsc::channel();
    let stream = thread::spawn(move || {
        let since = Instant::now();
        while !enough.load(Ordering::SeqCst) && since.elapsed() < WAIT * 2 {
            let drawn = read(&machine).act(Act::Rows(vec!["one more row".to_owned()]));
            terminal.feed(&drawn);
            let _ = first.send(());
            thread::sleep(Duration::from_millis(10));
        }
    });
    writes.recv_timeout(WAIT).unwrap();

    let answer = stop(&agent);

    done.store(true, Ordering::SeqCst);
    stream.join().unwrap();
    assert_eq!(answer, stopped(1));
    assert_eq!(log(&agent), ESC);
}
