//! The strict http/1.1 subset of the listener: how the head of a request is read, and the checks
//! it must pass before the body is read. No sockets here: the functions take bytes and give a
//! verdict, so every refusal has one place.
//!
//! The checks run in the order the contract fixes, and the first one that fails decides the answer:
//! the head's shape (400, or 431 when it is too long), the path and event (404), the method (405),
//! `Host`, `Origin`, `Sec-Fetch-*` and the token (403), the content type (415), the length (411 or
//! 400), `Transfer-Encoding` (400) and the size (413). The body is read only after all of them, and
//! then checked by [`parse_hook`].

use std::fmt;

use nika_claude::hook::{ClaudeHook, HookEventName, HookParseError, parse_hook};
use nika_kernel::ids::AgentId;

/// The answer to every accepted hook, whatever the router said (Ruling P6): `{}`.
pub(super) const OK_RESPONSE: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
Content-Length: 2\r\nConnection: close\r\n\r\n{}";

/// Why a request is not taken: the status of the answer and a constant word for the log. The word
/// is never a header value, a path, a token or a body (S22).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Refusal {
    pub(super) status: u16,
    pub(super) reason: &'static str,
}

const fn refuse(status: u16, reason: &'static str) -> Refusal {
    Refusal { status, reason }
}

/// A head that is not the subset: the request line, a header line or the version is wrong.
const BAD_HEAD: Refusal = refuse(400, "headers");

/// A head that is longer than the limits.
pub(super) const HEAD_TOO_LONG: Refusal = refuse(431, "headers");

/// A path or event that is not one of the 11.
const NOT_FOUND: Refusal = refuse(404, "path");

/// The bytes the head's blank line begins at: the first `\r\n\r\n` that starts at `from` or later.
pub(super) fn head_end(buf: &[u8], from: usize) -> Option<usize> {
    let tail = buf.get(from..)?;
    let at = tail.windows(4).position(|w| w == b"\r\n\r\n")?;
    Some(from + at)
}

/// The headers whose names the checks look at, each as it was written.
///
/// `Debug` is written by hand: the token is a secret (S22), and a derived `Debug` would print it
/// the first time anyone formats a head into a log line or an error.
#[derive(Default)]
struct Headers {
    host: Option<String>,
    content_type: Option<String>,
    content_length: Option<String>,
    token: Option<String>,
    transfer_encoding: Option<String>,
    origin: bool,
    sec_fetch: bool,
}

impl fmt::Debug for Headers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Headers")
            .field("host", &self.host)
            .field("content_type", &self.content_type)
            .field("content_length", &self.content_length)
            .field("token", &Redacted(self.token.is_some()))
            .field("transfer_encoding", &self.transfer_encoding)
            .field("origin", &self.origin)
            .field("sec_fetch", &self.sec_fetch)
            .finish()
    }
}

/// A secret value in a `Debug` text: whether it is there, never what it is.
struct Redacted(bool);

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0 { "<set>" } else { "<none>" })
    }
}

/// A head that was read: the request line's parts and the headers that matter.
#[derive(Debug)]
pub(super) struct Head {
    post: bool,
    /// The event of the target, `None` when the target is not `/hook/<Event>` of one of the 11.
    event: Option<HookEventName>,
    headers: Headers,
}

/// What the checks before the body let through.
#[derive(Debug)]
pub(super) struct Admitted {
    pub(super) event: HookEventName,
    pub(super) agent: AgentId,
    /// The bytes of the body, which the head promised and the limit allows.
    pub(super) length: usize,
}

/// A character of a token (RFC 9110): a method or a header name.
fn is_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// A line may hold printable ASCII and a tab, and nothing else: no control character, no bare CR
/// or LF, no byte over 0x7f.
fn is_clean(line: &str) -> bool {
    line.bytes()
        .all(|b| b == b'\t' || (b' '..=b'~').contains(&b))
}

/// Optional white space around a header value.
fn trim_ows(value: &str) -> &str {
    value.trim_matches(|c| c == ' ' || c == '\t')
}

/// Reads the head: the bytes before the blank line, so the request line and then one header per
/// line, joined by CRLF.
///
/// # Errors
///
/// 431 when there are more than `max_headers` header lines, else 400 for a head that is not the
/// subset: a request line that is not `METHOD SP target SP HTTP/1.1`, a header line with no colon
/// or a name that is not a token (a fold and a space before the colon included), a byte that is
/// not printable ASCII, or one of the five headers that may appear once appearing twice.
pub(super) fn parse_head(bytes: &[u8], max_headers: usize) -> Result<Head, Refusal> {
    let text = std::str::from_utf8(bytes).map_err(|_| BAD_HEAD)?;
    let lines: Vec<&str> = text.split("\r\n").collect();
    let (request_line, header_lines) = lines.split_first().ok_or(BAD_HEAD)?;
    if header_lines.len() > max_headers {
        return Err(HEAD_TOO_LONG);
    }
    if !lines.iter().all(|line| is_clean(line)) {
        return Err(BAD_HEAD);
    }
    let (post, event) = parse_request_line(request_line)?;
    let mut headers = Headers::default();
    for line in header_lines {
        headers.take(line)?;
    }
    Ok(Head {
        post,
        event,
        headers,
    })
}

