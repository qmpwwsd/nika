//! The host server end to end: a real listener on an endpoint inside the test's own temp folder, a
//! thread running `nika_host::serve`, and clients over `Conn`, as the CLI and the app connect.
//!
//! Every endpoint comes from `TempDir` (Ruling E): a socket in a private folder on Unix, a pipe
//! named `nika-test-<16 hex>` on Windows. Nothing here touches nika's real config or state.
//!
//! The helpers return `Result` and only the tests assert, so no helper needs an `unwrap`.

use std::error::Error;
use std::fmt::Debug;
use std::io::Write;
use std::thread;
use std::time::Duration;

use nika_host::serve;
use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::frame::{FrameError, MAX_FRAME_BYTES, read_frame, write_frame};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{
    Answer, CallerKind, ClientKind, HelloArgs, HelloReply, PROTO, Proto, StatusData,
};
use nika_platform::channel::{Conn, Endpoint, Listener};
#[cfg(unix)]
use nika_platform::private_fs::ensure_private_dir;
#[cfg(windows)]
use nika_platform::rand::random_bytes;
use nika_platform::testing::TempDir;
use nika_platform::user::{Owner, current_owner};
use serde_json::{Value, from_slice, from_value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// How long a client waits for the host before a test fails instead of hanging.
const WAIT: Duration = Duration::from_secs(10);

/// A host serving on an endpoint of its own, and the folder that holds it.
struct Host {
    _tmp: TempDir,
    endpoint: Endpoint,
}

impl Host {
    /// A host for the user who runs the test.
    fn start() -> Result<Self, Box<dyn Error>> {
        Self::start_as(current_owner()?)
    }

    /// A host that serves only the user `owner`.
    fn start_as(owner: Owner) -> Result<Self, Box<dyn Error>> {
        let tmp = TempDir::new()?;
        #[cfg(unix)]
        let endpoint = {
            let run = tmp.path().join("run");
            ensure_private_dir(&run, &current_owner()?)?;
            let path = run.join("host.sock");
            // Ruling E: a test never listens outside its own folder.
            assert!(path.starts_with(tmp.path()));
            Endpoint::Unix(path)
        };
        #[cfg(windows)]
        let endpoint = Endpoint::Pipe(format!(
            r"\\.\pipe\nika-test-{:016x}",
            u64::from_be_bytes(random_bytes::<8>()?)
        ));
        let listener = Listener::bind(&endpoint)?;
        thread::spawn(move || serve(&listener, &owner));
        Ok(Self {
            _tmp: tmp,
            endpoint,
        })
    }

    /// A connection whose reads give up after [`WAIT`].
    fn connect(&self) -> Result<Conn, Box<dyn Error>> {
        let conn = Conn::connect(&self.endpoint)?;
        conn.set_read_timeout(Some(WAIT))?;
        Ok(conn)
    }

    /// A client that has not said hello.
    fn client(&self) -> Result<HostClient<Conn>, Box<dyn Error>> {
        Ok(HostClient::new(self.connect()?))
    }

    /// A client that has said hello as the command line.
    fn user(&self) -> Result<HostClient<Conn>, Box<dyn Error>> {
        let mut client = self.client()?;
        client.hello(&hello_args(ClientKind::Cli, PROTO))?;
        Ok(client)
    }

    /// A connection that has said hello as the command line, for raw frames after it.
    fn raw_user(&self) -> Result<Conn, Box<dyn Error>> {
        let mut conn = self.connect()?;
        send(&mut conn, &hello_frame(1, ClientKind::Cli))?;
        let (_, data) = accepted(read_answer(&mut conn)?)?;
        assert_eq!(from_value::<HelloReply>(data)?.proto, PROTO);
        Ok(conn)
    }
}

fn hello_args(client: ClientKind, proto: Proto) -> HelloArgs {
    HelloArgs {
        proto,
        client,
        version: "1.0.0-dev.1".to_owned(),
        agent_token: None,
    }
}

/// The text of a `hello` request with `id` for `client`, protocol 1.0.
fn hello_frame(id: u32, client: ClientKind) -> String {
    let client = match client {
        ClientKind::App => "app",
        ClientKind::Cli => "cli",
        ClientKind::Hook => "hook",
        ClientKind::Remote => "remote",
    };
    format!(
        r#"{{"v":1,"id":{id},"op":"hello","args":{{"proto":[1,0],"client":"{client}","version":"1.0.0-dev.1"}}}}"#
    )
}

/// Writes `text` as one frame.
fn send(conn: &mut Conn, text: &str) -> Result<(), Box<dyn Error>> {
    write_frame(conn, text.as_bytes())?;
    Ok(())
}

/// Reads one frame as an answer.
fn read_answer(conn: &mut Conn) -> Result<Answer, Box<dyn Error>> {
    Ok(from_slice(&read_frame(conn)?)?)
}

/// The id and the error of an answer that refuses.
fn refused(answer: Answer) -> Result<(u32, ErrorBody), Box<dyn Error>> {
    match answer {
        Answer::Err { id, err } => Ok((id, err)),
        Answer::Ok { .. } => Err("the host said yes".into()),
    }
}

/// The id and the data of an answer that agrees.
fn accepted(answer: Answer) -> Result<(u32, Value), Box<dyn Error>> {
    match answer {
        Answer::Ok { id, data } => Ok((id, data)),
        Answer::Err { err, .. } => Err(format!("the host refused: {err:?}").into()),
    }
}

/// The error body of a call the host refused.
fn remote<T: Debug>(result: Result<T, ClientError>) -> Result<ErrorBody, Box<dyn Error>> {
    match result {
        Err(ClientError::Remote(body)) => Ok(body),
        other => Err(format!("expected the host to refuse, got {other:?}").into()),
    }
}

/// The host has closed the connection: the next read is the end of the stream, not an answer.
fn assert_closed(conn: &mut Conn) {
    assert_eq!(read_frame(conn), Err(FrameError::Closed));
}

fn code(body: &ErrorBody) -> ErrorCode {
    body.code
}

#[test]
fn pos_hello_replies_proto_host_and_user_caller() -> TestResult {
    let host = Host::start()?;
    let mut client = host.client()?;
    let reply = client.hello(&hello_args(ClientKind::Cli, PROTO))?;
    assert_eq!(reply.proto, Proto(1, 0));
    assert_eq!(reply.host.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(reply.host.pid, std::process::id());
    assert_eq!(reply.caller.kind, CallerKind::User);
    assert_eq!(reply.caller.project, None);
    assert_eq!(reply.caller.name, None);
    Ok(())
}

#[test]
fn pos_a_cli_or_app_client_outside_every_agent_is_the_user() -> TestResult {
    // This test process is in no agent's tree, and the host started by `serve` has no app.
    let host = Host::start()?;
    for kind in [ClientKind::App, ClientKind::Cli] {
        let reply = host.client()?.hello(&hello_args(kind, PROTO))?;
        assert_eq!(reply.caller.kind, CallerKind::User, "{kind:?}");
    }
    Ok(())
}

#[test]
fn neg_a_hook_outside_every_agent_is_forbidden_and_closes() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.connect()?;

    send(&mut conn, &hello_frame(1, ClientKind::Hook))?;

    let (id, body) = refused(read_answer(&mut conn)?)?;
    assert_eq!((id, code(&body)), (1, ErrorCode::Forbidden));
    assert_closed(&mut conn);
    Ok(())
}

#[test]
fn pos_ping_after_hello() -> TestResult {
    let host = Host::start()?;
    let mut client = host.user()?;
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    Ok(())
}

#[test]
fn pos_status_lists_no_agents() -> TestResult {
    let host = Host::start()?;
    let mut client = host.user()?;
    let data = client.call(OpName::Status, json!({}))?;
    assert_eq!(data, json!({"agents": []}));
    assert_eq!(from_value::<StatusData>(data)?.agents, Vec::new());
    Ok(())
}

#[test]
fn pos_connections_are_served_independently() -> TestResult {
    let host = Host::start()?;
    // The first client stays connected and quiet; the second is served all the same.
    let mut first = host.user()?;
    let mut second = host.user()?;
    assert_eq!(second.call(OpName::Ping, json!({}))?, json!({}));
    assert_eq!(first.call(OpName::Ping, json!({}))?, json!({}));
    Ok(())
}

#[test]
fn neg_op_before_hello_is_forbidden() -> TestResult {
    let host = Host::start()?;
    let mut client = host.client()?;
    for op in [OpName::Ping, OpName::Status, OpName::Shutdown] {
        let body = remote(client.call(op, json!({})))?;
        assert_eq!(code(&body), ErrorCode::Forbidden, "{op:?}");
    }
    // The refusal leaves the connection open: the client may still say hello.
    client.hello(&hello_args(ClientKind::Cli, PROTO))?;
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    Ok(())
}

#[test]
fn neg_second_hello_is_invalid() -> TestResult {
    let host = Host::start()?;
    let mut client = host.user()?;
    let body = remote(client.hello(&hello_args(ClientKind::Cli, PROTO)))?;
    assert_eq!(code(&body), ErrorCode::Invalid);
    // The refusal leaves the caller as it was.
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    Ok(())
}

#[test]
fn neg_unknown_op_is_unsupported() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.raw_user()?;
    send(&mut conn, r#"{"v":1,"id":7,"op":"session.send","args":{}}"#)?;
    let (id, err) = refused(read_answer(&mut conn)?)?;
    assert_eq!((id, code(&err)), (7, ErrorCode::Unsupported));
    // An unknown op does not end the connection.
    send(&mut conn, r#"{"v":1,"id":8,"op":"ping","args":{}}"#)?;
    assert_eq!(accepted(read_answer(&mut conn)?)?, (8, json!({})));
    Ok(())
}

#[test]
fn neg_unknown_op_before_hello_is_unsupported() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.connect()?;
    send(&mut conn, r#"{"v":1,"id":3,"op":"session.send","args":{}}"#)?;
    let (id, err) = refused(read_answer(&mut conn)?)?;
    assert_eq!((id, code(&err)), (3, ErrorCode::Unsupported));
    Ok(())
}

#[test]
fn neg_known_ops_without_a_handler_are_unsupported() -> TestResult {
    let host = Host::start()?;
    let mut client = host.user()?;
    for op in [OpName::AgentSpawn, OpName::HookDeliver] {
        let body = remote(client.call(op, json!({})))?;
        assert_eq!(code(&body), ErrorCode::Unsupported, "{op:?}");
    }
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    Ok(())
}

#[test]
fn neg_request_v2_is_invalid() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.raw_user()?;
    send(&mut conn, r#"{"v":2,"id":7,"op":"ping","args":{}}"#)?;
    // Interpretation: the answer carries the request's own id, and the connection stays open.
    let (id, err) = refused(read_answer(&mut conn)?)?;
    assert_eq!((id, code(&err)), (7, ErrorCode::Invalid));
    send(&mut conn, r#"{"v":1,"id":8,"op":"ping","args":{}}"#)?;
    assert_eq!(accepted(read_answer(&mut conn)?)?, (8, json!({})));
    Ok(())
}

#[test]
fn neg_request_of_the_wrong_shape_is_invalid_with_its_own_id() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.raw_user()?;
    for text in [
        r#"{"v":1,"id":5,"args":{}}"#,
        r#"{"v":1,"id":5,"op":7,"args":{}}"#,
        r#"{"v":1,"id":5,"op":"ping"}"#,
        r#"{"v":"1","id":5,"op":"ping","args":{}}"#,
        r#"{"v":1,"id":5,"op":"ping","args":{},"extra":true}"#,
    ] {
        send(&mut conn, text)?;
        let (id, err) = refused(read_answer(&mut conn)?)?;
        assert_eq!((id, code(&err)), (5, ErrorCode::Invalid), "{text}");
    }
    send(&mut conn, r#"{"v":1,"id":6,"op":"ping","args":{}}"#)?;
    assert_eq!(accepted(read_answer(&mut conn)?)?, (6, json!({})));
    Ok(())
}

#[test]
fn neg_request_without_a_readable_id_answers_id_0_and_closes() -> TestResult {
    let host = Host::start()?;
    for text in [
        r#"{"v":1,"op":"ping","args":{}}"#,
        r#"{"v":1,"id":"7","op":"ping","args":{}}"#,
        r#"{"v":1,"id":-1,"op":"ping","args":{}}"#,
        r#"{"v":1,"id":4294967296,"op":"ping","args":{}}"#,
    ] {
        let mut conn = host.connect()?;
        send(&mut conn, text)?;
        let (id, err) = refused(read_answer(&mut conn)?)?;
        assert_eq!((id, code(&err)), (0, ErrorCode::Invalid), "{text}");
        assert_closed(&mut conn);
    }
    Ok(())
}

#[test]
fn neg_undecodable_json_answers_invalid_with_id_0() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.connect()?;
    send(&mut conn, "this is not json")?;
    let (id, err) = refused(read_answer(&mut conn)?)?;
    assert_eq!((id, code(&err)), (0, ErrorCode::Invalid));
    assert_closed(&mut conn);
    Ok(())
}

#[test]
fn neg_frame_that_is_not_an_object_is_invalid() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.connect()?;
    send(&mut conn, r#"[1,7,"ping",{}]"#)?;
    let (id, err) = refused(read_answer(&mut conn)?)?;
    assert_eq!((id, code(&err)), (0, ErrorCode::Invalid));
    assert_closed(&mut conn);
    Ok(())
}

#[test]
fn neg_oversize_frame_closes_without_answer_and_host_serves_next() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.connect()?;
    // Only the header goes out: the host refuses the length before it reads a body.
    conn.write_all(&(MAX_FRAME_BYTES + 1).to_be_bytes())?;
    conn.flush()?;
    assert_closed(&mut conn);
    let mut next = host.user()?;
    assert_eq!(next.call(OpName::Ping, json!({}))?, json!({}));
    Ok(())
}

#[test]
fn neg_frame_cut_short_ends_the_connection_and_host_serves_next() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.connect()?;
    // A header that promises 10 bytes, 3 bytes of them, then the client goes away.
    conn.write_all(&10_u32.to_be_bytes())?;
    conn.write_all(b"{\"v")?;
    conn.flush()?;
    drop(conn);
    let mut next = host.user()?;
    assert_eq!(next.call(OpName::Status, json!({}))?, json!({"agents": []}));
    Ok(())
}

