//! The pump of `nika attach`: the console's input to the host, the host's bytes to the
//! terminal, over any pair of streams.
//!
//! Three threads work beside the caller's, and none of them can hold up `Ctrl-]`: the input
//! reader never writes to the connection, and nothing waits for the other two. The caller
//! writes the terminal, puts it back with [`restore`] on every way out, and returns; a thread
//! that still waits in a read or a write ends with the process.
//!
//! No byte of the input or the output is logged.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::frame::{read_frame, write_frame};
use nika_kernel::stream::{
    Down, END_DETACHED, END_EXITED, END_INPUT_BLOCKED, END_UNAVAILABLE, IN_MAX, Up,
};

use super::alt::AltScreen;

/// The most a detach waits for the host's `end`.
pub(crate) const DETACH_WAIT: Duration = Duration::from_millis(500);

/// How often the terminal's size is read.
const SIZE_EVERY: Duration = Duration::from_millis(250);

/// The most typed bytes that wait for the host.
const UP_MAX: usize = 256 * 1024;

/// The most output bytes that wait for the terminal.
const DOWN_MAX: usize = 1024 * 1024;

/// The key that detaches: `Ctrl-]`.
const DETACH_KEY: u8 = 0x1D;

/// What puts the user's terminal back, whatever the agent's program switched on: the scroll
/// region, the charsets, the colours, the cursor, the key, mouse and paste modes and the main
/// screen. The user's scrollback stays. This is the text for a terminal on the alternate screen;
/// [`restore`] makes the one for the main screen from it.
pub(crate) const RESTORE: &str = "\x1b[r\x1b(B\x1b)B\x1b[0m\x1b[0 q\x1b[?1l\x1b>\x1b[?1000l\
                                  \x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1005l\x1b[?1006l\
                                  \x1b[?2004l\x1b[?2026l\x1b[?25h\x1b[?1049l";

/// The reset of the scroll region, the first part of [`RESTORE`].
const SCROLL_RESET: &str = "\x1b[r";

/// The leave of the alternate screen, the last part of [`RESTORE`].
const LEAVE_ALT: &str = "\x1b[?1049l";

/// The restore for a terminal on the alternate screen, or else on the main one.
///
/// On the main screen the cursor stays where the program left it, or the closing line would be
/// written over its lines. So nothing is left there (tmux and xterm move the cursor to the saved
/// place for a leave), and the cursor is saved around the reset of the scroll region, which moves
/// it to the top left. The colours and charsets that come back with it are reset by what follows.
fn restore(alternate: bool) -> String {
    let main = RESTORE
        .strip_prefix(SCROLL_RESET)
        .and_then(|rest| rest.strip_suffix(LEAVE_ALT));
    match main {
        Some(rest) if !alternate => format!("\x1b7{SCROLL_RESET}\x1b8{rest}"),
        _ => RESTORE.to_owned(),
    }
}

/// The user's side: what is typed, where the output goes and how large the terminal is.
pub(crate) struct Ends<I, O> {
    pub(crate) input: I,
    pub(crate) output: O,
    /// The first answer is the size the host was asked for; a change from it is sent.
    pub(crate) size: Box<dyn FnMut() -> Option<(u16, u16)> + Send>,
}

/// Why an attach ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Finish {
    /// The user left.
    Detached,
    /// The agent's program ended.
    Exited,
    /// The host can no longer show the screen.
    Unavailable,
    /// The agent does not read what is typed.
    InputBlocked,
    /// The connection is gone, or says what it must not.
    Lost,
}

/// The bytes before the first `Ctrl-]`, and whether there is one.
pub(crate) fn split_detach(bytes: &[u8]) -> (&[u8], bool) {
    match bytes.iter().position(|&byte| byte == DETACH_KEY) {
        Some(at) => (&bytes[..at], true),
        None => (bytes, false),
    }
}

/// The size to ask for: the terminal's within the host's bounds, or 120 x 40 when there is none.
pub(crate) fn clamp(size: Option<(u16, u16)>) -> (u16, u16) {
    let (cols, rows) = size.unwrap_or((120, 40));
    (cols.clamp(40, 400), rows.clamp(10, 200))
}

