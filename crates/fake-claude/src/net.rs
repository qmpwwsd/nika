//! One HTTP/1.1 request by hand over `std::net::TcpStream`: a JSON POST to a loopback IP address
//! (a name is never looked up), `Content-Length`, `Connection: close`, and the body of a 2xx
//! reply. Nothing else of HTTP is needed to play claude's http hooks, and no HTTP client crate may
//! enter the lock (S21).

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::time::Duration;

/// One POST to make.
pub(crate) struct Post<'a> {
    /// `http://<loopback IP address>[:port]/<path>`; any other URL is refused, a name included.
    pub(crate) url: &'a str,
    /// Extra headers, already expanded.
    pub(crate) headers: &'a [(String, String)],
    /// The JSON text.
    pub(crate) body: &'a str,
    /// How long to connect, and how long to wait for each part of the reply.
    pub(crate) timeout: Duration,
}

/// Sends the request and returns the body of a 2xx reply: `None` for a URL that is not an
/// `http://` one with a loopback IP address, a header that could split the request, a refused connection, a timeout, a reply
/// that is not 2xx, chunked or not UTF-8.
pub(crate) fn post(request: &Post<'_>) -> Option<String> {
    let target = Target::parse(request.url)?;
    let head = request_head(&target, request)?;
    let mut stream = connect(&target, request.timeout)?;
    stream.set_read_timeout(Some(request.timeout)).ok()?;
    stream.set_write_timeout(Some(request.timeout)).ok()?;
    stream.write_all(head.as_bytes()).ok()?;
    stream.write_all(request.body.as_bytes()).ok()?;
    body_of_2xx(&read_reply(&mut stream)?)
}

/// The most of a reply that is read.
const MAX_REPLY: usize = 1 << 20;

/// Headers that the request sets itself and that a handler may not change.
const OWN_HEADERS: [&str; 5] = [
    "host",
    "content-length",
    "content-type",
    "connection",
    "transfer-encoding",
];

/// Where a request goes.
struct Target {
    host: String,
    port: u16,
    /// As the URL wrote it, for the `Host` header.
    authority: String,
    path: String,
}

impl Target {
    /// Reads `http://<host>[:<port>][/<path>]`; `None` for any other URL.
    fn parse(url: &str) -> Option<Self> {
        let rest = url.strip_prefix("http://")?;
        let (authority, path) = match rest.split_once('/') {
            Some((authority, path)) => (authority, format!("/{path}")),
            None => (rest, "/".to_owned()),
        };
        // A space or a control character in the path would split the request line.
        if !path.bytes().all(|b| b.is_ascii_graphic()) {
            return None;
        }
        let (host, port) = split_authority(authority)?;
        Some(Self {
            host: host.to_owned(),
            port,
            authority: authority.to_owned(),
            path,
        })
    }
}

/// The host and the port (80 when there is none) of `host`, `host:port` or `[v6]:port`.
fn split_authority(authority: &str) -> Option<(&str, u16)> {
    if let Some(inner) = authority.strip_prefix('[') {
        let (host, after) = inner.split_once(']')?;
        let port = if after.is_empty() {
            80
        } else {
            after.strip_prefix(':')?.parse().ok()?
        };
        return Some((host, port));
    }
    match authority.split_once(':') {
        Some((host, port)) => Some((host, port.parse().ok()?)),
        None => Some((authority, 80)),
    }
}

/// The address of the target: only a loopback IP address written out (`127.0.0.1`, `[::1]`) has
/// one. A name is never looked up, `localhost` included, so a hook can neither make the program
/// ask a resolver nor reach another machine.
fn loopback_addr(target: &Target) -> Option<SocketAddr> {
    let ip = target.host.parse::<IpAddr>().ok()?;
    ip.is_loopback().then(|| SocketAddr::new(ip, target.port))
}

/// A connection to the target's loopback address.
fn connect(target: &Target, timeout: Duration) -> Option<TcpStream> {
    TcpStream::connect_timeout(&loopback_addr(target)?, timeout).ok()
}

