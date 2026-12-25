//! Operations that wait for a connection: what they share, and for how long they wait.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::json;

use super::super::events::Limits;
use super::peer::{Peer, PeerRoad, lock, wait_for, well};
use super::{Answered, Rig, ask, not_running, unavailable};

/// Two pings while the link is offline: the second comes while the try of the first is under way.
/// When `fail` is set, that try finds no host. Both pings make one try between them.
fn two_pings(fail: bool) -> [Answered; 2] {
    let peer = Peer::start(well);
    let road = PeerRoad::to(&peer);
    lock(&road.faults).push_back(Some(not_running()));
    let rig = Rig::new(Arc::clone(&road));
    rig.link.open();
    rig.link_is("connecting", None, None);
    rig.link_is("offline", Some("not-running"), None);
    let before = road.starts.load(Ordering::SeqCst);
    let (release, gate) = mpsc::channel();
    *lock(&road.gate) = Some(gate);
    if fail {
        lock(&road.faults).push_back(Some(not_running()));
    }

    let link = &rig.link;
    let answers = thread::scope(|scope| {
        let first = scope.spawn(|| ask(link, "ping"));
        let second = scope.spawn(|| ask(link, "ping"));
        wait_for("both pings to wait", || link.waiting() == 2);
        release.send(()).unwrap();
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert_eq!(road.starts.load(Ordering::SeqCst), before + 1);
    answers
}

#[test]
fn pos_two_pings_start_one_host() {
    assert_eq!(two_pings(false), [Ok(json!({})), Ok(json!({}))]);
}

#[test]
fn neg_two_pings_share_one_failed_try() {
    let failed = unavailable("not-running");
    assert_eq!(two_pings(true), [failed.clone(), failed]);
}

#[test]
fn neg_an_operation_that_waited_too_long_is_never_sent() {
    let peer = Peer::start(well);
    let road = PeerRoad::to(&peer);
    let (release, gate) = mpsc::channel();
    *lock(&road.gate) = Some(gate);
    let limits = Limits {
        take: Duration::from_millis(200),
        ..Limits::default()
    };
    let rig = Rig::within(Arc::clone(&road), limits);
    rig.link.open();
    rig.link_is("connecting", None, None);

    assert_eq!(rig.call("status"), unavailable("closed"));

    release.send(()).unwrap();
    rig.link_is("online", None, None);
    assert_eq!(rig.call("ping"), Ok(json!({})));
    assert!(peer.asked().iter().all(|asked| asked.op != "status"));
}