/// The method and the event of the target.
fn parse_request_line(line: &str) -> Result<(bool, Option<HookEventName>), Refusal> {
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some("HTTP/1.1"), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(BAD_HEAD);
    };
    if method.is_empty() || target.is_empty() || !method.bytes().all(is_token) {
        return Err(BAD_HEAD);
    }
    // Exactly `/hook/<Event>`: a query, a fragment, a `..` or a percent sign is no event name.
    let event = target.strip_prefix("/hook/").and_then(HookEventName::parse);
    Ok((method == "POST", event))
}

impl Headers {
    /// Takes one header line.
    fn take(&mut self, line: &str) -> Result<(), Refusal> {
        let (name, value) = line.split_once(':').ok_or(BAD_HEAD)?;
        if name.is_empty() || !name.bytes().all(is_token) {
            return Err(BAD_HEAD);
        }
        let value = trim_ows(value);
        let once = |slot: &mut Option<String>| {
            if slot.is_some() {
                return Err(refuse(400, "duplicate"));
            }
            *slot = Some(value.to_owned());
            Ok(())
        };
        if name.eq_ignore_ascii_case("host") {
            once(&mut self.host)
        } else if name.eq_ignore_ascii_case("content-length") {
            once(&mut self.content_length)
        } else if name.eq_ignore_ascii_case("content-type") {
            once(&mut self.content_type)
        } else if name.eq_ignore_ascii_case("x-nika-hook") {
            once(&mut self.token)
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            once(&mut self.transfer_encoding)
        } else {
            self.origin |= name.eq_ignore_ascii_case("origin");
            self.sec_fetch |= name
                .get(..10)
                .is_some_and(|start| start.eq_ignore_ascii_case("sec-fetch-"));
            Ok(())
        }
    }
}

impl Head {
    /// Runs the checks that come before the body, in order, and names the agent whose token came
    /// with the request.
    ///
    /// `host` is the one `Host` that passes: `127.0.0.1:<port>`. `auth` is the only comparison of a
    /// token, and says nothing of why it refused one.
    ///
    /// # Errors
    ///
    /// The [`Refusal`] of the first check that fails.
    pub(super) fn admit(
        &self,
        host: &str,
        auth: &dyn Fn(&str) -> Option<AgentId>,
        max_body: usize,
    ) -> Result<Admitted, Refusal> {
        let event = self.event.ok_or(NOT_FOUND)?;
        if !self.post {
            return Err(refuse(405, "method"));
        }
        let h = &self.headers;
        if h.host.as_deref() != Some(host) {
            return Err(refuse(403, "host"));
        }
        if h.origin {
            return Err(refuse(403, "origin"));
        }
        if h.sec_fetch {
            return Err(refuse(403, "sec-fetch"));
        }
        let agent = h
            .token
            .as_deref()
            .and_then(auth)
            .ok_or(refuse(403, "token"))?;
        if !is_json(h.content_type.as_deref()) {
            return Err(refuse(415, "content-type"));
        }
        let length = content_length(h.content_length.as_deref())?;
        if h.transfer_encoding.is_some() {
            return Err(refuse(400, "transfer-encoding"));
        }
        if length > max_body {
            return Err(refuse(413, "too-large"));
        }
        Ok(Admitted {
            event,
            agent,
            length,
        })
    }
}

/// The media type before any parameter is `application/json`, in any case.
fn is_json(content_type: Option<&str>) -> bool {
    content_type
        .and_then(|value| value.split(';').next())
        .is_some_and(|media| trim_ows(media).eq_ignore_ascii_case("application/json"))
}

/// The length the head promises: ASCII digits and nothing else.
fn content_length(value: Option<&str>) -> Result<usize, Refusal> {
    let value = value.ok_or(refuse(411, "length"))?;
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(refuse(400, "length"));
    }
    value.parse().map_err(|_| refuse(400, "length"))
}

/// Reads the body that was promised: a JSON object whose `hook_event_name` is the event of the
/// path.
///
/// # Errors
///
/// 400 `body` for bytes that are not one JSON object, 400 `event-mismatch` for another event name.
pub(super) fn parse_body(event: HookEventName, body: &[u8]) -> Result<ClaudeHook, Refusal> {
    parse_hook(event.as_str(), body).map_err(|why| match why {
        HookParseError::TooLarge => refuse(413, "too-large"),
        HookParseError::UnknownEvent => NOT_FOUND,
        HookParseError::NotJson | HookParseError::NotObject => refuse(400, "body"),
        HookParseError::EventMismatch => refuse(400, "event-mismatch"),
    })
}

/// The refusal as it goes on the wire: the status line, `Connection: close`, no body.
pub(super) fn refusal_response(refusal: Refusal) -> String {
    let phrase = match refusal.status {
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let allow = if refusal.status == 405 {
        "Allow: POST\r\n"
    } else {
        ""
    };
    format!(
        "HTTP/1.1 {} {phrase}\r\n{allow}Content-Length: 0\r\nConnection: close\r\n\r\n",
        refusal.status
    )
}