/// The request line and headers, with the blank line. `None` for a header that is not a plain
/// name and value, or that one of the request's own would clash with.
fn request_head(target: &Target, request: &Post<'_>) -> Option<String> {
    let mut head = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n",
        target.path,
        target.authority,
        request.body.len()
    );
    for (name, value) in request.headers {
        let plain_name =
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        let plain_value = !value.bytes().any(|b| b.is_ascii_control() && b != b'\t');
        let own = OWN_HEADERS.iter().any(|own| name.eq_ignore_ascii_case(own));
        if !plain_name || !plain_value || own {
            return None;
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    Some(head)
}

/// What the head of a reply says.
struct Head {
    status: u16,
    length: Option<usize>,
    chunked: bool,
    /// Where the body starts in the bytes read.
    body_at: usize,
}

/// How much of a reply has been read.
enum Parsed {
    /// The head is not complete yet.
    Incomplete,
    /// The head is complete and is not an HTTP/1 one.
    Invalid,
    Head(Head),
}

fn parse_head(raw: &[u8]) -> Parsed {
    let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Parsed::Incomplete;
    };
    let Some(Ok(head)) = raw.get(..end).map(std::str::from_utf8) else {
        return Parsed::Invalid;
    };
    let mut lines = head.split("\r\n");
    let status = lines.next().and_then(|line| {
        let mut words = line.split(' ');
        words.next()?.starts_with("HTTP/1.").then_some(())?;
        words.next()?.parse::<u16>().ok()
    });
    let Some(status) = status else {
        return Parsed::Invalid;
    };
    let (mut length, mut chunked) = (None, false);
    for (name, value) in lines.filter_map(|line| line.split_once(':')) {
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().ok();
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = true;
        }
    }
    Parsed::Head(Head {
        status,
        length,
        chunked,
        body_at: end + 4,
    })
}

/// Whether what was read is all that the request needs: the head says the reply is not a usable
/// one, or the body is as long as `Content-Length` says. A body with no length ends at the close.
fn complete(raw: &[u8]) -> bool {
    match parse_head(raw) {
        Parsed::Incomplete => false,
        Parsed::Invalid => true,
        Parsed::Head(head) => {
            let unusable = head.chunked || !(200..300).contains(&head.status);
            unusable || head.length.is_some_and(|n| raw.len() >= head.body_at + n)
        }
    }
}

/// Reads until the reply is complete or the server closes. A read that times out, or a reply
/// past [`MAX_REPLY`], is `None`.
fn read_reply(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return Some(raw);
        }
        raw.extend_from_slice(chunk.get(..n)?);
        if raw.len() > MAX_REPLY {
            return None;
        }
        if complete(&raw) {
            return Some(raw);
        }
    }
}

