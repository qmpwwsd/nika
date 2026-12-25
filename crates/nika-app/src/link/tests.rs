//! The live link against a real host, and against a scripted peer for what a real one never does.

mod gone;
mod host;
mod peer;
mod restart;
mod waiting;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use super::events::Limits;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::frame::MAX_FRAME_BYTES;
use nika_kernel::ops::OpName;
use nika_kernel::view::Snapshot;
use nika_platform::channel::{ChannelError, ConnectError, ServerCheckError};
use nika_platform::host_place::PlaceError;
use nika_platform::testing::TempDir;
use serde_json::{Value, json};

use super::HostLink;
use super::live::LiveLink;
use super::road::{Road, RoadError, connect_beside};
use super::state::{LinkState, PageEvent};
use crate::policy::{PageMay, page_may};
use host::HostRoad;
use peer::{DEADLINE, Do, Peer, PeerRoad, lock, wait_for, well};

/// A link and what the page was sent. The link's threads end with it.
struct Rig {
    link: Arc<LiveLink>,
    page: Receiver<PageEvent>,
    /// How long the page waits for an event.
    patience: Duration,
}

impl Rig {
    fn new(road: impl Road + 'static) -> Self {
        Self::within(road, Limits::default())
    }

    fn within(road: impl Road + 'static, limits: Limits) -> Self {
        let (tx, page) = mpsc::channel();
        let send = Arc::new(move |event| drop(tx.send(event)));
        let link = LiveLink::with_limits(Box::new(road), send, limits);
        Self {
            link,
            page,
            patience: DEADLINE,
        }
    }

    /// An online rig on a real host: a process takes a while to start on a busy machine.
    fn on_a_real_host(road: impl Road + 'static) -> Self {
        let mut rig = Self::new(road);
        rig.patience = Duration::from_secs(20);
        rig.open_online();
        rig
    }

    /// A rig that is online.
    fn online(road: impl Road + 'static) -> Self {
        let rig = Self::new(road);
        rig.open_online();
        rig
    }

    fn open_online(&self) {
        self.link.open();
        self.link_is("connecting", None, None);
        self.link_is("online", None, None);
    }

    fn next(&self) -> PageEvent {
        match self.page.recv_timeout(self.patience) {
            Ok(event) => event,
            Err(error) => panic!("waited in vain for a page event: {error}"),
        }
    }

    /// The next event is the link's, with these words.
    fn link_is(&self, state: &str, reason: Option<&str>, agents: Option<u32>) {
        let event = self.next();
        assert_eq!(event.ev, "shell.link");
        assert_eq!(
            event.data,
            json!({"state": state, "reason": reason, "agents": agents})
        );
    }

    fn call(&self, op: &str) -> Answered {
        ask(&self.link, op)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.link.close();
    }
}

/// The data of a call, or of its refusal the code and the reason.
type Answered = Result<Value, (ErrorCode, Option<String>)>;

/// A call with no arguments.
fn ask(link: &LiveLink, op: &str) -> Answered {
    let answer = link.call(op, json!({}));
    answer.map_err(|body| (body.code, body.reason))
}

fn unavailable(reason: &str) -> Answered {
    Err((ErrorCode::Unavailable, Some(reason.to_owned())))
}

fn not_running() -> RoadError {
    RoadError::Connect(ConnectError::NotRunning)
}

#[test]
fn pos_the_app_opens_a_host_that_is_off() {
    let road = HostRoad::new();
    let rig = Rig::on_a_real_host(Arc::clone(&road));
    assert_eq!(rig.link.state(), LinkState::Online);
    let answer = rig.link.call("snapshot.get", json!({})).unwrap();
    serde_json::from_value::<Snapshot>(answer).unwrap();
}

#[test]
fn pos_events_reach_the_page_in_order() {
    let road = HostRoad::new();
    let rig = Rig::on_a_real_host(Arc::clone(&road));
    let topics = json!({"topics": ["agents"]});
    let mut last = 0;
    for _ in 0..2 {
        rig.link.call("subscribe", topics.clone()).unwrap();
        let event = rig.next();
        assert_eq!(event.ev, "agents");
        assert!(event.seq > last, "{} after {last}", event.seq);
        last = event.seq;
        // A call in between still gets its own answer.
        let answer = rig.link.call("snapshot.get", json!({})).unwrap();
        serde_json::from_value::<Snapshot>(answer).unwrap();
        rig.link.call("unsubscribe", json!({})).unwrap();
    }
}