#[test]
fn neg_remote_client_is_unsupported() -> TestResult {
    let host = Host::start()?;
    let mut client = host.client()?;
    let body = remote(client.hello(&hello_args(ClientKind::Remote, PROTO)))?;
    assert_eq!(code(&body), ErrorCode::Unsupported);
    Ok(())
}

#[test]
fn neg_ping_after_a_refused_hello_is_forbidden() -> TestResult {
    let host = Host::start()?;
    let mut client = host.client()?;
    let body = remote(client.hello(&hello_args(ClientKind::Remote, PROTO)))?;
    assert_eq!(code(&body), ErrorCode::Unsupported);
    // A refused hello makes no caller: nothing else is allowed on this connection.
    let body = remote(client.call(OpName::Ping, json!({})))?;
    assert_eq!(code(&body), ErrorCode::Forbidden);
    // The client may try again as itself.
    client.hello(&hello_args(ClientKind::Cli, PROTO))?;
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    Ok(())
}

#[test]
fn neg_hello_with_major_2_names_host_proto_and_agent_count() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.connect()?;
    send(
        &mut conn,
        r#"{"v":1,"id":1,"op":"hello","args":{"proto":[2,0],"client":"cli","version":"9"}}"#,
    )?;
    let (id, err) = refused(read_answer(&mut conn)?)?;
    assert_eq!(id, 1);
    assert_eq!(code(&err), ErrorCode::Unsupported);
    assert_eq!(err.reason.as_deref(), Some("proto"));
    assert_eq!(err.detail, Some(json!({"proto": [1, 0], "agents": 0})));
    assert_closed(&mut conn);

    // The client facade reads the same answer as a protocol mismatch.
    let conn = host.connect()?;
    let mut probe = conn.try_clone()?;
    let mut client = HostClient::new(conn);
    assert_eq!(
        client.hello(&hello_args(ClientKind::Cli, Proto(2, 0))),
        Err(ClientError::ProtoMismatch {
            host: PROTO,
            agents: 0
        })
    );
    assert_closed(&mut probe);
    Ok(())
}

