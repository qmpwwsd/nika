//! `session.view` on the wire: what a view shows, what it takes from its client and how it ends.

use std::fs;
use std::io::Write;
use std::time::Instant;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::frame::{FrameError, read_frame, write_frame};
use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use nika_kernel::stream::{Down, END_EXITED, Up};
#[cfg(unix)]
use nika_platform::channel::Conn;
use nika_screen::Term;
use nika_screen::screen::Size;
use serde_json::{Value, from_slice, json, to_vec};

use super::{Agents, WAIT, shows, type_as_person, wait_for, watch_until};
use crate::compose::index_tests::Wire;
use crate::features::sessions::{CHUNK_MAX, TermSize, View};

/// What `session.view` and `session.resize` take.
pub(super) fn sized(id: &AgentId, cols: u16, rows: u16) -> Value {
    json!({"agent": id.as_str(), "cols": cols, "rows": rows})
}

/// A connection that is a view of an agent.
pub(super) struct Client {
    wire: Wire,
    /// The bytes of every `out` frame read so far.
    pub(super) bytes: Vec<u8>,
}

impl Client {
    /// Opens a view of `id`; the answer's error when it is refused.
    pub(super) fn open(
        agents: &Agents,
        id: &AgentId,
        cols: u16,
        rows: u16,
    ) -> Result<Self, ErrorBody> {
        let wire = agents.host().app();
        Self::over(wire, OpName::SessionView, sized(id, cols, rows))
    }

    /// Takes `wire` over with the stream op `op`; the answer's error when it is refused.
    pub(super) fn over(mut wire: Wire, op: OpName, args: Value) -> Result<Self, ErrorBody> {
        let data = wire.answer(op, args)?;
        assert_eq!(data, json!({}));
        // Set now for every read: macOS refuses it once the host has closed the connection. A
        // view that has already ended keeps the limit of the answer's read.
        let _ = wire.conn.set_read_timeout(Some(WAIT));
        Ok(Self {
            wire,
            bytes: Vec::new(),
        })
    }

    /// The next frame, or why none came within [`WAIT`].
    pub(super) fn read(&mut self) -> Result<Down, FrameError> {
        let bytes = read_frame(&mut self.wire.conn)?;
        Ok(from_slice(&bytes).expect("a stream frame"))
    }

    /// The writing side on its own, for a thread that sends while this one reads.
    #[cfg(unix)]
    pub(super) fn input(&self) -> Conn {
        self.wire.conn.try_clone().unwrap()
    }

    pub(super) fn send(&mut self, up: &Up) {
        self.send_raw(&to_vec(up).unwrap());
    }

    fn send_raw(&mut self, body: &[u8]) {
        write_frame(&mut self.wire.conn, body).unwrap();
    }

    /// Draws the frames into `term` until `done` holds, the `end` frame comes or [`WAIT`]
    /// passes. Gives the reason of the `end` frame, if one came.
    pub(super) fn draw_until(
        &mut self,
        term: &mut Term,
        done: impl Fn(&Term) -> bool,
    ) -> Option<String> {
        let deadline = Instant::now() + WAIT;
        while !done(term) {
            assert!(
                Instant::now() < deadline,
                "rows: {:?}",
                term.screen().texts()
            );
            match self.read().expect("the view ended with no end frame") {
                Down::Repaint { cols, rows } => term.resize(Size::new(cols, rows).unwrap()),
                Down::Out { data } => {
                    assert!(data.len() <= CHUNK_MAX, "{}", data.len());
                    term.feed(&data);
                    self.bytes.extend_from_slice(&data);
                }
                Down::End { reason } => return Some(reason),
            }
        }
        None
    }

    /// Reads until the next repaint and gives its size.
    pub(super) fn repaint(&mut self) -> (u16, u16) {
        let deadline = Instant::now() + WAIT;
        loop {
            assert!(Instant::now() < deadline, "no repaint");
            if let Down::Repaint { cols, rows } = self.read().expect("the view ended") {
                return (cols, rows);
            }
        }
    }

