//! `nika hook <event>`: how Claude reaches the host with a hook when it runs a command (the H2
//! transport). It reads the hook's body on stdin and the two tokens from the environment, hands
//! them to the host and prints the host's reply.
//!
//! It never starts a host, and it always ends with 0: Claude reads exit code 2 as a refusal of
//! what it was about to do. When anything is wrong it prints nothing, and Claude goes on with its
//! own behaviour. No token, body or path of it is written anywhere.
//!
//! It closes its connection only once it has the answer: the host reads who a client is from its
//! process, so a client that sent its frame and left could not be told apart.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::time::Duration;

use nika_kernel::client::HostClient;
use nika_kernel::ids::{AgentToken, HookToken};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{ClientKind, HelloArgs, PROTO};
use nika_platform::channel::{Endpoint, ServerCheck, connect_checked};
use nika_platform::user::Owner;
use serde_json::{Map, Value, from_slice, json};

use crate::cmd::status::{HostPlace, limit_holds};
use crate::{exit, out};

/// The most of a hook's body that is read: 1 MiB.
const BODY_MAX: u64 = 1 << 20;

/// The name of the variable that holds the agent's token.
const AGENT_TOKEN_VAR: &str = "NIKA_AGENT_TOKEN";

/// The name of the variable that holds the token of the agent's hooks.
const HOOK_TOKEN_VAR: &str = "NIKA_HOOK_TOKEN";

/// The one event whose answer the host may keep back.
const HELD_EVENT: &str = "PermissionRequest";

/// How long a held answer is waited for: past the host's hold and Claude's own limit of 600 s.
const HELD_WAIT: Duration = Duration::from_secs(610);

/// How long any other answer is waited for: Claude's own limit for those hooks.
const REPLY_WAIT: Duration = Duration::from_secs(10);

/// One hook to deliver.
struct Call {
    agent: AgentToken,
    /// The arguments of `hook.deliver`.
    args: Value,
    /// How long the answer is waited for.
    wait: Duration,
}

/// Runs `nika hook` with the arguments after `hook`. The exit code is always 0.
pub(crate) fn run(args: &[OsString]) -> u8 {
    let reply = answer(
        args,
        io::stdin().lock(),
        &|name| std::env::var_os(name),
        |call| {
            let place = HostPlace::of_this_environment().ok()?;
            deliver(&place.endpoint(), &place.me, &place.check, call)
        },
    );
    print_reply(&mut io::stdout().lock(), reply.as_ref());
    exit::OK
}

/// Writes `reply` as one line of JSON, and nothing when there is none.
fn print_reply(w: &mut dyn Write, reply: Option<&Value>) {
    if let Some(reply) = reply {
        // Nothing is said when the reply cannot be written either.
        let _ = out::print_json_line(w, reply).and_then(|()| w.flush());
    }
}

/// The host's reply to the hook that `args`, `input` and `var` make, delivered by `reach`; `None`
/// when they make none, and then `reach` is not called.
fn answer(
    args: &[OsString],
    input: impl Read,
    var: &dyn Fn(&str) -> Option<OsString>,
    reach: impl FnOnce(Call) -> Option<Value>,
) -> Option<Value> {
    reach(read_call(args, input, var)?)
}