#[test]
fn pos_hello_of_another_minor_is_served() -> TestResult {
    let host = Host::start()?;
    let reply = host
        .client()?
        .hello(&hello_args(ClientKind::Cli, Proto(1, 7)))?;
    assert_eq!(reply.proto, PROTO);
    Ok(())
}

#[test]
fn neg_hello_args_that_are_not_an_object_close_the_connection() -> TestResult {
    let host = Host::start()?;
    for args in ["[1,0]", "null", "\"cli\"", "7"] {
        let mut conn = host.connect()?;
        send(
            &mut conn,
            &format!(r#"{{"v":1,"id":1,"op":"hello","args":{args}}}"#),
        )?;
        let (id, err) = refused(read_answer(&mut conn)?)?;
        assert_eq!((id, code(&err)), (1, ErrorCode::Invalid), "{args}");
        assert_closed(&mut conn);
    }
    Ok(())
}

#[test]
fn neg_hello_args_of_the_wrong_shape_are_invalid_and_make_no_caller() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.connect()?;
    for args in [
        "{}",
        r#"{"proto":[1,0],"client":"cli"}"#,
        r#"{"proto":[1,0],"client":"browser","version":"1"}"#,
        r#"{"proto":[1,0],"client":"cli","version":"1","extra":1}"#,
        r#"{"proto":"1.0","client":"cli","version":"1"}"#,
    ] {
        send(
            &mut conn,
            &format!(r#"{{"v":1,"id":2,"op":"hello","args":{args}}}"#),
        )?;
        let (id, err) = refused(read_answer(&mut conn)?)?;
        assert_eq!((id, code(&err)), (2, ErrorCode::Invalid), "{args}");
    }
    send(&mut conn, r#"{"v":1,"id":3,"op":"ping","args":{}}"#)?;
    let (id, err) = refused(read_answer(&mut conn)?)?;
    assert_eq!((id, code(&err)), (3, ErrorCode::Forbidden));
    Ok(())
}

#[test]
fn neg_ping_and_status_take_no_arguments() -> TestResult {
    let host = Host::start()?;
    let mut conn = host.raw_user()?;
    for op in ["ping", "status"] {
        for args in [r#"{"x":1}"#, "null", "[]", "7", "\"\""] {
            send(
                &mut conn,
                &format!(r#"{{"v":1,"id":4,"op":"{op}","args":{args}}}"#),
            )?;
            let (id, err) = refused(read_answer(&mut conn)?)?;
            assert_eq!((id, code(&err)), (4, ErrorCode::Invalid), "{op} {args}");
        }
    }
    Ok(())
}

#[test]
fn neg_the_plain_user_may_not_shut_down() -> TestResult {
    let host = Host::start()?;
    let mut client = host.user()?;
    for end_agents in [false, true] {
        let body = remote(client.call(OpName::Shutdown, json!({"end_agents": end_agents})))?;
        assert_eq!(code(&body), ErrorCode::Forbidden, "{end_agents}");
    }
    // The host is still there.
    assert_eq!(client.call(OpName::Ping, json!({}))?, json!({}));
    Ok(())
}

#[test]
fn neg_peer_of_another_owner_is_dropped_unread() -> TestResult {
    let me = current_owner()?;
    #[cfg(unix)]
    let other = match me {
        Owner::Uid(uid) => Owner::Uid(uid.wrapping_add(1)),
        Owner::Sid(_) => return Err("a Unix user is a uid".into()),
    };
    #[cfg(windows)]
    let other = Owner::Sid("S-1-5-21-1-2-3-1000".to_owned());
    assert_ne!(me, other);
    let host = Host::start_as(other)?;
    let mut conn = Conn::connect(&host.endpoint)?;
    // The host may have dropped the connection already, and macOS then refuses a read timeout;
    // the timeout only keeps a host that waits for a frame from hanging the test.
    let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
    // The client sends nothing. A host that served this peer would wait for a frame and the read
    // would time out; one that drops it unread closes the connection.
    assert_closed(&mut conn);
    Ok(())
}