    /// Reads what is left; whether the host closes the connection within [`WAIT`].
    pub(super) fn is_closed(&mut self) -> bool {
        let started = Instant::now();
        while self.read().is_ok() {
            if started.elapsed() >= WAIT {
                return false;
            }
        }
        // A read that ran into its limit is not a close.
        started.elapsed() < WAIT
    }
}

/// Opens a view and draws it until the agent's input box shows.
pub(super) fn a_drawn_view(agents: &Agents, id: &AgentId) -> (Client, Term) {
    let mut client = Client::open(agents, id, 120, 40).unwrap();
    let mut term = Term::new(Size::DEFAULT);
    let end = client.draw_until(&mut term, |term| shows(term, "accept edits on"));
    assert_eq!(end, None);
    (client, term)
}

#[test]
fn pos_s9_a_view_shows_the_screen_and_no_dropped_sequence() {
    let mut agents = Agents::start_for(2);
    let (id, terminal) = agents.spawn("fake escapes now");

    let (client, term) = a_drawn_view(&agents, &id);

    let text = String::from_utf8_lossy(&client.bytes);
    assert!(
        text.contains("before") && text.contains("after"),
        "{text:?}"
    );
    for dropped in ["[?1003h", "]52", "]1337", "\x1bP", "[21t"] {
        assert!(!text.contains(dropped), "{dropped:?} in {text:?}");
    }
    let host = terminal.watch(View::App, TermSize::DEFAULT).unwrap();
    let mut hosts = Term::new(Size::DEFAULT);
    let want = term.screen();
    let (same, _) = watch_until(&host, &mut hosts, |hosts| hosts.screen() == want);
    assert!(
        same,
        "host: {:?}, view: {:?}",
        hosts.screen().texts(),
        want.texts()
    );
}

#[test]
fn pos_a_view_ends_with_the_agent() {
    let mut agents = Agents::start_for(2);
    let (id, terminal) = agents.spawn("fake tui now");
    let (mut client, mut term) = a_drawn_view(&agents, &id);

    type_as_person(&terminal, b"/exit\r").unwrap();
    let end = client.draw_until(&mut term, |_| false);

    assert_eq!(end.as_deref(), Some(END_EXITED));
    assert!(client.is_closed());
}

#[test]
fn neg_an_in_frame_ends_an_app_view_and_types_nothing() {
    let mut agents = Agents::start_for(2);
    let (id, terminal) = agents.spawn("fake tui now");
    let (mut client, _) = a_drawn_view(&agents, &id);

    client.send(&Up::In {
        data: b"x\r".to_vec(),
    });

    assert!(client.is_closed(), "the view stayed");
    // What the frame held would be on the screen before this marker.
    type_as_person(&terminal, b"marker\r").unwrap();
    let viewer = terminal.watch(View::Attach, TermSize::DEFAULT).unwrap();
    let mut term = Term::new(Size::DEFAULT);
    let (marked, _) = watch_until(&viewer, &mut term, |term| shows(term, "you typed: marker"));
    assert!(marked, "rows: {:?}", term.screen().texts());
    assert!(!shows(&term, "you typed: x"));
}

#[test]
fn neg_a_frame_that_does_not_parse_or_has_a_bad_size_ends_the_view() {
    let mut agents = Agents::start_for(8);
    let (id, terminal) = agents.spawn("fake tui now");
    for body in [
        r#"{"k":"key"}"#,
        r#"{"k":"in","data":"*"}"#,
        r#"{"cols":80,"rows":24}"#,
        r#"{"k":"size","cols":39,"rows":24}"#,
        r#"{"k":"size","cols":80,"rows":201}"#,
        "not json",
    ] {
        let (mut client, _) = a_drawn_view(&agents, &id);

        client.send_raw(body.as_bytes());

        assert!(client.is_closed(), "{body}");
        assert_eq!(terminal.size(), TermSize::DEFAULT, "{body}");
    }
}

#[test]
fn neg_a_detach_frame_ends_the_view() {
    let mut agents = Agents::start_for(2);
    let (id, _) = agents.spawn("fake tui now");
    let (mut client, _) = a_drawn_view(&agents, &id);

    client.send(&Up::Detach);

    assert!(client.is_closed());
}

