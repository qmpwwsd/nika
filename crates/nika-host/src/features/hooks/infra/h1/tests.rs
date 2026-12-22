//! Tests of the listener with raw `TcpStream` clients, a table of agents of the test's own and a
//! router that is a thread of the test: it answers every call at once but a permission request,
//! which it holds until the test lets it go. The time limits are real: a socket deadline cannot be
//! tested with a clock that stands still.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use nika_claude::hook::HookEventName;
use nika_kernel::ids::{AgentId, HookToken};
use serde_json::Value;

use super::testing::{Client, Reply, Request};
use super::*;
use crate::features::hooks::domain::{HookCall, HookRefusals, HookReply};
use crate::features::hooks::infra::parker::Parker;

/// The answer to every accepted hook, byte for byte.
const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\
Connection: close\r\n\r\n{}";

fn agent(n: u8) -> AgentId {
    AgentId::from_bytes([n; 8])
}

fn token(n: u8) -> String {
    HookToken::from_bytes([n; 32]).as_str().to_owned()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the test router saw of one call.
type Seen = (AgentId, &'static str, Value);

/// The listener, with the agents 1 to 20 known, a router thread and a list of refusals.
struct Rig {
    handle: H1Handle,
    port: u16,
    tokens: Arc<Mutex<HashMap<String, AgentId>>>,
    /// How many times a worker has asked the table about a token, counted before it looks.
    auth_calls: Arc<AtomicUsize>,
    seen: Arc<Mutex<Vec<Seen>>>,
    held: Arc<Mutex<Vec<Sender<HookReply>>>>,
    refused: Arc<Mutex<Vec<(u16, &'static str)>>>,
}

fn rig() -> Rig {
    rig_with(H1Limits::default())
}

fn rig_with(limits: H1Limits) -> Rig {
    let listener = H1Listener::bind().unwrap();
    let port = listener.port();
    let tokens: Arc<Mutex<HashMap<String, AgentId>>> =
        Arc::new(Mutex::new((1..=20).map(|n| (token(n), agent(n))).collect()));
    let known = Arc::clone(&tokens);
    let auth_calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&auth_calls);
    let auth: HookAuth = Arc::new(move |presented: &str| {
        counted.fetch_add(1, Ordering::SeqCst);
        lock(&known).get(presented).cloned()
    });
    let (sink, calls) = mpsc::channel();
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let held: Arc<Mutex<Vec<Sender<HookReply>>>> = Arc::default();
    route(calls, Arc::clone(&seen), Arc::clone(&held));
    let refused: Arc<Mutex<Vec<(u16, &'static str)>>> = Arc::default();
    let record = Arc::clone(&refused);
    let refusals: HookRefusals =
        Arc::new(move |status, reason| lock(&record).push((status, reason)));
    let wiring = H1Wiring {
        sink,
        auth,
        parker: Parker::start().unwrap(),
        refusals,
        limits,
    };
    let handle = listener.start(wiring).unwrap();
    Rig {
        handle,
        port,
        tokens,
        auth_calls,
        seen,
        held,
        refused,
    }
}

/// The test's router: answers a call `Empty` at once, and keeps a permission request open.
fn route(
    calls: Receiver<HookCall>,
    seen: Arc<Mutex<Vec<Seen>>>,
    held: Arc<Mutex<Vec<Sender<HookReply>>>>,
) {
    thread::spawn(move || {
        for call in calls {
            let HookCall {
                agent,
                event,
                body,
                reply,
            } = call;
            lock(&seen).push((agent, event, body));
            if event == "PermissionRequest" {
                lock(&held).push(reply);
            } else {
                let _ = reply.send(HookReply::Empty);
            }
        }
    });
}

impl Rig {
    fn client(&self) -> Client {
        Client::connect(self.port)
    }

    /// An accepted request of `event` for agent `n`.
    fn hook(&self, event: &str, n: u8) -> Request {
        Request::hook(self.port, event, &token(n))
    }

    fn post(&self, request: &Request) -> Reply {
        Client::exchange(self.port, request)
    }

    fn seen(&self) -> Vec<Seen> {
        lock(&self.seen).clone()
    }

    fn refused(&self) -> Vec<(u16, &'static str)> {
        lock(&self.refused).clone()
    }

    fn held(&self) -> usize {
        lock(&self.held).len()
    }

    /// Answers every held call `Empty`, as the host does when it exits.
    fn release_held(&self) {
        for reply in lock(&self.held).drain(..) {
            let _ = reply.send(HookReply::Empty);
        }
    }

    /// Waits until `done` holds, for at most five seconds.
    fn wait_until(&self, done: impl Fn(&Self) -> bool) {
        let limit = Instant::now() + Duration::from_secs(5);
        while !done(self) {
            assert!(Instant::now() < limit, "gave up waiting");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Asserts that `request` was refused with `status` and `reason`, with a bare answer, that
    /// the log was told once, and that the router never saw it.
    fn assert_refused(&self, request: &Request, status: u16, reason: &'static str) {
        let reply = self.post(request);
        assert_bare(&reply, status);
        assert_eq!(self.refused(), [(status, reason)], "{reply:?}");
        assert_eq!(self.seen(), Vec::new());
    }
}

/// A refusal: the status, no body, `Connection: close`, and the connection closed.
fn assert_bare(reply: &Reply, status: u16) {
    assert_eq!(reply.status(), Some(status), "{reply:?}");
    assert_eq!(reply.body(), b"", "{reply:?}");
    assert_eq!(reply.header("Connection").as_deref(), Some("close"));
    assert_eq!(reply.header("Content-Length").as_deref(), Some("0"));
    assert!(reply.closed);
}

#[test]
fn pos_h1_valid_stop_returns_200_with_empty_json() {
    let rig = rig();

    let reply = rig.post(&rig.hook("Stop", 1));

    assert_eq!(reply.bytes, OK);
    assert!(reply.closed);
    let seen = rig.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, agent(1));
    assert_eq!(seen[0].1, "Stop");
    assert_eq!(seen[0].2["hook_event_name"], "Stop");
    assert_eq!(rig.refused(), []);
}

#[test]
fn pos_h1_every_event_of_the_contract_is_taken_and_a_hold_is_released_with_the_same_answer() {
    let rig = rig();
    let mut held = Vec::new();
    for event in HookEventName::ALL {
        let mut client = rig.client();
        client.send(&rig.hook(event.as_str(), 2).bytes());
        if event == HookEventName::PermissionRequest {
            held.push(client);
        } else {
            assert_eq!(
                client.read_reply(Duration::from_secs(5)).bytes,
                OK,
                "{event:?}"
            );
        }
    }
    rig.wait_until(|rig| rig.held() == 1);
    rig.release_held();

    let reply = held.remove(0).read_reply(Duration::from_secs(5));

    assert_eq!(reply.bytes, OK);
    assert_eq!(rig.seen().len(), 11);
}

#[test]
fn neg_h1_foreign_host_is_403() {
    let rig = rig();
    let foreign = format!("127.0.0.2:{}", rig.port);
    rig.assert_refused(&rig.hook("Stop", 1).set("Host", &foreign), 403, "host");
}

#[test]
fn neg_h1_localhost_host_is_403() {
    // Only the Host of the URL nika wrote passes: not `localhost`, not another port, not none.
    let rig = rig();
    let other = [
        format!("localhost:{}", rig.port),
        format!("127.0.0.1:{}", rig.port.wrapping_add(1)),
        "127.0.0.1".to_owned(),
        String::new(),
    ];
    for host in &other {
        rig.assert_refused(&rig.hook("Stop", 1).set("Host", host), 403, "host");
        lock(&rig.refused).clear();
    }
    rig.assert_refused(&rig.hook("Stop", 1).without("Host"), 403, "host");
}

#[test]
fn neg_h1_wrong_or_missing_token_is_403() {
    let rig = rig();
    let wrong = [token(99), "x".repeat(64), "short".to_owned(), String::new()];
    for presented in &wrong {
        rig.assert_refused(
            &rig.hook("Stop", 1).set("X-Nika-Hook", presented),
            403,
            "token",
        );
        lock(&rig.refused).clear();
    }
    rig.assert_refused(&rig.hook("Stop", 1).without("X-Nika-Hook"), 403, "token");
}

#[test]
fn neg_h1_revoked_token_is_403() {
    let rig = rig();
    assert_eq!(rig.post(&rig.hook("Stop", 3)).bytes, OK);

    lock(&rig.tokens).remove(&token(3));

    lock(&rig.seen).clear();
    rig.assert_refused(&rig.hook("Stop", 3), 403, "token");
}

#[test]
fn neg_h1_any_origin_or_sec_fetch_is_403() {
    let rig = rig();
    let origin = format!("http://127.0.0.1:{}", rig.port);
    rig.assert_refused(
        &rig.hook("Stop", 1).header("Origin", &origin),
        403,
        "origin",
    );
    lock(&rig.refused).clear();
    rig.assert_refused(&rig.hook("Stop", 1).header("origin", "null"), 403, "origin");
    lock(&rig.refused).clear();
    for name in [
        "Sec-Fetch-Site",
        "sec-fetch-mode",
        "Sec-Fetch-Dest",
        "Sec-Fetch-User",
    ] {
        rig.assert_refused(
            &rig.hook("Stop", 1).header(name, "same-origin"),
            403,
            "sec-fetch",
        );
        lock(&rig.refused).clear();
    }
}

/// An agent that no table knows: every check before the token passes or fails by itself.
const UNKNOWN: u8 = 99;

#[test]
fn neg_h1_a_foreign_host_is_refused_as_host_before_the_token_is_looked_at() {
    let rig = rig();
    let foreign = format!("127.0.0.2:{}", rig.port);
    rig.assert_refused(
        &rig.hook("Stop", UNKNOWN).set("Host", &foreign),
        403,
        "host",
    );
}

#[test]
fn neg_h1_an_origin_or_sec_fetch_header_is_refused_before_the_token_is_looked_at() {
    let rig = rig();
    let origin = format!("http://127.0.0.1:{}", rig.port);
    rig.assert_refused(
        &rig.hook("Stop", UNKNOWN).header("Origin", &origin),
        403,
        "origin",
    );
    lock(&rig.refused).clear();
    rig.assert_refused(
        &rig.hook("Stop", UNKNOWN)
            .header("Sec-Fetch-Site", "same-origin"),
        403,
        "sec-fetch",
    );
}

#[test]
fn neg_h1_an_unknown_token_is_refused_as_token_before_the_content_type_is_looked_at() {
    let rig = rig();
    rig.assert_refused(
        &rig.hook("Stop", UNKNOWN).set("Content-Type", "text/plain"),
        403,
        "token",
    );
}

#[test]
fn neg_h1_an_unknown_token_is_refused_at_once_without_waiting_for_the_body() {
    let rig = rig();
    // The head promises 100 bytes and none come: a listener that read the body before it looked at
    // the token would wait for them until its body deadline.
    let request = rig
        .hook("Stop", UNKNOWN)
        .body(b"")
        .set("Content-Length", "100");
    let sent = Instant::now();

    rig.assert_refused(&request, 403, "token");

    assert!(
        sent.elapsed() < Duration::from_secs(3),
        "{:?}",
        sent.elapsed()
    );
}

#[test]
fn neg_s22_the_token_of_a_parsed_head_is_not_in_its_debug_text() {
    let secret = token(7);
    let head = format!(
        "POST /hook/Stop HTTP/1.1\r\nHost: 127.0.0.1:1\r\nX-Nika-Hook: {secret}\r\n\
Content-Type: application/json\r\nContent-Length: 2"
    );
    let parsed = http::parse_head(head.as_bytes(), 32).unwrap();
    let without = http::parse_head(b"POST /hook/Stop HTTP/1.1\r\nHost: 127.0.0.1:1", 32).unwrap();

    let text = format!("{parsed:?}");

    assert!(!text.contains(&secret), "{text}");
    assert!(text.contains("token: <set>"), "{text}");
    assert!(format!("{without:?}").contains("token: <none>"));
}

#[test]
fn neg_h1_non_json_is_415() {
    let rig = rig();
    for kind in [
        "text/plain",
        "application/jsonx",
        "application/x-www-form-urlencoded",
        "",
    ] {
        rig.assert_refused(
            &rig.hook("Stop", 1).set("Content-Type", kind),
            415,
            "content-type",
        );
        lock(&rig.refused).clear();
    }
    rig.assert_refused(
        &rig.hook("Stop", 1).without("Content-Type"),
        415,
        "content-type",
    );
}

#[test]
fn pos_h1_json_with_a_charset_or_in_any_case_is_accepted() {
    let rig = rig();
    for kind in [
        "application/json; charset=utf-8",
        "Application/JSON",
        " application/json ;x=y",
    ] {
        let reply = rig.post(&rig.hook("Stop", 1).set("Content-Type", kind));
        assert_eq!(reply.bytes, OK, "{kind:?}");
    }
}

#[test]
fn neg_h1_missing_content_length_is_411() {
    let rig = rig();
    rig.assert_refused(
        &rig.hook("Stop", 1).without("Content-Length"),
        411,
        "length",
    );
}

#[test]
fn neg_h1_bad_content_length_is_400() {
    let rig = rig();
    let bad = [
        "+5",
        "5 5",
        "-1",
        "0x10",
        "",
        "1e3",
        "99999999999999999999999",
    ];
    for length in bad {
        rig.assert_refused(
            &rig.hook("Stop", 1).set("Content-Length", length),
            400,
            "length",
        );
        lock(&rig.refused).clear();
    }
}

#[test]
fn neg_h1_transfer_encoding_is_400() {
    let rig = rig();
    let chunked = rig.hook("Stop", 1).header("Transfer-Encoding", "chunked");
    rig.assert_refused(&chunked, 400, "transfer-encoding");
    lock(&rig.refused).clear();
    // With no length either, the missing length is what is refused first.
    let alone = chunked.without("Content-Length");
    rig.assert_refused(&alone, 411, "length");
}

#[test]
fn neg_h1_duplicate_header_is_400() {
    let rig = rig();
    let doubled = [
        ("Host", format!("127.0.0.1:{}", rig.port)),
        ("Content-Length", "27".to_owned()),
        ("Content-Type", "application/json".to_owned()),
        ("X-Nika-Hook", token(1)),
        ("Transfer-Encoding", "chunked".to_owned()),
    ];
    for (name, value) in &doubled {
        // A request with no `Transfer-Encoding` of its own gets two, the others get a second.
        let request = rig.hook("Stop", 1).header(name, value);
        let request = if *name == "Transfer-Encoding" {
            request.header(name, value)
        } else {
            request
        };
        // Every one of the five is refused the same way, whichever the value.
        rig.assert_refused(&request, 400, "duplicate");
        lock(&rig.refused).clear();
    }
}

#[test]
fn neg_h1_event_name_mismatch_is_400() {
    let rig = rig();
    let wrong = br#"{"hook_event_name":"PreToolUse"}"#;
    rig.assert_refused(&rig.hook("Stop", 1).body(wrong), 400, "event-mismatch");
    lock(&rig.refused).clear();
    let missing = br#"{"tool_name":"Bash"}"#;
    rig.assert_refused(&rig.hook("Stop", 1).body(missing), 400, "event-mismatch");
}

#[test]
fn neg_h1_a_body_that_is_not_a_json_object_is_400() {
    let rig = rig();
    for body in [&b"not json"[..], b"[1,2]", b"", b"\"Stop\"", b"{\"a\":"] {
        rig.assert_refused(&rig.hook("Stop", 1).body(body), 400, "body");
        lock(&rig.refused).clear();
    }
}

#[test]
fn neg_h1_body_over_1_mib_is_413() {
    let rig = rig();
    // Only the head is sent: a server that tried to read the body would wait for it.
    let request = rig.hook("Stop", 1).set("Content-Length", "1048577");
    let mut client = rig.client();
    let bytes = request.bytes();
    client.send(&bytes);

    let reply = client.read_reply(Duration::from_secs(5));

    assert_bare(&reply, 413);
    assert_eq!(rig.refused(), [(413, "too-large")]);
    assert_eq!(rig.seen(), Vec::new());
}

#[test]
fn pos_h1_a_body_of_exactly_1_mib_is_read() {
    let rig = rig();
    let fixed = r#"{"hook_event_name":"Stop","pad":""}"#.len();
    let pad = "a".repeat(1_048_576 - fixed);
    let body = format!("{{\"hook_event_name\":\"Stop\",\"pad\":\"{pad}\"}}");
    assert_eq!(body.len(), 1_048_576);

    let reply = rig.post(&rig.hook("Stop", 1).body(body.as_bytes()));

    assert_eq!(reply.bytes, OK);
}

#[test]
fn neg_h1_33_headers_or_more_than_8_kib_of_headers_is_431() {
    let rig = rig();
    // 4 headers an accepted request has, and 28 of padding: 32 is the most.
    let pad = |count: usize| {
        (0..count).fold(rig.hook("Stop", 1), |r, n| {
            r.header(&format!("X-Pad-{n}"), "1")
        })
    };
    assert_eq!(rig.post(&pad(28)).bytes, OK);
    lock(&rig.seen).clear();

    rig.assert_refused(&pad(29), 431, "headers");
    lock(&rig.refused).clear();
    let big = rig.hook("Stop", 1).header("X-Pad", &"a".repeat(8192));
    rig.assert_refused(&big, 431, "headers");
    lock(&rig.refused).clear();
    // Headers that never end are cut when they pass the limit, not read to the end.
    let mut client = rig.client();
    client.send(b"POST /hook/Stop HTTP/1.1\r\nX-Pad: ");
    client.send(&vec![b'a'; 20_000]);
    assert_bare(&client.read_reply(Duration::from_secs(5)), 431);
}

#[test]
fn neg_h1_method_other_than_post_is_405() {
    let rig = rig();
    for method in ["GET", "PUT", "DELETE", "HEAD", "OPTIONS", "post", "PATCH"] {
        let request = rig.hook("Stop", 1).method(method);
        let reply = rig.post(&request);
        assert_bare(&reply, 405);
        assert_eq!(reply.header("Allow").as_deref(), Some("POST"), "{method}");
    }
    assert_eq!(rig.refused().len(), 7);
    assert!(rig.refused().iter().all(|r| *r == (405, "method")));
    assert_eq!(rig.seen(), Vec::new());
}

#[test]
fn neg_h1_unknown_path_or_session_start_is_404() {
    let rig = rig();
    let targets = [
        "/hook/SessionStart",
        "/hook/",
        "/hook",
        "/",
        "/other",
        "/hook/Stop/",
        "/hook/Stop/extra",
        "/hook/stop",
        "/hook//Stop",
        "/Hook/Stop",
        "*",
    ];
    for target in targets {
        rig.assert_refused(&rig.hook("Stop", 1).target(target), 404, "path");
        lock(&rig.refused).clear();
    }
}

#[test]
fn neg_h1_query_or_encoded_path_is_404() {
    let rig = rig();
    let targets = [
        "/hook/Stop?x=1",
        "/hook/Stop?",
        "/hook/Stop#frag",
        "/hook/%53top",
        "/hook/../hook/Stop",
        "/hook/./Stop",
        "http://127.0.0.1/hook/Stop",
    ];
    for target in targets {
        rig.assert_refused(&rig.hook("Stop", 1).target(target), 404, "path");
        lock(&rig.refused).clear();
    }
}

#[test]
fn neg_h1_a_malformed_head_is_400() {
    let rig = rig();
    let good = String::from_utf8(rig.hook("Stop", 1).bytes()).unwrap();
    let heads = [
        good.replacen("HTTP/1.1", "HTTP/1.0", 1),
        good.replacen("HTTP/1.1", "HTTP/2", 1),
        good.replacen(" HTTP/1.1", "", 1),
        good.replacen("POST /", "POST  /", 1),
        good.replacen("Host:", "Host :", 1),
        good.replacen("\r\nContent-Type", "\r\n Content-Type", 1),
        good.replacen("\r\nContent-Type", "\r\n\tContent-Type", 1),
        good.replacen("\r\nContent-Type: application/json", "\r\nNoColonHere", 1),
        good.replacen("\r\nContent-Type", "\nContent-Type", 1),
        good.replacen("application/json", "application/js\0on", 1),
        good.replacen("application/json", "application/jsön", 1),
        good.replacen("Content-Type", "Content Type", 1),
        good.replacen("Content-Type", "", 1),
    ];
    for head in &heads {
        let mut client = rig.client();
        client.send(head.as_bytes());
        assert_bare(&client.read_reply(Duration::from_secs(5)), 400);
    }
    let refused = rig.refused();
    assert_eq!(refused.len(), heads.len());
    assert!(
        refused.iter().all(|r| *r == (400, "headers")),
        "{refused:?}"
    );
    assert_eq!(rig.seen(), Vec::new());
}

#[test]
fn neg_h1_a_second_request_on_one_connection_is_not_read() {
    let rig = rig();
    let mut both = rig.hook("Stop", 1).bytes();
    both.extend_from_slice(&rig.hook("PreToolUse", 2).bytes());
    let mut client = rig.client();
    client.send(&both);

    let reply = client.read_reply(Duration::from_secs(5));

    assert_eq!(reply.bytes, OK);
    assert!(reply.closed);
    let seen = rig.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].1, "Stop");
}

#[test]
fn neg_h1_a_client_that_closes_in_the_middle_is_closed_on_silently() {
    let rig = rig();
    let request = rig.hook("Stop", 1).set("Content-Length", "100");
    let mut client = rig.client();
    client.send(&request.bytes());
    client.finish_sending();

    let reply = client.read_reply(Duration::from_secs(5));

    assert!(reply.closed);
    assert_eq!(reply.bytes, b"");
    assert_eq!(rig.seen(), Vec::new());
    assert_eq!(rig.refused(), []);
}

#[test]
fn neg_s7_slow_client_is_cut_at_2_s() {
    let rig = rig();
    // Taken before the connect, which is where the server's own time starts: a test thread that
    // is paused afterwards can only make `took` longer, never shorter than the limit.
    let started = Instant::now();
    let mut client = rig.client();
    // Half a request line, and then nothing.
    client.send(b"POST /ho");

    let reply = client.read_reply(Duration::from_secs(5));

    let took = started.elapsed();
    assert!(reply.closed, "still open after {took:?}");
    assert!(reply.bytes.is_empty(), "{reply:?}");
    assert!(took >= Duration::from_millis(1900), "{took:?}");
    assert!(took < Duration::from_millis(3000), "{took:?}");
    assert_eq!(rig.refused(), [(408, "timeout")]);
}

#[test]
fn neg_s7_drip_fed_headers_are_cut_at_the_header_deadline_not_per_byte() {
    let limits = H1Limits {
        header_timeout: Duration::from_millis(500),
        ..H1Limits::default()
    };
    let rig = rig_with(limits);
    // Taken before the connect (see `neg_s7_slow_client_is_cut_at_2_s`).
    let started = Instant::now();
    let mut client = rig.client();
    let mut closed = false;
    // One byte every 100 ms, each well inside the limit: a timeout per read would never fire.
    while !closed && started.elapsed() < Duration::from_secs(4) {
        client.send(b"x");
        closed = client.read_reply(Duration::from_millis(100)).closed;
    }
    let took = started.elapsed();

    assert!(closed, "still open after {took:?}");
    assert!(took >= Duration::from_millis(450), "{took:?}");
    assert!(took < Duration::from_millis(1500), "{took:?}");
    assert_eq!(rig.refused(), [(408, "timeout")]);
}

#[test]
fn neg_s7_slow_body_is_cut() {
    let limits = H1Limits {
        body_timeout: Duration::from_millis(300),
        ..H1Limits::default()
    };
    let rig = rig_with(limits);
    let request = rig.hook("Stop", 1).set("Content-Length", "100");
    // Taken before the head goes out, which is where the server's body time starts (see
    // `neg_s7_slow_client_is_cut_at_2_s`).
    let started = Instant::now();
    let mut client = rig.client();
    client.send(&request.bytes());
    client.send(b"{\"hook_event");

    let reply = client.read_reply(Duration::from_secs(5));

    let took = started.elapsed();
    assert!(reply.closed);
    assert!(reply.bytes.is_empty(), "{reply:?}");
    assert!(took >= Duration::from_millis(250), "{took:?}");
    assert!(took < Duration::from_millis(1500), "{took:?}");
    assert_eq!(rig.seen(), Vec::new());
    assert_eq!(rig.refused(), [(408, "timeout")]);
}

/// A client whose permission request of agent `n` is held open.
fn hold(rig: &Rig, n: u8) -> Client {
    let mut client = rig.client();
    client.send(&rig.hook("PermissionRequest", n).bytes());
    client
}

#[test]
fn pos_s7_another_agents_stop_is_answered_within_100_ms_while_16_holds_are_open() {
    let rig = rig();
    let holds: Vec<Client> = (1..=16).map(|n| hold(&rig, n)).collect();
    rig.wait_until(|rig| rig.held() == 16);
    // A worker waits 50 ms for each answer before it parks the call: after that all are free.
    thread::sleep(Duration::from_millis(250));
    let mut stop = rig.client();

    let sent = Instant::now();
    stop.send(&rig.hook("Stop", 17).bytes());
    let reply = stop.read_reply(Duration::from_secs(5));
    let took = sent.elapsed();

    assert_eq!(reply.bytes, OK);
    assert!(took < Duration::from_millis(100), "{took:?}");
    drop(holds);
}

#[test]
fn pos_parked_holds_free_their_workers() {
    let rig = rig();
    let mut holds: Vec<Client> = (1..=16).map(|n| hold(&rig, n)).collect();
    rig.wait_until(|rig| rig.held() == 16);
    thread::sleep(Duration::from_millis(250));

    let shared = &rig;
    let answers: Vec<Reply> = thread::scope(|scope| {
        let stops: Vec<_> = (1..=16)
            .map(|n| scope.spawn(move || shared.post(&shared.hook("Stop", n))))
            .collect();
        stops.into_iter().map(|s| s.join().unwrap()).collect()
    });

    assert!(answers.iter().all(|reply| reply.bytes == OK));
    // And the holds are still open, each waiting for its own answer.
    assert_eq!(rig.held(), 16);
    for client in &mut holds {
        let quiet = client.read_reply(Duration::from_millis(20));
        assert_eq!(quiet.bytes, b"");
    }
}

#[test]
fn pos_host_exit_releases_holds_with_empty_json() {
    let rig = rig();
    let mut holds: Vec<Client> = (1..=3).map(|n| hold(&rig, n)).collect();
    rig.wait_until(|rig| rig.held() == 3);
    thread::sleep(Duration::from_millis(150));
    assert!(!rig.handle.wait_replies(Duration::from_millis(50)));

    rig.release_held();

    for client in &mut holds {
        assert_eq!(client.read_reply(Duration::from_secs(1)).bytes, OK);
    }
    assert!(rig.handle.wait_replies(Duration::from_secs(2)));
}

#[test]
fn pos_wait_replies_is_true_when_no_call_waits() {
    let rig = rig();
    assert_eq!(rig.post(&rig.hook("Stop", 1)).bytes, OK);
    assert!(rig.handle.wait_replies(Duration::from_millis(500)));
}

#[test]
fn neg_h1_a_full_queue_closes_the_connection_with_no_answer_and_logs_busy() {
    let limits = H1Limits {
        workers: 1,
        queue: 1,
        header_timeout: Duration::from_secs(3),
        ..H1Limits::default()
    };
    let rig = rig_with(limits);
    // Hold the table's lock, so the one worker stops inside the check of the first request's
    // token. That is a state the test can see (the count of asks), where "the worker waits for a
    // head" is not.
    let gate = lock(&rig.tokens);
    let mut worker = rig.client();
    worker.send(&rig.hook("Stop", 1).bytes());
    rig.wait_until(|rig| rig.auth_calls.load(Ordering::SeqCst) == 1);
    // The worker is taken, so the second connection waits in the queue. The accept thread takes
    // connections in the order they came, so the third finds the queue full.
    let _queued = rig.client();
    let mut turned_away = rig.client();

    let reply = turned_away.read_reply(Duration::from_secs(5));

    assert!(reply.closed);
    assert_eq!(reply.bytes, b"");
    rig.wait_until(|rig| rig.refused() == [(503, "busy")]);
    // The first request was not touched: it finishes once the worker may go on.
    drop(gate);
    assert_eq!(worker.read_reply(Duration::from_secs(5)).bytes, OK);
    assert_eq!(rig.refused(), [(503, "busy")]);
}

#[test]
fn pos_stop_closes_the_listener_and_never_hands_over_another_call() {
    let rig = rig();
    assert_eq!(rig.post(&rig.hook("Stop", 1)).bytes, OK);

    rig.handle.stop();
    rig.handle.stop();

    let limit = Instant::now() + Duration::from_secs(5);
    while Client::try_connect(rig.port).is_some() {
        assert!(Instant::now() < limit, "the listener stayed open");
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(rig.seen().len(), 1);
}
