//! A host of another protocol major, and the restart that ends it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_platform::channel::{ConnectError, ServerCheckError};
use serde_json::{Value, json};

use super::super::HostLink as _;
use super::super::events::Limits;
use super::super::road::RoadError;
use super::super::state::LinkState;
use super::peer::{Asked, Do, Peer, PeerRoad, lock, well};
use super::{Rig, not_running};

fn proto_refused() -> Result<Value, (ErrorCode, Option<String>)> {
    Err((ErrorCode::Unsupported, Some("proto".to_owned())))
}

/// A host of protocol 2.0 with 3 agents until it is told to shut down (or `renew` is set), then
/// one of 1.0.
fn old_host(renew: &Arc<AtomicBool>) -> impl Fn(&Asked) -> Do + Send + Sync + 'static + use<> {
    let renewed = Arc::clone(renew);
    move |asked| {
        if renewed.load(Ordering::SeqCst) {
            return well(asked);
        }
        match asked.op.as_str() {
            "hello" if asked.args["proto"] == json!([2, 0]) => well(asked),
            "hello" => Do::Refuse(ErrorBody {
                code: ErrorCode::Unsupported,
                reason: Some("proto".to_owned()),
                detail: Some(json!({"proto": [2, 0], "agents": 3})),
            }),
            "shutdown" => {
                renewed.store(true, Ordering::SeqCst);
                Do::Reply(json!({}))
            }
            _ => well(asked),
        }
    }
}

/// A rig that has found the old host.
fn mismatched(road: &Arc<PeerRoad>) -> Rig {
    let rig = Rig::new(Arc::clone(road));
    rig.link.open();
    rig.link_is("connecting", None, None);
    rig.link_is("mismatch", None, Some(3));
    rig
}

#[test]
fn neg_another_major_is_a_mismatch_with_its_agents() {
    let peer = Peer::start(old_host(&Arc::default()));
    let road = PeerRoad::to(&peer);
    let rig = mismatched(&road);
    assert_eq!(rig.link.state(), LinkState::Mismatch { agents: 3 });
    for op in ["ping", "snapshot.get", "subscribe"] {
        assert_eq!(rig.call(op), proto_refused(), "{op}");
    }
    assert_eq!(road.starts.load(Ordering::SeqCst), 1);
}

#[test]
fn pos_restart_speaks_the_old_protocol_and_connects_again() {
    let peer = Peer::start(old_host(&Arc::default()));
    let rig = mismatched(&PeerRoad::to(&peer));

    assert_eq!(rig.link.restart_host(), Ok(()));

    rig.link_is("connecting", None, None);
    rig.link_is("online", None, None);
    let asked = peer.asked();
    let at = asked
        .iter()
        .position(|asked| asked.op == "shutdown")
        .unwrap();
    assert_eq!(asked[at].args, json!({"end_agents": true}));
    let hello = &asked[at - 1];
    assert_eq!((hello.conn, &hello.op[..]), (asked[at].conn, "hello"));
    assert_eq!(hello.args["proto"], json!([2, 0]));
}

#[test]
fn pos_restart_after_the_old_host_has_ended_starts_a_new_one() {
    let renew = Arc::default();
    let peer = Peer::start(old_host(&renew));
    let road = PeerRoad::to(&peer);
    let rig = mismatched(&road);
    renew.store(true, Ordering::SeqCst);
    lock(&road.faults).push_back(Some(not_running()));

    assert_eq!(rig.link.restart_host(), Ok(()));

    rig.link_is("connecting", None, None);
    rig.link_is("online", None, None);
    assert_eq!(road.starts.load(Ordering::SeqCst), 2);
    assert!(peer.asked().iter().all(|asked| asked.op != "shutdown"));
}

#[test]
fn neg_a_restart_whose_start_fails_is_offline_with_its_reason() {
    let peer = Peer::start(old_host(&Arc::default()));
    let road = PeerRoad::to(&peer);
    let rig = mismatched(&road);
    lock(&road.faults).extend([Some(not_running()), Some(not_running())]);

    let failed = rig.link.restart_host().map_err(|body| body.reason);

    assert_eq!(failed, Err(Some("not-running".to_owned())));
    rig.link_is("connecting", None, None);
    rig.link_is("offline", Some("not-running"), None);
}

/// A rig that has found the old host and waits `end` for it to end.
fn mismatched_waiting(road: &Arc<PeerRoad>, end: Duration) -> Rig {
    let limits = Limits {
        end,
        ..Limits::default()
    };
    let rig = Rig::within(Arc::clone(road), limits);
    rig.link.open();
    rig.link_is("connecting", None, None);
    rig.link_is("mismatch", None, Some(3));
    rig
}

