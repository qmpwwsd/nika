//! `HostClient`: the framed request and answer facade over any stream.
//!
//! A [`HostClient`] writes one [`Request`] per call as a frame (see [`crate::frame`]) and reads
//! frames until the [`Answer`] to it arrives. The stream is the caller's: a Unix socket, a named
//! pipe or an in-memory fake, so the kernel makes no OS call of its own. The CLI and the hook
//! client use it; the host answers it.

use std::fmt;
use std::io::{ErrorKind, Read, Write};

use serde::Deserialize;
use serde_json::{Value, from_slice, from_value, to_value};

use crate::error::{ErrorBody, ErrorCode};
use crate::frame::{FrameError, read_frame, write_frame};
use crate::ops::OpName;
use crate::proto::{Answer, HelloArgs, HelloReply, PROTO_REASON, Proto, Request};

/// Why a call did not return the host's data.
///
/// After [`Io`](Self::Io), [`Frame`](Self::Frame) or [`Protocol`](Self::Protocol) the
/// connection is no longer in step with the host; see [`HostClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// The stream failed.
    Io(ErrorKind),
    /// The stream ended, or a frame was cut short or over the size limit.
    Frame(FrameError),
    /// The host answered with an error.
    Remote(ErrorBody),
    /// The host broke the protocol: the text is the client's own, never the host's.
    Protocol(&'static str),
    /// The host speaks another major protocol than the client (only from `hello`).
    ProtoMismatch {
        /// The protocol the host speaks.
        host: Proto,
        /// How many agents the host is running, so the user knows what a restart would end.
        agents: u32,
    },
}

impl From<FrameError> for ClientError {
    fn from(error: FrameError) -> Self {
        match error {
            FrameError::Io(kind) => Self::Io(kind),
            other => Self::Frame(other),
        }
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(kind) => write!(f, "i/o error: {kind}"),
            Self::Frame(error) => write!(f, "{error}"),
            Self::Remote(body) => {
                write!(f, "the host refused: {}", body.code.as_str())?;
                match &body.reason {
                    // The reason is the host's text: escape it so it cannot drive a terminal.
                    Some(reason) => write!(f, " ({})", reason.escape_debug()),
                    None => Ok(()),
                }
            }
            Self::Protocol(text) => write!(f, "the host broke the protocol: {text}"),
            Self::ProtoMismatch { host, agents } => write!(
                f,
                "the host speaks protocol {}.{} and runs {agents} agents",
                host.0, host.1
            ),
        }
    }
}

impl std::error::Error for ClientError {}

/// The `detail` of a `hello` refused for its protocol. The host's side is read loosely, so a
/// field a newer minor adds is skipped.
#[derive(Deserialize)]
struct MismatchDetail {
    proto: Proto,
    agents: u32,
}

/// Turns the error body of a refused `hello` into the error the caller sees.
fn hello_error(body: ErrorBody) -> ClientError {
    if body.code != ErrorCode::Unsupported || body.reason.as_deref() != Some(PROTO_REASON) {
        return ClientError::Remote(body);
    }
    match body.detail.map(from_value::<MismatchDetail>) {
        Some(Ok(MismatchDetail { proto, agents })) => ClientError::ProtoMismatch {
            host: proto,
            agents,
        },
        _ => ClientError::Protocol("protocol mismatch without a readable detail"),
    }
}

/// Whether a frame is something the host said on its own: a JSON object with an `ev` key.
fn is_event(frame: &Value) -> bool {
    frame
        .as_object()
        .is_some_and(|fields| fields.contains_key("ev"))
}

/// Sends requests to the host over `S` and reads the answers, one at a time.
///
/// Request ids start at 1 and rise by one per request. Only one request is ever in flight, so
/// the counter wraps back to 1 after `u32::MAX` (an id already answered is never confused with
/// the one awaited).
///
/// A frame the host sends on its own (it holds an `ev` key) while an answer is awaited is
/// skipped, whatever it holds and however many come.
///
/// # After an error
///
/// A [`ClientError::Io`], [`ClientError::Frame`] or [`ClientError::Protocol`] may leave the
/// stream in the middle of a frame or out of step with the host's answers: **drop the client**
/// then. [`ClientError::Remote`] and [`ClientError::ProtoMismatch`] are complete answers and
/// leave the connection in step.
#[derive(Debug)]
pub struct HostClient<S> {
    stream: S,
    next_id: u32,
}

