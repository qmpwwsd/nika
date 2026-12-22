//! A raw TCP client for the tests of the listener and of the host that wires it. Built for tests
//! only. It sends the bytes it is given, so a test can send what no http library would.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

/// One connection to the listener.
pub(crate) struct Client {
    stream: TcpStream,
}

/// What a client read back: the bytes, and whether the server closed the connection.
#[derive(Debug)]
pub(crate) struct Reply {
    /// Everything the server wrote.
    pub(crate) bytes: Vec<u8>,
    /// The server closed its end (the read ended with end of file, not with the time limit).
    pub(crate) closed: bool,
}

impl Client {
    /// Connects to `127.0.0.1:port`.
    pub(crate) fn connect(port: u16) -> Self {
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        Self { stream }
    }

    /// Connects to `127.0.0.1:port`, or gives `None` when nothing listens there.
    pub(crate) fn try_connect(port: u16) -> Option<Self> {
        let stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
        Some(Self { stream })
    }

    /// Writes `bytes`. A server that has closed already is not an error here: the test reads what
    /// the server did.
    pub(crate) fn send(&mut self, bytes: &[u8]) {
        let _ = self.stream.write_all(bytes);
    }

    /// Closes the sending half, so the server reads end of file after what was sent.
    pub(crate) fn finish_sending(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Write);
    }

    /// Reads until the server closes or `limit` has passed.
    pub(crate) fn read_reply(&mut self, limit: Duration) -> Reply {
        let deadline = Instant::now() + limit;
        let mut bytes = Vec::new();
        let mut chunk = [0_u8; 4096];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || self.stream.set_read_timeout(Some(left)).is_err() {
                return Reply {
                    bytes,
                    closed: false,
                };
            }
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    return Reply {
                        bytes,
                        closed: true,
                    };
                }
                Ok(n) => bytes.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Reply {
                        bytes,
                        closed: false,
                    };
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                // A reset is a close too: the server went away.
                Err(_) => {
                    return Reply {
                        bytes,
                        closed: true,
                    };
                }
            }
        }
    }

    /// Sends `request` and reads the whole answer, with five seconds as the most it waits.
    pub(crate) fn exchange(port: u16, request: &Request) -> Reply {
        let mut client = Self::connect(port);
        client.send(&request.bytes());
        client.read_reply(Duration::from_secs(5))
    }
}

impl Reply {
    /// The status of the answer, `None` when there is none.
    pub(crate) fn status(&self) -> Option<u16> {
        let line = self.head().lines().next()?.to_owned();
        let mut parts = line.split(' ');
        match (parts.next(), parts.next()) {
            (Some("HTTP/1.1"), Some(code)) => code.parse().ok(),
            _ => None,
        }
    }

    /// The status line and the headers, as text.
    pub(crate) fn head(&self) -> String {
        let end = self
            .bytes
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .unwrap_or(self.bytes.len());
        String::from_utf8_lossy(&self.bytes[..end]).into_owned()
    }

    /// The bytes after the headers.
    pub(crate) fn body(&self) -> &[u8] {
        match self.bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            Some(at) => &self.bytes[at + 4..],
            None => &[],
        }
    }

    /// The value of the header `name`, whatever the case of its name.
    pub(crate) fn header(&self, name: &str) -> Option<String> {
        self.head().lines().skip(1).find_map(|line| {
            let (found, value) = line.split_once(':')?;
            found
                .eq_ignore_ascii_case(name)
                .then(|| value.trim().to_owned())
        })
    }
}

/// A request, built from the parts the listener checks. [`Request::hook`] is one it accepts; a test
/// changes the part it is about.
#[derive(Debug, Clone)]
pub(crate) struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    /// A hook of `event` that the listener on `port` accepts for the agent that holds `token`.
    pub(crate) fn hook(port: u16, event: &str, token: &str) -> Self {
        let body = format!("{{\"hook_event_name\":\"{event}\"}}").into_bytes();
        Self {
            method: "POST".to_owned(),
            target: format!("/hook/{event}"),
            headers: vec![
                ("Host".to_owned(), format!("127.0.0.1:{port}")),
                ("Content-Type".to_owned(), "application/json".to_owned()),
                ("X-Nika-Hook".to_owned(), token.to_owned()),
                ("Content-Length".to_owned(), body.len().to_string()),
            ],
            body,
        }
    }

    /// The same request with another method.
    pub(crate) fn method(mut self, method: &str) -> Self {
        method.clone_into(&mut self.method);
        self
    }

    /// The same request with another request target.
    pub(crate) fn target(mut self, target: &str) -> Self {
        target.clone_into(&mut self.target);
        self
    }

    /// Adds a header, even when one of that name is there already.
    pub(crate) fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Gives the header `name` this value: replaces the one that is there, or adds it.
    pub(crate) fn set(mut self, name: &str, value: &str) -> Self {
        match self
            .headers
            .iter_mut()
            .find(|(have, _)| have.eq_ignore_ascii_case(name))
        {
            Some(header) => value.clone_into(&mut header.1),
            None => self.headers.push((name.to_owned(), value.to_owned())),
        }
        self
    }

    /// Takes the header `name` away.
    pub(crate) fn without(mut self, name: &str) -> Self {
        self.headers
            .retain(|(have, _)| !have.eq_ignore_ascii_case(name));
        self
    }

    /// The same request with this body, and the `Content-Length` of it.
    pub(crate) fn body(mut self, body: &[u8]) -> Self {
        self.body = body.to_vec();
        self.set("Content-Length", &body.len().to_string())
    }

    /// The request as it goes on the wire.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut out = format!("{} {} HTTP/1.1\r\n", self.method, self.target).into_bytes();
        for (name, value) in &self.headers {
            out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        }
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(&self.body);
        out
    }
}