#[derive(Default)]
struct State {
    /// Typed and not yet sent.
    typed: VecDeque<u8>,
    /// `Ctrl-]`, or the input's end.
    detach: bool,
    /// More was typed than may wait.
    blocked: bool,
    /// Received and not yet written.
    shown: VecDeque<Vec<u8>>,
    /// The bytes in `shown`.
    shown_len: usize,
    /// What the host's side ended with.
    ended: Option<Finish>,
}

/// The state of the threads; every change wakes all of them.
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.lock());
        self.changed.notify_all();
    }

    /// Waits while `busy` says so.
    fn wait_while<'a>(
        &self,
        state: MutexGuard<'a, State>,
        busy: impl FnMut(&mut State) -> bool,
    ) -> MutexGuard<'a, State> {
        self.changed
            .wait_while(state, busy)
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Ends the attach when its thread unwinds: a panic there must not leave the terminal raw.
struct OnUnwind<'a>(&'a Shared, fn(&mut State));

impl Drop for OnUnwind<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.change(self.1);
        }
    }
}

/// The terminal's output; it is put back when this is dropped, a panic included.
struct Restoring<O: Write> {
    out: O,
    /// Read from what was written only: output that a detach drops never switched anything.
    alt: AltScreen,
}

impl<O: Write> Write for Restoring<O> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.out.write(buf)?;
        self.alt.read(buf.get(..written).unwrap_or(buf));
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

impl<O: Write> Drop for Restoring<O> {
    fn drop(&mut self) {
        let restore = restore(self.alt.entered());
        // A terminal that cannot be written cannot be put back.
        let _ = self.out.write_all(restore.as_bytes());
        let _ = self.out.flush();
    }
}

/// Runs the attach until one side ends it. `up` and `down` are the two directions of one
/// connection; no read or write of it may have a time limit.
pub(crate) fn run<I, O>(
    up: impl Write + Send + 'static,
    down: impl Read + Send + 'static,
    ends: Ends<I, O>,
) -> Finish
where
    I: Read + Send + 'static,
    O: Write,
{
    let Ends {
        input,
        output,
        size,
    } = ends;
    let shared = Arc::new(Shared::default());
    let mut output = Restoring {
        out: output,
        alt: AltScreen::default(),
    };
    let (typing, sending, receiving) = (
        Arc::clone(&shared),
        Arc::clone(&shared),
        Arc::clone(&shared),
    );
    thread::spawn(move || {
        let _end = OnUnwind(&typing, |state| state.detach = true);
        read_input(&typing, input);
    });
    thread::spawn(move || send_up(&sending, up, size));
    thread::spawn(move || {
        let _end = OnUnwind(&receiving, |state| state.ended = Some(Finish::Lost));
        read_down(&receiving, down);
    });
    write_output(&shared, &mut output)
}

/// Queues what is typed, until the detach key, the input's end or a queue that is full.
fn read_input(shared: &Shared, mut input: impl Read) {
    let mut buf = vec![0; 2 * IN_MAX];
    loop {
        let read = match input.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let (before, detach) = split_detach(&buf[..read]);
        let mut state = shared.lock();
        if state.typed.len() + before.len() > UP_MAX {
            state.blocked = true;
        } else {
            state.typed.extend(before);
            state.detach = detach;
        }
        let done = state.blocked || state.detach;
        drop(state);
        shared.changed.notify_all();
        if done {
            return;
        }
    }
    shared.change(|state| state.detach = true);
}

/// Sends the typed bytes, each change of the size and at last `detach`. A connection that takes
/// nothing more ends this quietly: the reading side says that it is gone.
fn send_up(
    shared: &Shared,
    mut up: impl Write,
    mut size: Box<dyn FnMut() -> Option<(u16, u16)> + Send>,
) {
    let mut sent = clamp(size());
    let mut look = Instant::now() + SIZE_EVERY;
    loop {
        let (data, detach) = next_typed(shared, look);
        if !data.is_empty() && !send(&mut up, &Up::In { data }) {
            return;
        }
        if detach {
            send(&mut up, &Up::Detach);
            return;
        }
        if Instant::now() >= look {
            look = Instant::now() + SIZE_EVERY;
            // A terminal that gives no size now keeps the one that was sent.
            if let Some(now) = size().map(|now| clamp(Some(now)))
                && now != sent
            {
                sent = now;
                let (cols, rows) = now;
                if !send(&mut up, &Up::Size { cols, rows }) {
                    return;
                }
            }
        }
    }
}