impl<S: Read + Write> HostClient<S> {
    /// A client over `stream` that has sent nothing yet.
    #[must_use]
    pub const fn new(stream: S) -> Self {
        Self { stream, next_id: 1 }
    }

    /// Introduces the client to the host: sends `hello` with `args` and returns the host's
    /// [`HelloReply`].
    ///
    /// The reply's protocol is not compared with the client's: a caller that wants to refuse a
    /// host of another major reads [`HelloReply::proto`] with
    /// [`check_major`](crate::proto::check_major).
    ///
    /// # Errors
    ///
    /// [`ClientError::ProtoMismatch`] when the host refuses for its major protocol (an error
    /// answer of code `unsupported`, reason `proto` and a `detail` of `proto` and `agents`);
    /// [`ClientError::Protocol`] for such an answer whose `detail` cannot be read and for a
    /// reply that is not a [`HelloReply`]; otherwise as [`call`](Self::call).
    pub fn hello(&mut self, args: &HelloArgs) -> Result<HelloReply, ClientError> {
        let args =
            to_value(args).map_err(|_| ClientError::Protocol("hello arguments not encodable"))?;
        let data = self
            .request(OpName::Hello, args)
            .map_err(|error| match error {
                ClientError::Remote(body) => hello_error(body),
                other => other,
            })?;
        from_value(data).map_err(|_| ClientError::Protocol("hello reply of an unknown shape"))
    }

    /// Asks the host for `op` with `args` and returns the `data` of its answer.
    ///
    /// # Errors
    ///
    /// [`ClientError::Remote`] when the host answers with an error; [`ClientError::Io`] when the
    /// stream fails; [`ClientError::Frame`] when the stream ends, a frame is cut short or the
    /// request or the answer is over the frame limit; [`ClientError::Protocol`] when a frame is
    /// not JSON, is not an answer, or answers another request.
    pub fn call(&mut self, op: OpName, args: Value) -> Result<Value, ClientError> {
        self.request(op, args)
    }

    /// The stream, for what goes on after a request's answer: an op that takes the connection
    /// over. Call it only after a complete answer; nothing of the stream is read ahead.
    #[must_use]
    pub fn into_stream(self) -> S {
        self.stream
    }