/// The body of a 2xx reply that is not chunked and is as long as it says, as text.
fn body_of_2xx(raw: &[u8]) -> Option<String> {
    let Parsed::Head(head) = parse_head(raw) else {
        return None;
    };
    if head.chunked || !(200..300).contains(&head.status) {
        return None;
    }
    let body = raw.get(head.body_at..)?;
    let body = head.length.map_or(Some(body), |n| body.get(..n))?;
    String::from_utf8(body.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::{MAX_REPLY, Post, Target, loopback_addr, post};
    use crate::testing::{read_request, serve};

    const SECOND: Duration = Duration::from_secs(1);

    fn url(port: u16) -> String {
        format!("http://127.0.0.1:{port}/hook/Stop")
    }

    fn send(url: &str, headers: &[(String, String)], timeout: Duration) -> Option<String> {
        post(&Post {
            url,
            headers,
            body: "{\"a\":1}",
            timeout,
        })
    }

    #[test]
    fn pos_one_request_with_headers_length_and_close() {
        let reply = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        let (port, server) = serve(reply, Duration::ZERO, true);
        let headers = [("X-Nika-Hook".to_owned(), "tok-1".to_owned())];
        assert_eq!(
            send(&url(port), &headers, 5 * SECOND).as_deref(),
            Some("{}")
        );
        let request = server.join().unwrap();
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        let lines: Vec<&str> = head.lines().collect();
        assert_eq!(lines[0], "POST /hook/Stop HTTP/1.1");
        for want in [
            format!("Host: 127.0.0.1:{port}"),
            "Content-Type: application/json".to_owned(),
            "Content-Length: 7".to_owned(),
            "Connection: close".to_owned(),
            "X-Nika-Hook: tok-1".to_owned(),
        ] {
            assert!(lines.contains(&want.as_str()), "{want} in {lines:?}");
        }
        assert_eq!(body, "{\"a\":1}");
    }

    #[test]
    fn pos_the_reply_is_complete_at_content_length_without_waiting_for_the_close() {
        let reply = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd";
        let (port, server) = serve(reply, Duration::ZERO, true);
        let began = Instant::now();
        assert_eq!(send(&url(port), &[], 10 * SECOND).as_deref(), Some("abcd"));
        assert!(began.elapsed() < 5 * SECOND);
        server.join().unwrap();
    }

    #[test]
    fn pos_a_reply_that_waits_is_read_within_the_timeout() {
        // A held PermissionRequest: the host answers when it is ready.
        let reply = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        let (port, server) = serve(reply, Duration::from_millis(300), true);
        assert_eq!(send(&url(port), &[], 10 * SECOND).as_deref(), Some("{}"));
        server.join().unwrap();
    }

    #[test]
    fn pos_a_reply_without_length_ends_at_the_close() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\n\r\n{\"ok\":true}")
                .unwrap();
        });
        assert_eq!(
            send(&url(port), &[], 5 * SECOND).as_deref(),
            Some("{\"ok\":true}")
        );
        server.join().unwrap();
    }

    #[test]
    fn neg_a_reply_that_is_not_2xx_is_a_failure() {
        for status in ["403 Forbidden", "404 Not Found", "500 Oops", "302 Found"] {
            let reply = format!("HTTP/1.1 {status}\r\nContent-Length: 2\r\n\r\n{{}}");
            let (port, server) = serve(&reply, Duration::ZERO, true);
            assert_eq!(send(&url(port), &[], 5 * SECOND), None, "{status}");
            server.join().unwrap();
        }
    }

    #[test]
    fn neg_garbage_chunked_or_binary_replies_are_failures() {
        let replies = [
            "not http at all",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n",
            "HTTP/2 200\r\n\r\n{}",
            "HTTP/1.1 abc OK\r\n\r\n{}",
        ];
        for reply in replies {
            // The server closes at once: a reply with no complete head ends at the close.
            let (port, server) = serve(reply, Duration::ZERO, false);
            assert_eq!(send(&url(port), &[], 5 * SECOND), None, "{reply}");
            server.join().unwrap();
        }
    }

    #[test]
    fn neg_a_refused_connection_is_a_failure() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        // The listener is gone: nothing answers on the port.
        assert_eq!(send(&url(port), &[], 5 * SECOND), None);
    }

    #[test]
    fn neg_a_silent_server_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream);
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest);
        });
        let began = Instant::now();
        assert_eq!(send(&url(port), &[], Duration::from_millis(200)), None);
        assert!(began.elapsed() < 5 * SECOND);
        server.join().unwrap();
    }

    #[test]
    fn neg_only_loopback_http_urls_are_used() {
        for url in [
            "https://127.0.0.1:1/x",
            "http://192.0.2.1:1/x",
            "http://example.test/x",
            "http://127.0.0.1:1@192.0.2.1/x",
            "http://user@127.0.0.1:1/x",
            "http://:1/x",
            "http://127.0.0.1:99999/x",
            "http://127.0.0.1:1/a b",
            "http://127.0.0.1:1/a\r\nX: y",
            "127.0.0.1:1/x",
            "",
        ] {
            assert_eq!(send(url, &[], SECOND), None, "{url}");
        }
    }

    #[test]
    fn neg_a_name_is_never_looked_up_localhost_included() {
        // Something listens where `localhost` would lead; a lookup would connect to it.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let began = Instant::now();
        assert_eq!(
            send(&format!("http://localhost:{port}/x"), &[], SECOND),
            None
        );
        // It was refused at once, not after a connection that got no answer.
        assert!(began.elapsed() < SECOND);
        let accepted = listener.accept();
        assert_eq!(
            accepted.err().map(|e| e.kind()),
            Some(std::io::ErrorKind::WouldBlock)
        );
    }

    /// The address that a URL leads to, with no lookup and no connection.
    fn address_of(url: &str) -> Option<std::net::SocketAddr> {
        Target::parse(url).and_then(|target| loopback_addr(&target))
    }

    #[test]
    fn pos_only_a_loopback_ip_literal_has_an_address() {
        assert_eq!(
            address_of("http://127.0.0.1:7/x"),
            Some("127.0.0.1:7".parse().unwrap())
        );
        assert_eq!(
            address_of("http://127.0.0.2/x"),
            Some("127.0.0.2:80".parse().unwrap())
        );
        assert_eq!(
            address_of("http://[::1]:7/x"),
            Some("[::1]:7".parse().unwrap())
        );
    }

    #[test]
    fn neg_a_name_or_a_non_loopback_address_has_no_address() {
        for url in [
            "http://localhost:7/x",
            "http://LOCALHOST:7/x",
            "http://localhost.:7/x",
            "http://example.test:7/x",
            "http://192.0.2.1:7/x",
            "http://0.0.0.0:7/x",
            "http://[::]:7/x",
            "http://[::ffff:127.0.0.1]:7/x",
            "http://2130706433:7/x",
            "http://127.1:7/x",
            "http://:7/x",
        ] {
            assert_eq!(address_of(url), None, "{url}");
        }
    }

    /// A server that answers with `reply` and does not mind that the client stops reading.
    fn serve_whole(reply: Vec<u8>) -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream);
            let _ = stream.write_all(&reply);
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest);
        });
        (port, handle)
    }

    /// A 200 reply of `total` bytes in all, head and body, with a body of `x`. The head names a
    /// 7-digit length, which holds for every total the tests use.
    fn reply_of_len(total: usize) -> Vec<u8> {
        let head_len = "HTTP/1.1 200 OK\r\nContent-Length: \r\n\r\n".len() + 7;
        let body = total - head_len;
        let mut reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {body}\r\n\r\n").into_bytes();
        reply.resize(total, b'x');
        reply
    }

    #[test]
    fn pos_a_reply_of_exactly_the_cap_is_read() {
        let reply = reply_of_len(MAX_REPLY);
        assert_eq!(reply.len(), MAX_REPLY);
        let (port, server) = serve_whole(reply);
        let got = send(&url(port), &[], 10 * SECOND).map(|text| text.len());
        assert!(got.is_some_and(|len| len > MAX_REPLY - 100), "{got:?}");
        server.join().unwrap();
    }

    #[test]
    fn neg_a_reply_over_the_cap_is_a_failure() {
        let (port, server) = serve_whole(reply_of_len(MAX_REPLY + 1));
        assert_eq!(send(&url(port), &[], 10 * SECOND), None);
        server.join().unwrap();
        // A far larger reply is a failure too, and the client does not read all of it.
        let (port, server) = serve_whole(reply_of_len(4 * MAX_REPLY));
        assert_eq!(send(&url(port), &[], 10 * SECOND), None);
        server.join().unwrap();
    }

    #[test]
    fn neg_a_header_that_could_split_or_replace_the_request_is_refused() {
        let reply = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        let (port, server) = serve(reply, Duration::ZERO, true);
        let bad = [
            ("X-A", "v\r\nX-B: w"),
            ("X-A", "v\nw"),
            ("X-A", "v\0"),
            ("X-A\r\nX-B", "v"),
            ("X A", "v"),
            ("", "v"),
            ("Host", "elsewhere"),
            ("content-length", "0"),
            ("Connection", "keep-alive"),
            ("Transfer-Encoding", "chunked"),
            ("Content-Type", "text/plain"),
        ];
        for (name, value) in bad {
            let headers = [(name.to_owned(), value.to_owned())];
            assert_eq!(
                send(&url(port), &headers, SECOND),
                None,
                "{name:?}: {value:?}"
            );
        }
        // None of them reached the server; this one does, so the thread ends.
        assert!(send(&url(port), &[], 5 * SECOND).is_some());
        server.join().unwrap();
    }
}
