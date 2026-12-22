//! Tests of the feature as the host wires it: a transport worker, the channel ingress, the router
//! and the parker, with the real Claude runtime and a table of one agent.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::ids::{AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};
use nika_kernel::proto::AgentStatus;
use serde_json::json;

use super::domain::{HookCall, HookIngress, HookReply};
use super::infra::fake::sink;
use super::*;
use crate::features::sessions::{
    AgentRecord, AgentRole, AgentState, Caller, ClaudeRuntime, Sessions,
};
use crate::shared::clock::{Clock, FakeClock};

fn id() -> AgentId {
    AgentId::from_bytes([1; 8])
}

/// The host's side of the feature: one running agent, and a router that nothing runs yet, so the
/// test plays the router thread by calling `deliver` itself.
struct Host {
    sessions: Arc<Sessions>,
    router: HookRouter,
    ingress: ChannelIngress,
    transport: Sender<HookCall>,
    parker: Parker,
}

fn host() -> Host {
    let sessions = Arc::new(Sessions::new());
    let clock = Arc::new(FakeClock::new());
    let record = AgentRecord {
        id: id(),
        project: ProjectKey::parse("2222222222222222").unwrap(),
        name: AgentName::parse("demo").unwrap(),
        model: ModelId::parse("claude-haiku-5-5").unwrap(),
        role: AgentRole::Agent,
        session: SessionId::from_random([1; 16]),
        process: None,
        agent_token: AgentToken::from_bytes([1; 32]),
        hook_token: HookToken::from_bytes([2; 32]),
        state: AgentState::started(clock.unix_ms()),
    };
    sessions.insert(record).unwrap();
    let router = HookRouter::new(
        Arc::clone(&sessions) as _,
        Arc::new(ClaudeRuntime),
        clock,
        Arc::new(|_| {}),
        Arc::new(|_, _| {}),
        HOLD_TIMEOUT,
    );
    let (ingress, transport) = ChannelIngress::new();
    Host {
        sessions,
        router,
        ingress,
        transport,
        parker: Parker::start().unwrap(),
    }
}

impl Host {
    /// What a transport worker does with a hook: sends the call into the channel and has its
    /// answer written through the parker. Gives what the sink was asked to write.
    fn post(&self, event: &'static str) -> Receiver<(HookReply, Instant)> {
        let (reply, answer) = mpsc::channel();
        let (sink, written) = sink();
        let body = json!({"hook_event_name": event});
        let call = HookCall {
            agent: id(),
            event,
            body,
            reply,
        };
        self.transport.send(call).unwrap();
        let parker = self.parker.clone();
        thread::spawn(move || parker.answer(sink, answer));
        written
    }

    /// The router thread's turn: takes the next call from the channel and delivers it.
    fn route_one(&self) {
        self.router.deliver(self.ingress.next());
    }
}

#[test]
fn pos_a_call_is_answered_through_the_channel_the_router_and_the_parker() {
    let host = host();
    let written = host.post("Stop");

    host.route_one();

    let (reply, _) = written.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(reply, HookReply::Empty);
    let rows = host.sessions.rows(&Caller::User);
    assert_eq!(rows[0].status, AgentStatus::Waiting);
    assert_eq!(rows[0].reason, "hook:Stop");
}

#[test]
fn pos_host_exit_answers_a_parked_hold_with_empty_json_within_100_ms() {
    let host = host();
    let written = host.post("PermissionRequest");
    host.route_one();
    // Long enough for the worker's 50 ms wait to end and the call to be parked.
    assert_eq!(
        written.recv_timeout(Duration::from_millis(150)),
        Err(RecvTimeoutError::Timeout)
    );

    let released = Instant::now();
    host.router.release_all();

    let (reply, at) = written.recv_timeout(Duration::from_millis(100)).unwrap();
    assert_eq!(reply, HookReply::Empty);
    assert!(at.duration_since(released) < Duration::from_millis(100));
}

#[test]
fn neg_a_second_permission_request_is_refused_at_once_while_the_first_stays_parked() {
    let host = host();
    let first = host.post("PermissionRequest");
    host.route_one();
    let second = host.post("PermissionRequest");
    host.route_one();

    let (reply, _) = second.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(reply, HookReply::Refused("second-hold"));
    assert_eq!(
        first.recv_timeout(Duration::from_millis(150)),
        Err(RecvTimeoutError::Timeout)
    );
    host.router.release_all();
    assert_eq!(
        first.recv_timeout(Duration::from_secs(2)).unwrap().0,
        HookReply::Empty
    );
}