    /// The id for the next request. After `u32::MAX` it goes back to 1: `checked_add` never
    /// overflows, so a debug build cannot panic here.
    fn take_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = id.checked_add(1).unwrap_or(1);
        id
    }

    /// Writes one request and reads until its answer.
    fn request(&mut self, op: OpName, args: Value) -> Result<Value, ClientError> {
        let id = self.take_id();
        let body = serde_json::to_vec(&Request::new(id, op.as_str(), args))
            .map_err(|_| ClientError::Protocol("request not encodable"))?;
        write_frame(&mut self.stream, &body)?;
        loop {
            let frame: Value = from_slice(&read_frame(&mut self.stream)?)
                .map_err(|_| ClientError::Protocol("frame is not JSON"))?;
            if is_event(&frame) {
                continue;
            }
            let answer: Answer =
                from_value(frame).map_err(|_| ClientError::Protocol("frame is not an answer"))?;
            return match answer {
                Answer::Ok { id: got, data } if got == id => Ok(data),
                Answer::Err { id: got, err } if got == id => Err(ClientError::Remote(err)),
                Answer::Ok { .. } | Answer::Err { .. } => {
                    Err(ClientError::Protocol("answer to another request"))
                }
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Cursor, ErrorKind, Read, Write};

    use serde_json::{Value, from_slice, json};

    use super::*;
    use crate::error::{ConflictReason, ErrorCode};
    use crate::frame::{MAX_FRAME_BYTES, read_frame, write_frame};
    use crate::proto::{CallerKind, CallerView, ClientKind, HostInfo, PROTO};

    /// What the host says: the frames in `input`; what the client wrote lands in `output`.
    struct Duplex {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl Read for Duplex {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.input.read(buf)
        }
    }

    impl Write for Duplex {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.output.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Fails every `read` and `write` with `kind`.
    struct Failing(ErrorKind);

    impl Read for Failing {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
    }

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(self.0.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(self.0.into())
        }
    }

    #[test]
    fn pos_into_stream_gives_the_stream_after_the_answer_with_the_rest_unread() {
        let mut bytes = wire(&[r#"{"id":1,"ok":true,"data":{}}"#]);
        bytes.extend_from_slice(b"rest");
        let mut client = client_with(bytes);
        client.call(OpName::Ping, json!({})).unwrap();

        let mut stream = client.into_stream();

        let mut rest = Vec::new();
        stream.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, b"rest");
    }

    /// Takes what is written, and resets the connection when read.
    struct WriteOnly(Vec<u8>);

    impl Read for WriteOnly {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(ErrorKind::ConnectionReset.into())
        }
    }

    impl Write for WriteOnly {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Each text as one frame, back to back.
    fn wire(frames: &[&str]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for frame in frames {
            write_frame(&mut bytes, frame.as_bytes()).unwrap();
        }
        bytes
    }

    /// A client whose host says `frames`.
    fn client(frames: &[&str]) -> HostClient<Duplex> {
        client_with(wire(frames))
    }

    fn client_with(input: Vec<u8>) -> HostClient<Duplex> {
        HostClient::new(Duplex {
            input: Cursor::new(input),
            output: Vec::new(),
        })
    }

    /// The JSON of every frame the client wrote.
    fn sent(client: &HostClient<Duplex>) -> Vec<Value> {
        let mut reader = Cursor::new(client.stream.output.clone());
        let mut frames = Vec::new();
        while let Ok(body) = read_frame(&mut reader) {
            frames.push(from_slice(&body).unwrap());
        }
        frames
    }

    fn hello_args() -> HelloArgs {
        HelloArgs {
            proto: PROTO,
            client: ClientKind::Cli,
            version: "1.0.0-dev.1".to_owned(),
            agent_token: None,
        }
    }

    const HELLO_OK: &str = r#"{"id":1,"ok":true,"data":{"proto":[1,2],"host":{"version":"1.0.0-dev.1","pid":4242},"caller":{"kind":"user"}}}"#;

    #[test]
    fn pos_call_writes_one_request_frame_and_returns_data() {
        let mut client = client(&[r#"{"id":1,"ok":true,"data":{"pong":true}}"#]);
        let data = client.call(OpName::Ping, json!({})).unwrap();
        assert_eq!(data, json!({"pong": true}));
        let mut expected = Vec::new();
        write_frame(&mut expected, br#"{"v":1,"id":1,"op":"ping","args":{}}"#).unwrap();
        assert_eq!(client.stream.output, expected);
    }

    #[test]
    fn pos_call_sends_the_wire_name_and_the_args_of_the_op() {
        let mut client = client(&[r#"{"id":1,"ok":true,"data":null}"#]);
        client
            .call(OpName::AgentSpawn, json!({"name": "demo"}))
            .unwrap();
        assert_eq!(
            sent(&client),
            [json!({"v": 1, "id": 1, "op": "agent.spawn", "args": {"name": "demo"}})]
        );
    }

    #[test]
    fn pos_null_data_is_data() {
        let mut client = client(&[r#"{"id":1,"ok":true,"data":null}"#]);
        assert_eq!(client.call(OpName::Ping, json!({})), Ok(Value::Null));
    }

    #[test]
    fn pos_ids_increase() {
        let mut client = client(&[
            r#"{"id":1,"ok":true,"data":1}"#,
            r#"{"id":2,"ok":true,"data":2}"#,
        ]);
        assert_eq!(client.call(OpName::Ping, json!({})), Ok(json!(1)));
        assert_eq!(client.call(OpName::Status, json!({})), Ok(json!(2)));
        let ids: Vec<Value> = sent(&client).iter().map(|r| r["id"].clone()).collect();
        assert_eq!(ids, [json!(1), json!(2)]);
    }

    #[test]
    fn pos_events_before_the_answer_are_skipped() {
        let mut client = client(&[
            r#"{"ev":"agent.status","seq":1,"data":{"status":"waiting"}}"#,
            r#"{"ev":"agent.status","seq":2,"data":null}"#,
            r#"{"id":1,"ok":true,"data":"after the events"}"#,
        ]);
        assert_eq!(
            client.call(OpName::Ping, json!({})),
            Ok(json!("after the events"))
        );
        assert_eq!(sent(&client).len(), 1, "events are never answered");
    }

    #[test]
    fn pos_a_frame_is_an_event_when_its_top_level_object_has_an_ev_key() {
        // Skipped whatever else they hold: a malformed event, or one that looks like an answer.
        let mut client = client(&[
            r#"{"ev":7}"#,
            r#"{"ev":"x","id":1,"ok":true,"data":"not this one"}"#,
            r#"{"id":1,"ok":true,"data":{"ev":"x"}}"#,
        ]);
        // An `ev` key below the top level does not make the answer an event.
        assert_eq!(client.call(OpName::Ping, json!({})), Ok(json!({"ev": "x"})));
    }

    #[test]
    fn pos_hello_sends_hello_args_and_returns_the_reply() {
        let mut client = client(&[HELLO_OK]);
        let reply = client.hello(&hello_args()).unwrap();
        assert_eq!(
            reply,
            HelloReply {
                proto: Proto(1, 2),
                host: HostInfo {
                    version: "1.0.0-dev.1".to_owned(),
                    pid: 4242,
                },
                caller: CallerView {
                    kind: CallerKind::User,
                    project: None,
                    name: None,
                },
            }
        );
        assert_eq!(
            sent(&client),
            [json!({
                "v": 1, "id": 1, "op": "hello",
                "args": {"proto": [1, 0], "client": "cli", "version": "1.0.0-dev.1"}
            })]
        );
    }

    #[test]
    fn neg_answer_with_another_id_is_a_protocol_error() {
        for answer in [
            r#"{"id":2,"ok":true,"data":{}}"#,
            r#"{"id":0,"ok":true,"data":{}}"#,
            r#"{"id":2,"ok":false,"err":{"code":"internal"}}"#,
        ] {
            let mut client = client(&[answer]);
            let result = client.call(OpName::Ping, json!({}));
            assert!(matches!(result, Err(ClientError::Protocol(_))), "{answer}");
        }
    }

    #[test]
    fn neg_error_answer_is_remote() {
        let mut client =
            client(&[r#"{"id":1,"ok":false,"err":{"code":"conflict","reason":"not-idle"}}"#]);
        let result = client.call(OpName::Shutdown, json!({}));
        assert_eq!(
            result,
            Err(ClientError::Remote(ErrorBody {
                code: ErrorCode::Conflict,
                reason: Some(ConflictReason::NotIdle.as_str().to_owned()),
                detail: None,
            }))
        );
    }

    #[test]
    fn neg_oversize_answer_is_a_frame_error() {
        let mut header = (MAX_FRAME_BYTES + 1).to_be_bytes().to_vec();
        header.extend_from_slice(b"body that stays unread");
        let mut client = client_with(header);
        assert_eq!(
            client.call(OpName::Ping, json!({})),
            Err(ClientError::Frame(FrameError::TooLarge(
                MAX_FRAME_BYTES + 1
            )))
        );
    }

    #[test]
    fn neg_hello_major_mismatch() {
        let mut client = client(&[
            r#"{"id":1,"ok":false,"err":{"code":"unsupported","reason":"proto","detail":{"proto":[2,0],"agents":3}}}"#,
        ]);
        let e = client.hello(&hello_args()).unwrap_err();
        assert!(matches!(
            e,
            ClientError::ProtoMismatch {
                host: Proto(2, 0),
                agents: 3
            }
        ));
    }

    /// An error answer to request 1 with this `err` body.
    fn err_answer(err: &str) -> String {
        format!(r#"{{"id":1,"ok":false,"err":{err}}}"#)
    }

    #[test]
    fn neg_hello_mismatch_with_a_detail_that_does_not_parse_is_a_protocol_error() {
        for detail in [
            r#","detail":null"#,
            r#","detail":{"proto":[2,0]}"#,
            r#","detail":{"agents":3}"#,
            r#","detail":{"proto":"2.0","agents":3}"#,
            r#","detail":{"proto":[2],"agents":3}"#,
            r#","detail":{"proto":[2,0],"agents":-1}"#,
            r#","detail":{"proto":[2,0],"agents":4294967296}"#,
            r#","detail":[2,0]"#,
            "",
        ] {
            let err = format!(r#"{{"code":"unsupported","reason":"proto"{detail}}}"#);
            let mut client = client(&[&err_answer(&err)]);
            let e = client.hello(&hello_args()).unwrap_err();
            assert!(matches!(e, ClientError::Protocol(_)), "{detail}: {e:?}");
        }
    }

    #[test]
    fn pos_hello_mismatch_detail_may_carry_more_than_it_needs() {
        let err = r#"{"code":"unsupported","reason":"proto","detail":{"proto":[3,1],"agents":0,"note":"x"}}"#;
        let e = client(&[&err_answer(err)])
            .hello(&hello_args())
            .unwrap_err();
        assert_eq!(
            e,
            ClientError::ProtoMismatch {
                host: Proto(3, 1),
                agents: 0
            }
        );
    }

    #[test]
    fn neg_hello_errors_that_are_not_a_mismatch_stay_remote() {
        let detail = r#","detail":{"proto":[2,0],"agents":3}"#;
        for err in [
            format!(r#"{{"code":"unsupported","reason":"platform"{detail}}}"#),
            format!(r#"{{"code":"unsupported"{detail}}}"#),
            format!(r#"{{"code":"invalid","reason":"proto"{detail}}}"#),
            r#"{"code":"forbidden"}"#.to_owned(),
        ] {
            let e = client(&[&err_answer(&err)])
                .hello(&hello_args())
                .unwrap_err();
            assert!(matches!(e, ClientError::Remote(_)), "{err}: {e:?}");
        }
    }

    #[test]
    fn neg_mismatch_shaped_error_from_another_op_stays_remote() {
        let err = r#"{"code":"unsupported","reason":"proto","detail":{"proto":[2,0],"agents":3}}"#;
        let e = client(&[&err_answer(err)])
            .call(OpName::Status, json!({}))
            .unwrap_err();
        assert!(matches!(e, ClientError::Remote(_)), "{e:?}");
    }

    #[test]
    fn neg_hello_reply_of_the_wrong_shape_is_a_protocol_error() {
        for data in ["{}", "null", r#"{"proto":[1,0]}"#, r#""hi""#] {
            let answer = format!(r#"{{"id":1,"ok":true,"data":{data}}}"#);
            let e = client(&[&answer]).hello(&hello_args()).unwrap_err();
            assert!(matches!(e, ClientError::Protocol(_)), "{data}: {e:?}");
        }
    }

    #[test]
    fn neg_answer_that_is_not_an_answer_is_a_protocol_error() {
        for body in [
            "not json",
            "",
            "[]",
            "null",
            "7",
            r#"{"id":1,"ok":true}"#,
            r#"{"id":1,"ok":true,"data":1,"err":{"code":"internal"}}"#,
            r#"{"id":1,"data":1}"#,
            r#"{"ok":true,"data":1}"#,
        ] {
            let mut client = client(&[body]);
            let result = client.call(OpName::Ping, json!({}));
            assert!(matches!(result, Err(ClientError::Protocol(_))), "{body}");
        }
    }

    #[test]
    fn neg_the_stream_ending_is_a_frame_error() {
        let mut none = client(&[]);
        assert_eq!(
            none.call(OpName::Ping, json!({})),
            Err(ClientError::Frame(FrameError::Closed))
        );
        let mut cut = client_with(vec![0, 0, 0, 9, b'{']);
        assert_eq!(
            cut.call(OpName::Ping, json!({})),
            Err(ClientError::Frame(FrameError::Truncated))
        );
        let mut only_events = client(&[r#"{"ev":"x","seq":1,"data":null}"#]);
        assert_eq!(
            only_events.call(OpName::Ping, json!({})),
            Err(ClientError::Frame(FrameError::Closed)),
            "an event is not the answer"
        );
    }

    #[test]
    fn neg_io_errors_keep_their_kind() {
        let mut broken = HostClient::new(Failing(ErrorKind::BrokenPipe));
        assert_eq!(
            broken.call(OpName::Ping, json!({})),
            Err(ClientError::Io(ErrorKind::BrokenPipe))
        );
        // The request goes out, then reading the answer fails.
        let mut reset = HostClient::new(WriteOnly(Vec::new()));
        assert_eq!(
            reset.call(OpName::Ping, json!({})),
            Err(ClientError::Io(ErrorKind::ConnectionReset))
        );
        assert!(!reset.stream.0.is_empty(), "the request was written first");
    }

    #[test]
    fn neg_oversize_request_is_refused_and_nothing_is_written() {
        let big = "x".repeat(usize::try_from(MAX_FRAME_BYTES).unwrap());
        let mut client = client(&[]);
        let result = client.call(OpName::AgentSpawn, json!({ "brief": big }));
        assert!(matches!(
            result,
            Err(ClientError::Frame(FrameError::TooLarge(_)))
        ));
        assert_eq!(client.stream.output, Vec::<u8>::new(), "nothing is written");
    }

    #[test]
    fn pos_the_id_counter_wraps_to_one_and_never_panics() {
        let mut client = client(&[
            r#"{"id":4294967295,"ok":true,"data":1}"#,
            r#"{"id":1,"ok":true,"data":2}"#,
        ]);
        client.next_id = u32::MAX;
        assert_eq!(client.call(OpName::Ping, json!({})), Ok(json!(1)));
        assert_eq!(client.call(OpName::Ping, json!({})), Ok(json!(2)));
        let ids: Vec<Value> = sent(&client).iter().map(|r| r["id"].clone()).collect();
        assert_eq!(ids, [json!(u32::MAX), json!(1)]);
    }

    #[test]
    fn pos_the_client_goes_on_after_a_remote_error() {
        let mut client = client(&[
            &err_answer(r#"{"code":"not_found"}"#),
            r#"{"id":2,"ok":true,"data":"fine"}"#,
        ]);
        assert!(matches!(
            client.call(OpName::Status, json!({})),
            Err(ClientError::Remote(_))
        ));
        assert_eq!(client.call(OpName::Status, json!({})), Ok(json!("fine")));
    }

    #[test]
    fn pos_error_text_names_the_cause_and_never_passes_escapes() {
        let mismatch = ClientError::ProtoMismatch {
            host: Proto(2, 0),
            agents: 3,
        };
        let text = mismatch.to_string();
        assert!(text.contains("2.0") && text.contains('3'), "{text}");
        let remote = ClientError::Remote(ErrorBody {
            code: ErrorCode::Conflict,
            reason: Some("not-idle\u{1b}[31m\u{9b}31m\u{202e}".to_owned()),
            detail: None,
        });
        let text = remote.to_string();
        assert!(
            text.contains("conflict") && text.contains("not-idle"),
            "{text}"
        );
        for raw in ['\u{1b}', '\u{9b}', '\u{202e}'] {
            assert!(
                !text.contains(raw),
                "no raw control or bidi character from the peer: {text:?}"
            );
        }
        assert!(
            ClientError::Protocol("answer is not JSON")
                .to_string()
                .contains("answer is not JSON")
        );
        let text = ClientError::Frame(FrameError::Closed).to_string();
        assert!(text.contains("closed"), "{text}");
        let text = ClientError::Io(ErrorKind::BrokenPipe).to_string();
        assert!(text.contains("broken pipe"), "{text}");
    }
}