/// The hook that one event name, a body on `input` and the two tokens of `var` make.
fn read_call(
    args: &[OsString],
    input: impl Read,
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Option<Call> {
    let [event] = args else {
        return None;
    };
    // The host says which events there are.
    let event = event.to_str()?;
    let hook = HookToken::parse(var(HOOK_TOKEN_VAR)?.to_str()?).ok()?;
    let agent = AgentToken::parse(var(AGENT_TOKEN_VAR)?.to_str()?).ok()?;
    let mut body = Vec::new();
    input.take(BODY_MAX + 1).read_to_end(&mut body).ok()?;
    if body.len() as u64 > BODY_MAX {
        return None;
    }
    let body: Map<String, Value> = from_slice(&body).ok()?;
    Some(Call {
        agent,
        args: json!({"token": hook.as_str(), "event": event, "body": body}),
        wait: if event == HELD_EVENT {
            HELD_WAIT
        } else {
            REPLY_WAIT
        },
    })
}

/// Says hello to the host at `endpoint` as the hook of an agent, hands it `call` and waits for the
/// answer. Nothing is sent to a server that `check` does not pass, and no host is started.
fn deliver(endpoint: &Endpoint, me: &Owner, check: &dyn ServerCheck, call: Call) -> Option<Value> {
    let conn = connect_checked(endpoint, me, check).ok()?;
    if !limit_holds(conn.set_read_timeout(Some(call.wait))) {
        return None;
    }
    let mut client = HostClient::new(conn);
    client
        .hello(&HelloArgs {
            proto: PROTO,
            client: ClientKind::Hook,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            agent_token: Some(call.agent),
        })
        .ok()?;
    client.call(OpName::HookDeliver, call.args).ok()
}

#[cfg(test)]
mod tests {
    use std::thread;

    use nika_kernel::frame::{FrameError, read_frame, write_frame};
    use nika_kernel::proto::Answer;
    use nika_platform::channel::{FakeServerCheck, Listener};
    #[cfg(unix)]
    use nika_platform::private_fs::ensure_private_dir;
    #[cfg(windows)]
    use nika_platform::rand::random_bytes;
    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;
    use serde_json::to_vec;

    use super::*;

    const TOKEN: &str = "0101010101010101010101010101010101010101010101010101010101010101";

    fn words(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    /// An environment that holds both tokens.
    fn tokens(name: &str) -> Option<OsString> {
        matches!(name, AGENT_TOKEN_VAR | HOOK_TOKEN_VAR).then(|| OsString::from(TOKEN))
    }

    /// The call of a `Stop` hook with `body` and the environment `var`, or whether none was made.
    fn reached(args: &[&str], body: &str, var: &dyn Fn(&str) -> Option<OsString>) -> bool {
        let mut reached = false;
        let reply = answer(&words(args), body.as_bytes(), var, |_| {
            reached = true;
            None
        });
        assert_eq!(reply, None);
        reached
    }

    #[test]
    fn pos_a_hook_with_both_tokens_is_delivered_as_the_op_takes_it() {
        let mut got = None;

        answer(
            &words(&["Stop"]),
            &br#"{"hook_event_name":"Stop"}"#[..],
            &tokens,
            |call| {
                got = Some((call.args, call.wait));
                None
            },
        );

        assert_eq!(
            got,
            Some((
                json!({"token": TOKEN, "event": "Stop", "body": {"hook_event_name": "Stop"}}),
                REPLY_WAIT
            ))
        );
    }

    #[test]
    fn pos_the_reply_is_printed_as_one_line() {
        let mut written = Vec::new();

        // A value with more than one level, which the form for people spreads over lines.
        print_reply(&mut written, Some(&json!({"a": {"b": "x\ny"}})));

        assert_eq!(written, b"{\"a\": {\"b\": \"x\\ny\"}}\n");
    }

    #[test]
    fn neg_nothing_is_printed_without_a_reply() {
        let mut written = Vec::new();

        print_reply(&mut written, None);

        assert_eq!(written, b"");
    }

    #[test]
    fn pos_only_a_permission_request_is_waited_for_past_the_hold() {
        let mut waited = None;

        answer(&words(&[HELD_EVENT]), &b"{}"[..], &tokens, |call| {
            waited = Some(call.wait);
            None
        });

        assert_eq!(waited, Some(Duration::from_secs(610)));
    }

    #[test]
    fn neg_nothing_is_reached_on_bad_stdin_or_missing_token_or_bad_args() {
        let too_long = format!(r#"{{"x":"{}"}}"#, "a".repeat(1 << 20));
        for body in ["", "stop", "[1]", "{} {}", &too_long] {
            assert!(!reached(&["Stop"], body, &tokens), "{body:.20}");
        }
        for missing in [AGENT_TOKEN_VAR, HOOK_TOKEN_VAR] {
            let var = |name: &str| (name != missing).then(|| OsString::from(TOKEN));
            assert!(!reached(&["Stop"], "{}", &var), "{missing}");
            let bad = |name: &str| Some(OsString::from(if name == missing { "x" } else { TOKEN }));
            assert!(!reached(&["Stop"], "{}", &bad), "{missing}");
        }
        for args in [&[][..], &["Stop", "x"]] {
            assert!(!reached(args, "{}", &tokens), "{args:?}");
        }
    }

    /// A listener of the test's own.
    fn a_listener(temp: &TempDir) -> (Listener, Endpoint) {
        #[cfg(unix)]
        let endpoint = {
            let run = temp.path().join("run");
            ensure_private_dir(&run, &current_owner().unwrap()).unwrap();
            Endpoint::Unix(run.join("s.sock"))
        };
        #[cfg(windows)]
        let endpoint = Endpoint::Pipe(format!(
            r"\\.\pipe\nika-test-{:016x}",
            u64::from_be_bytes(random_bytes::<8>().unwrap())
        ));
        #[cfg(windows)]
        let _ = temp;
        (Listener::bind(&endpoint).unwrap(), endpoint)
    }

    #[test]
    fn pos_nika_hook_frame_is_read_when_the_client_closes_after_its_reply() {
        let temp = TempDir::new().unwrap();
        let (listener, endpoint) = a_listener(&temp);
        // A host that is slow to read: the client has to be there still when its frame is read.
        let host = thread::spawn(move || {
            let mut conn = listener.accept().unwrap().conn;
            read_frame(&mut conn).unwrap();
            let answer = |conn: &mut _, id, data| {
                let answer = Answer::Ok { id, data };
                write_frame(conn, &to_vec(&answer).unwrap()).unwrap();
            };
            let welcome = json!({
                "proto": PROTO, "host": {"version": "0", "pid": 1}, "caller": {"kind": "agent"},
            });
            answer(&mut conn, 1, welcome);
            thread::sleep(Duration::from_millis(150));
            let frame = read_frame(&mut conn).unwrap();
            thread::sleep(Duration::from_millis(150));
            // Still open: a read waits and gives no end of stream.
            conn.set_read_timeout(Some(Duration::from_millis(100)))
                .unwrap();
            let open = matches!(read_frame(&mut conn), Err(FrameError::Io(_)));
            answer(&mut conn, 2, json!({}));
            (from_slice::<Value>(&frame).unwrap(), open)
        });
        let check = FakeServerCheck {
            allowed: vec![std::process::id()],
        };
        let call = Call {
            agent: AgentToken::parse(TOKEN).unwrap(),
            args: json!({"event": "Stop"}),
            wait: Duration::from_secs(5),
        };

        let reply = deliver(&endpoint, &current_owner().unwrap(), &check, call);

        assert_eq!(reply, Some(json!({})));
        let (frame, open) = host.join().unwrap();
        assert_eq!(frame["op"], "hook.deliver");
        assert_eq!(frame["args"], json!({"event": "Stop"}));
        assert!(open, "the client closed before it had its answer");
    }
}