#[test]
fn pos_events_come_over_the_second_connection_as_the_host_sent_them() {
    let peer = Peer::start(|asked| {
        let event = |seq| json!({"ev": "agents", "seq": seq, "data": {"n": seq}});
        if asked.op == "subscribe" {
            Do::ReplyThen(json!({"topics": []}), vec![event(4), event(5), event(6)])
        } else {
            well(asked)
        }
    });
    let rig = Rig::online(PeerRoad::to(&peer));
    assert_eq!(rig.call("subscribe"), Ok(json!({"topics": []})));
    for seq in 4..=6 {
        let event = rig.next();
        assert_eq!((event.seq, event.data), (seq, json!({"n": seq})));
    }
    let asked = peer.asked();
    let subscribe = asked.iter().find(|asked| asked.op == "subscribe");
    assert_eq!(subscribe.map(|asked| asked.conn), Some(1));
}

#[test]
fn pos_subscribe_goes_over_the_second_connection() {
    let peer = Peer::start(well);
    let rig = Rig::online(PeerRoad::to(&peer));
    let ops = ["subscribe", "unsubscribe", "status"];
    for op in ops {
        let row = OpName::parse(op).map(page_may);
        assert_eq!(row, Some(PageMay::Ask), "{op}");
        assert!(rig.call(op).is_ok(), "{op}");
    }
    let asked = peer.asked();
    let conn_of = |op: &str| asked.iter().find(|a| a.op == op).map(|a| a.conn);
    assert_eq!(ops.map(conn_of), [Some(1), Some(1), Some(0)]);
}

#[test]
fn pos_a_page_that_listens_late_still_learns_the_state() {
    let peer = Peer::start(well);
    let rig = Rig::online(PeerRoad::to(&peer));
    rig.link.tell();
    rig.link_is("online", None, None);
}

#[test]
fn neg_an_event_or_an_end_of_an_older_pair_is_dropped() {
    let peer = Peer::start(well);
    let rig = Rig::online(PeerRoad::to(&peer));
    let old = rig.link.number();
    peer.hang_up(0);
    rig.link_is("connecting", None, None);
    rig.link_is("online", None, None);
    let event = |seq| PageEvent {
        ev: "agents".to_owned(),
        seq,
        data: json!({}),
    };
    // What a slow reader of the old pair does, once the new link is online.
    rig.link.deliver(old, event(1));
    rig.link.ended(old);
    rig.link.deliver(rig.link.number(), event(2));
    assert_eq!(rig.next(), event(2));
    assert_eq!(rig.link.state(), LinkState::Online);
}

#[test]
fn pos_an_ended_connection_closes_the_other_and_is_made_again() {
    let peer = Peer::start(well);
    let road = PeerRoad::to(&peer);
    let rig = Rig::online(Arc::clone(&road));
    peer.hang_up(1);
    rig.link_is("connecting", None, None);
    rig.link_is("online", None, None);
    wait_for("the calls connection to be closed", || peer.ended(0));
    assert_eq!(rig.call("ping"), Ok(json!({})));
    // The new connections were made without starting a host.
    assert_eq!(road.starts.load(Ordering::SeqCst), 1);
}

#[test]
fn neg_a_call_that_is_no_ping_starts_nothing() {
    let peer = Peer::start(well);
    let road = PeerRoad::to(&peer);
    lock(&road.faults).push_back(Some(not_running()));
    let rig = Rig::new(Arc::clone(&road));
    rig.link.open();
    rig.link_is("connecting", None, None);
    rig.link_is("offline", Some("not-running"), None);
    for op in ["snapshot.get", "status", "subscribe", "shutdown"] {
        assert_eq!(rig.call(op), unavailable("not-running"), "{op}");
    }
    assert_eq!(road.starts.load(Ordering::SeqCst), 1);
    assert!(peer.asked().is_empty());
}

#[test]
fn neg_a_host_that_dies_is_offline() {
    let peer = Peer::start(|asked| match asked.op.as_str() {
        "ping" => Do::Nothing,
        _ => well(asked),
    });
    let rig = Rig::online(PeerRoad::to(&peer));
    let link = &rig.link;
    thread::scope(|scope| {
        let pending = scope.spawn(|| ask(link, "ping"));
        wait_for("the peer to read the ping", || {
            peer.asked().iter().any(|asked| asked.op == "ping")
        });
        let died = Instant::now();
        peer.die();
        rig.link_is("connecting", None, None);
        rig.link_is("offline", Some("closed"), None);
        assert!(died.elapsed() < Duration::from_secs(2));
        assert_eq!(pending.join().unwrap(), unavailable("closed"));
    });
    assert_eq!(rig.call("status"), unavailable("closed"));
}