/// Waits until `until` at the latest for something to send: the next bytes of one frame, and
/// whether `detach` is all that is left after them.
fn next_typed(shared: &Shared, until: Instant) -> (Vec<u8>, bool) {
    let wait = until.saturating_duration_since(Instant::now());
    let (mut state, _) = shared
        .changed
        .wait_timeout_while(shared.lock(), wait, |state| {
            state.typed.is_empty() && !state.detach
        })
        .unwrap_or_else(PoisonError::into_inner);
    let take = state.typed.len().min(IN_MAX);
    let data = state.typed.drain(..take).collect();
    (data, state.detach && state.typed.is_empty())
}

/// Writes one frame; false when the connection takes no more.
fn send(up: &mut impl Write, frame: &Up) -> bool {
    serde_json::to_vec(frame).is_ok_and(|body| write_frame(up, &body).is_ok())
}

/// Queues the host's output until it says how the stream ends, or stops making sense.
fn read_down(shared: &Shared, mut down: impl Read) {
    let finish = loop {
        let Ok(frame) = read_frame(&mut down) else {
            break Finish::Lost;
        };
        match serde_json::from_slice(&frame) {
            // The `out` frames that follow draw it.
            Ok(Down::Repaint { .. }) => {}
            Ok(Down::Out { data }) => queue(shared, data),
            Ok(Down::End { reason }) => break finish_of(&reason),
            Err(_) => break Finish::Lost,
        }
    };
    shared.change(|state| state.ended = Some(finish));
}

/// Waits for room and queues `data`. After a detach the output is dropped, so that the `end`
/// frame behind it is read.
fn queue(shared: &Shared, data: Vec<u8>) {
    let len = data.len();
    let mut state = shared.wait_while(shared.lock(), |state| {
        !state.detach && !state.blocked && state.shown_len > 0 && state.shown_len + len > DOWN_MAX
    });
    if !state.detach && !state.blocked {
        state.shown_len += len;
        state.shown.push_back(data);
    }
    drop(state);
    shared.changed.notify_all();
}

fn finish_of(reason: &str) -> Finish {
    match reason {
        END_EXITED => Finish::Exited,
        END_UNAVAILABLE => Finish::Unavailable,
        END_INPUT_BLOCKED => Finish::InputBlocked,
        END_DETACHED => Finish::Detached,
        _ => Finish::Lost,
    }
}

/// Writes the output until the attach ends. A detach goes before the output that is left; the
/// host's `end` goes after it.
fn write_output(shared: &Shared, output: &mut impl Write) -> Finish {
    loop {
        let mut state = shared.wait_while(shared.lock(), |state| {
            !state.detach && !state.blocked && state.shown.is_empty() && state.ended.is_none()
        });
        if state.detach {
            return leave(shared, state);
        }
        if state.blocked {
            return Finish::InputBlocked;
        }
        let Some(chunk) = state.shown.pop_front() else {
            return state.ended.unwrap_or(Finish::Lost);
        };
        state.shown_len -= chunk.len();
        drop(state);
        shared.changed.notify_all();
        if output
            .write_all(&chunk)
            .and_then(|()| output.flush())
            .is_err()
        {
            // The terminal is gone, as when the input ends.
            return Finish::Detached;
        }
    }
}

/// Drops the output that is left and gives the host [`DETACH_WAIT`] to say `end`.
fn leave(shared: &Shared, mut state: MutexGuard<'_, State>) -> Finish {
    state.shown.clear();
    state.shown_len = 0;
    shared.changed.notify_all();
    // Whether `end` came or not, the user has left.
    drop(
        shared
            .changed
            .wait_timeout_while(state, DETACH_WAIT, |state| state.ended.is_none()),
    );
    Finish::Detached
}
