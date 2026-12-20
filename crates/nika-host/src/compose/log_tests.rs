//! What the host leaves in its log when it cannot harden itself, and what it writes about the
//! clients it refuses: at most one line per kind in each window, which counts what it left out.

use std::fs;
use std::io;

use nika_kernel::ops::OpName;
use nika_platform::testing::TempDir;

use super::tests::{FakeHardening, log_events, names_in, no_other_host, temp_config, temp_paths};
use super::*;
use crate::shared::clock::FakeClock;
use crate::shared::throttle::LOG_WINDOW;

/// The log of a host in a folder of its own, a fake clock and the sink that writes the host's
/// refusals to the one and counts by the other.
fn sink() -> (TempDir, Paths, Arc<FakeClock>, RefusalSink) {
    let temp = TempDir::new().unwrap();
    let paths = temp_paths(&temp);
    let clock = Arc::new(FakeClock::new());
    let log = Arc::new(HostLog::open(&paths).unwrap());
    let sink = refusal_log(log, Arc::clone(&clock) as Arc<dyn Clock>);
    (temp, paths, clock, sink)
}

const LIMIT: Refused = Refused::Connection { reason: "limit" };

const FORBIDDEN: Refused = Refused::Forbidden {
    op: OpName::Shutdown,
    caller: "user",
};

#[test]
fn neg_a_failure_with_no_number_logs_code_none_and_claims_nothing() {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    let refused = HardeningError {
        kind: io::ErrorKind::Other,
        code: None,
    };
    let hardening = FakeHardening::new(&config, Err(refused));

    let outcome = run_with(&config, &no_other_host(), &hardening);

    assert!(
        matches!(outcome, Err(HostError::Hardening(e)) if e == refused),
        "{outcome:?}"
    );
    assert!(!config.paths.run.exists(), "nothing was claimed");
    assert_eq!(names_in(&config.paths.state), ["logs"]);
    assert_eq!(log_events(&config.paths), ["hardening_failed code=none"]);
}

#[test]
fn neg_a_failure_while_the_log_cannot_be_opened_still_gives_the_hardening_error() {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    // A file where the state folder belongs: the log cannot be opened there.
    fs::write(&config.paths.state, "keep").unwrap();
    let refused = HardeningError {
        kind: io::ErrorKind::PermissionDenied,
        code: Some(5),
    };
    let hardening = FakeHardening::new(&config, Err(refused));

    let outcome = run_with(&config, &no_other_host(), &hardening);

    assert!(
        matches!(outcome, Err(HostError::Hardening(e)) if e == refused),
        "{outcome:?}"
    );
    assert_eq!(fs::read_to_string(&config.paths.state).unwrap(), "keep");
}

#[test]
fn neg_1000_refused_connections_in_one_window_write_one_line() {
    let (_temp, paths, _clock, sink) = sink();

    for _ in 0..1000 {
        sink(LIMIT);
    }

    assert_eq!(
        log_events(&paths),
        ["conn_refused reason=limit suppressed=0"]
    );
}

#[test]
fn pos_the_next_refusal_after_the_window_writes_what_was_left_out() {
    let (_temp, paths, clock, sink) = sink();
    for _ in 0..1000 {
        sink(LIMIT);
    }

    clock.advance(LOG_WINDOW);
    sink(LIMIT);

    assert_eq!(
        log_events(&paths),
        [
            "conn_refused reason=limit suppressed=0",
            "conn_refused reason=limit suppressed=999"
        ]
    );
}

#[test]
fn pos_a_forbidden_op_is_logged_with_its_op_and_its_caller() {
    let (_temp, paths, _clock, sink) = sink();

    sink(FORBIDDEN);

    assert_eq!(
        log_events(&paths),
        ["forbidden op=shutdown caller=user suppressed=0"]
    );
}

#[test]
fn neg_the_two_kinds_are_counted_apart() {
    let (_temp, paths, clock, sink) = sink();
    for _ in 0..1000 {
        sink(LIMIT);
    }
    // The connections used up their window, not the forbidden ops'.
    for _ in 0..3 {
        sink(FORBIDDEN);
    }

    clock.advance(LOG_WINDOW);
    sink(FORBIDDEN);
    sink(LIMIT);

    assert_eq!(
        log_events(&paths),
        [
            "conn_refused reason=limit suppressed=0",
            "forbidden op=shutdown caller=user suppressed=0",
            "forbidden op=shutdown caller=user suppressed=2",
            "conn_refused reason=limit suppressed=999"
        ]
    );
}