#[test]
fn neg_an_old_host_that_stays_is_a_mismatch_again() {
    let old = old_host(&Arc::default());
    // It answers the order and stays as it was.
    let peer = Peer::start(move |asked| match asked.op.as_str() {
        "shutdown" => Do::Reply(json!({})),
        _ => old(asked),
    });
    let rig = mismatched_waiting(&PeerRoad::to(&peer), Duration::from_millis(300));

    assert_eq!(
        rig.link.restart_host().map_err(|body| body.reason),
        Err(Some("proto".to_owned()))
    );

    rig.link_is("connecting", None, None);
    rig.link_is("mismatch", None, Some(3));
}

#[test]
fn pos_an_old_host_that_goes_away_is_followed_by_the_new_one() {
    let peer = Peer::start(old_host(&Arc::default()));
    let road = PeerRoad::to(&peer);
    let rig = mismatched(&road);
    // The look before the order and the order itself connect; then nobody listens.
    lock(&road.faults).extend([None, None, Some(not_running())]);

    assert_eq!(rig.link.restart_host(), Ok(()));

    rig.link_is("connecting", None, None);
    rig.link_is("online", None, None);
    assert_eq!(road.starts.load(Ordering::SeqCst), 2);
}

#[test]
fn neg_a_dying_hosts_odd_answer_does_not_end_the_wait() {
    let peer = Peer::start(old_host(&Arc::default()));
    let road = PeerRoad::to(&peer);
    let rig = mismatched(&road);
    let odd = || {
        Some(RoadError::Connect(ConnectError::NotNika(
            ServerCheckError::Unreadable,
        )))
    };
    // Two looks meet it; a try made after the first would meet the second.
    lock(&road.faults).extend([None, None, odd(), odd()]);

    assert_eq!(rig.link.restart_host(), Ok(()));
}

#[test]
fn neg_one_silent_look_does_not_outlast_the_wait() {
    let old = old_host(&Arc::default());
    let ordered = AtomicBool::new(false);
    let silent = AtomicBool::new(false);
    let peer = Peer::start(move |asked| {
        if asked.op == "shutdown" {
            ordered.store(true, Ordering::SeqCst);
        } else if ordered.load(Ordering::SeqCst)
            && asked.op == "hello"
            && !silent.swap(true, Ordering::SeqCst)
        {
            return Do::Nothing;
        }
        old(asked)
    });
    let rig = mismatched_waiting(&PeerRoad::to(&peer), Duration::from_millis(300));
    let start = Instant::now();

    assert_eq!(rig.link.restart_host(), Ok(()));

    // The host has 10 s to answer; the look had only what was left of the wait.
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
}

/// The old host, with as many agents as `agents` says at each greeting.
fn counted(agents: &Arc<AtomicU32>) -> impl Fn(&Asked) -> Do + Send + Sync + 'static {
    let agents = Arc::clone(agents);
    let renewed = Arc::default();
    let old = old_host(&renewed);
    move |asked| match old(asked) {
        Do::Refuse(mut body) => {
            body.detail = Some(json!({"proto": [2, 0], "agents": agents.load(Ordering::SeqCst)}));
            Do::Refuse(body)
        }
        other => other,
    }
}

#[test]
fn pos_a_new_greeting_gives_the_count_of_now_and_tells_the_page() {
    let agents = Arc::new(AtomicU32::new(3));
    let peer = Peer::start(counted(&agents));
    let rig = mismatched(&PeerRoad::to(&peer));
    agents.store(6, Ordering::SeqCst);

    assert_eq!(rig.link.greet_again(), Some(6));

    rig.link_is("mismatch", None, Some(6));
    assert_eq!(rig.link.state(), LinkState::Mismatch { agents: 6 });
    assert!(peer.asked().iter().all(|asked| asked.op != "shutdown"));
}

#[test]
fn neg_a_greeting_that_finds_a_new_host_connects_to_it() {
    let renew = Arc::default();
    let peer = Peer::start(old_host(&renew));
    let rig = mismatched(&PeerRoad::to(&peer));
    renew.store(true, Ordering::SeqCst);

    assert_eq!(rig.link.greet_again(), None);

    rig.link_is("connecting", None, None);
    rig.link_is("online", None, None);
}

#[test]
fn neg_a_greeting_that_finds_no_host_is_offline() {
    let peer = Peer::start(old_host(&Arc::default()));
    let road = PeerRoad::to(&peer);
    let rig = mismatched(&road);
    lock(&road.faults).push_back(Some(not_running()));

    assert_eq!(rig.link.greet_again(), None);

    rig.link_is("offline", Some("not-running"), None);
}

#[test]
fn neg_there_is_nothing_to_restart_without_a_mismatch() {
    let peer = Peer::start(well);
    let rig = Rig::online(PeerRoad::to(&peer));
    let refused = rig.link.restart_host().map_err(|body| body.code);
    assert_eq!(refused, Err(ErrorCode::Conflict));
    assert_eq!(rig.link.state(), LinkState::Online);
    assert!(peer.asked().iter().all(|asked| asked.op != "shutdown"));
}