#[test]
fn neg_a_silent_host_does_not_hang_a_call() {
    let peer = Peer::start(|asked| match asked.op.as_str() {
        "status" | "unsubscribe" => Do::Nothing,
        _ => well(asked),
    });
    let limits = Limits {
        answer: Duration::from_secs(1),
        ..Limits::default()
    };
    let rig = Rig::within(PeerRoad::to(&peer), limits);
    rig.open_online();
    // One call on each of the two connections.
    for (op, calls) in [("status", 0), ("unsubscribe", 2)] {
        assert_eq!(rig.call(op), unavailable("timeout"), "{op}");
        rig.link_is("connecting", None, None);
        rig.link_is("online", None, None);
        assert_eq!(rig.call("ping"), Ok(json!({})), "{op}");
        let last = peer.asked().pop().map(|asked| asked.conn);
        assert_eq!(last, Some(calls + 2), "{op}");
    }
}

#[test]
fn neg_a_frame_over_the_limit_ends_the_link() {
    let peer = Peer::start(|asked| match asked.op.as_str() {
        "status" => Do::Raw(u32::MAX.to_be_bytes().to_vec()),
        _ => well(asked),
    });
    let rig = Rig::online(PeerRoad::to(&peer));
    assert_eq!(rig.call("status"), Err((ErrorCode::Internal, None)));
    rig.link_is("connecting", None, None);
    rig.link_is("online", None, None);
}

#[test]
fn neg_a_request_over_the_frame_limit_is_refused_and_the_link_stays() {
    let peer = Peer::start(well);
    let rig = Rig::online(PeerRoad::to(&peer));
    let large = json!({"text": "x".repeat(MAX_FRAME_BYTES as usize)});
    let refused = rig.link.call("status", large).map_err(|body| body.code);
    assert_eq!(refused, Err(ErrorCode::Internal));
    assert_eq!(rig.call("ping"), Ok(json!({})));
    assert_eq!(rig.link.state(), LinkState::Online);
    assert!(rig.page.try_recv().is_err());
    assert!(peer.asked().iter().all(|asked| asked.op != "status"));
}

#[test]
fn neg_the_hosts_refusal_reaches_the_page_as_it_is() {
    let refusal = || ErrorBody {
        code: ErrorCode::Forbidden,
        reason: Some("why".to_owned()),
        detail: Some(json!({"n": 1})),
    };
    let peer = Peer::start(move |asked| match asked.op.as_str() {
        "status" | "subscribe" => Do::Refuse(refusal()),
        _ => well(asked),
    });
    let rig = Rig::online(PeerRoad::to(&peer));
    for op in ["status", "subscribe", "status"] {
        assert_eq!(rig.link.call(op, json!({})), Err(refusal()), "{op}");
    }
    assert_eq!(rig.call("not-an-op"), Err((ErrorCode::Unsupported, None)));
    assert_eq!(rig.link.state(), LinkState::Online);
}

#[test]
fn neg_no_nika_beside_the_app_is_offline_with_a_reason() {
    struct Alone(TempDir);
    impl Road for Alone {
        fn connect(&self, _start: bool) -> Result<nika_platform::channel::Conn, RoadError> {
            connect_beside(&self.0.path().join("nika-app"), false)
        }
    }
    let rig = Rig::new(Alone(TempDir::new().unwrap()));
    rig.link.open();
    rig.link_is("connecting", None, None);
    rig.link_is("offline", Some("no-program"), None);
    assert_eq!(rig.call("ping"), unavailable("no-program"));
}

#[test]
fn neg_another_program_at_the_endpoint_reads_no_request() {
    let peer = Peer::start(well);
    let rig = Rig::new(PeerRoad::refusing(&peer));
    rig.link.open();
    rig.link_is("connecting", None, None);
    rig.link_is("offline", Some("not-nika"), None);
    wait_for("the peer to see the end", || peer.ended(0));
    assert!(peer.asked().is_empty());
}

#[test]
fn pos_each_way_a_road_fails_has_its_word() {
    let denied = std::io::ErrorKind::PermissionDenied;
    for (error, word) in [
        (RoadError::Place(PlaceError::NoProgram), "no-program"),
        (not_running(), "not-running"),
        (
            RoadError::Connect(ConnectError::NotNika(ServerCheckError::Unreadable)),
            "not-nika",
        ),
        (RoadError::Place(PlaceError::OwnPath(denied)), "setup"),
        (
            RoadError::Connect(ConnectError::Channel(ChannelError::Io(denied))),
            "setup",
        ),
    ] {
        assert_eq!(error.reason(), word);
    }
}