#[test]
fn neg_a_view_of_an_ended_or_unknown_agent_is_refused() {
    let mut agents = Agents::start_for(4);
    let (id, terminal) = agents.spawn("fake tui now");
    let unknown = AgentId::from_bytes([0x77; 8]);
    let refused = Client::open(&agents, &unknown, 120, 40).err().unwrap();
    assert_eq!(refused.code, ErrorCode::NotFound);

    type_as_person(&terminal, b"/exit\r").unwrap();
    let sessions = &agents.host().sessions;
    assert!(wait_for(WAIT, || sessions.terminal(&id).is_none()));

    let refused = Client::open(&agents, &id, 120, 40).err().unwrap();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert_eq!(refused.reason.as_deref(), Some("ended"));
    let app = agents.app.as_mut().unwrap();
    let refused = app.answer(OpName::SessionResize, sized(&id, 80, 24));
    assert_eq!(refused.unwrap_err().reason.as_deref(), Some("ended"));
    let refused = app.answer(OpName::SessionResize, sized(&unknown, 80, 24));
    assert_eq!(refused.unwrap_err().code, ErrorCode::NotFound);
}

#[test]
fn neg_no_byte_of_a_view_reaches_the_log() {
    let mut agents = Agents::start_for(3);
    let (id, terminal) = agents.spawn("fake tui now");
    let (mut client, mut term) = a_drawn_view(&agents, &id);
    type_as_person(&terminal, b"canary-line-7319\r").unwrap();
    let end = client.draw_until(&mut term, |term| shows(term, "you typed: canary-line-7319"));
    assert_eq!(end, None);
    client.send(&Up::Size { cols: 90, rows: 30 });
    assert_eq!(client.repaint(), (90, 30));
    client.send(&Up::In {
        data: b"canary-in-4481".to_vec(),
    });
    assert!(client.is_closed());
    let (mut client, mut term) = a_drawn_view(&agents, &id);
    type_as_person(&terminal, b"/exit\r").unwrap();
    assert!(client.draw_until(&mut term, |_| false).is_some());
    assert!(client.is_closed());

    let log = fs::read_to_string(agents.host().temp.path().join("s/logs/host.log")).unwrap();
    assert!(log.contains("agent_started"), "{log}");
    let demo = agents.host().temp.path().to_string_lossy().into_owned();
    let socket = agents.socket.path().to_string_lossy().into_owned();
    for hidden in [
        "canary",
        "Y2FuYXJ5",
        "accept edits",
        "you typed",
        demo.as_str(),
        socket.as_str(),
    ] {
        assert!(!log.contains(hidden), "the log holds {hidden:?}");
    }
}

// This proves the last size only: repaints coalesce, so it holds without a pace too. The pace is
// proven by `neg_two_views_that_fight_over_the_size_resize_at_the_pace` and the terminal's
// `tests/pace.rs`.
#[test]
fn neg_a_burst_of_size_frames_ends_at_the_last_size_at_the_pace() {
    let mut agents = Agents::start_for(2);
    let (id, terminal) = agents.spawn("fake tui now");
    let (mut client, _) = a_drawn_view(&agents, &id);
    let mut burst = Vec::new();
    for cols in 80..100 {
        let size = to_vec(&Up::Size { cols, rows: 24 }).unwrap();
        write_frame(&mut burst, &size).unwrap();
    }

    let sent = Instant::now();
    client.wire.conn.write_all(&burst).unwrap();
    // The size of the drawn view.
    let mut last = (120, 40);
    let mut changes = 0_u128;
    while last != (99, 24) {
        let size = client.repaint();
        changes += u128::from(size != last);
        last = size;
    }

    // One change may come at once and one for each 50 ms after it.
    let took = sent.elapsed();
    assert!(
        changes <= took.as_millis() / 50 + 2,
        "{changes} in {took:?}"
    );
    assert_eq!(terminal.size(), TermSize::new(99, 24).unwrap());
    client.send(&Up::Detach);
    assert!(client.is_closed());
}
