//! The output filter: only what the keep-list names comes out of an agent's output (S9).
//!
//! The states are those of `vte` 0.15, so that the filter and a screen behind it agree on where a
//! sequence ends. Two differences, and with both more is dropped, never less. `vte` also ends a DCS
//! at the byte 0x9C, which is a part of many UTF-8 characters; here a DCS goes on to ESC, CAN or
//! SUB. And an escape or CSI sequence over 128 bytes is dropped here, where `vte` has no limit of
//! bytes.

mod rules;
#[cfg(test)]
pub(crate) mod tests;

use std::fmt;

use rules::Kept;

const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const ESC: u8 = 0x1b;
/// The bytes of one escape or CSI sequence, its final byte included.
const SEQUENCE_LIMIT: usize = 128;

/// Who reads the filtered bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// A terminal that attaches.
    Attach,
    /// The app view: no mouse modes.
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    /// A character of more than one byte that is not whole yet.
    Utf8,
    Escape,
    EscapeIntermediate,
    Csi,
    /// A CSI that is dropped whatever its final byte is.
    CsiIgnore,
    Osc,
    /// DCS, APC, PM and SOS.
    OtherString,
}

/// Keeps what the keep-list names and drops everything else.
pub struct Filter {
    profile: Profile,
    state: State,
    /// The bytes of the sequence or character that is not whole yet.
    held: Vec<u8>,
    /// The sequence passed `SEQUENCE_LIMIT`; it is dropped at its final byte.
    overlong: bool,
    frame: bool,
    focus: bool,
}

/// The profile and the state only: the held bytes are the user's and are never printed.
impl fmt::Debug for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Filter")
            .field("profile", &self.profile)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Filter {
    /// A filter in the ground state.
    #[must_use]
    pub fn new(profile: Profile) -> Self {
        Self {
            profile,
            state: State::Ground,
            held: Vec::new(),
            overlong: false,
            frame: false,
            focus: false,
        }
    }

    /// The kept part of `bytes`: whole characters and whole sequences only. A part that is not
    /// whole is held for the next call.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for &byte in bytes {
            match self.state {
                State::Ground => self.ground(byte, &mut out),
                State::Utf8 => self.utf8(byte, &mut out),
                State::Osc | State::OtherString => self.string(byte),
                _ => self.sequence(byte, &mut out),
            }
        }
        out
    }

    /// Whether the output is inside a synchronized update (`CSI ? 2026 h` without its `l`).
    #[must_use]
    pub fn in_frame(&self) -> bool {
        self.frame
    }

    /// Whether focus reports (mode 1004) are on.
    #[must_use]
    pub fn focus_reports(&self) -> bool {
        self.focus
    }

    fn start(&mut self, state: State, byte: u8) {
        self.state = state;
        self.held.clear();
        self.held.push(byte);
        self.overlong = false;
    }

    /// Holds one more byte of a sequence, if the sequence with its final byte stays in the limit.
    fn hold(&mut self, byte: u8) {
        if self.held.len() < SEQUENCE_LIMIT - 1 {
            self.held.push(byte);
        } else {
            self.overlong = true;
        }
    }

    fn ground(&mut self, byte: u8, out: &mut Vec<u8>) {
        match byte {
            ESC => self.start(State::Escape, byte),
            0x08 | b'\t' | b'\n' | b'\r' | b' '..=b'~' => out.push(byte),
            0xc2..=0xf4 => self.start(State::Utf8, byte),
            _ => {}
        }
    }

    /// A byte that breaks the character drops it and is read again from the ground state.
    fn utf8(&mut self, byte: u8, out: &mut Vec<u8>) {
        if !(0x80..=0xbf).contains(&byte) {
            self.state = State::Ground;
            self.ground(byte, out);
            return;
        }
        self.held.push(byte);
        match std::str::from_utf8(&self.held) {
            Ok(text) => {
                if text.chars().all(rules::shown) {
                    out.extend_from_slice(&self.held);
                }
                self.state = State::Ground;
            }
            Err(error) if error.error_len().is_none() => {}
            Err(_) => self.state = State::Ground,
        }
    }

    /// The content of a string is never held.
    fn string(&mut self, byte: u8) {
        match byte {
            ESC => self.start(State::Escape, byte),
            CAN | SUB => self.state = State::Ground,
            BEL if self.state == State::Osc => self.state = State::Ground,
            _ => {}
        }
    }

    /// A byte inside an ESC or CSI sequence. A control byte is never a part of it.
    fn sequence(&mut self, byte: u8, out: &mut Vec<u8>) {
        match byte {
            0x08 | b'\t' | b'\n' | b'\r' => out.push(byte),
            CAN | SUB => self.state = State::Ground,
            ESC => self.start(State::Escape, byte),
            b' '..=b'~' => match self.state {
                State::Escape => self.escape(byte, out),
                State::EscapeIntermediate => self.intermediate(byte, out),
                State::Csi => self.csi(byte, out),
                _ if byte >= b'@' => self.state = State::Ground,
                _ => {}
            },
            _ => {}
        }
    }

    /// The byte after ESC.
    fn escape(&mut self, byte: u8, out: &mut Vec<u8>) {
        self.state = match byte {
            b' '..=b'/' => {
                self.hold(byte);
                State::EscapeIntermediate
            }
            b'[' => {
                self.hold(byte);
                State::Csi
            }
            b']' => State::Osc,
            b'P' | b'X' | b'^' | b'_' => State::OtherString,
            _ => {
                if matches!(byte, b'7' | b'8' | b'D' | b'E' | b'M' | b'=' | b'>') {
                    out.extend_from_slice(&[ESC, byte]);
                }
                State::Ground
            }
        };
    }

    /// A byte of an ESC sequence with an intermediate: only the G0 and G1 charsets are kept.
    fn intermediate(&mut self, byte: u8, out: &mut Vec<u8>) {
        if byte <= b'/' {
            self.hold(byte);
            return;
        }
        if let &[_, set @ (b'(' | b')')] = self.held.as_slice()
            && matches!(byte, b'0' | b'A' | b'B')
        {
            out.extend_from_slice(&[ESC, set, byte]);
        }
        self.state = State::Ground;
    }

    /// A byte of a CSI that can still be kept.
    fn csi(&mut self, byte: u8, out: &mut Vec<u8>) {
        if byte >= b'@' {
            self.dispatch(byte, out);
            self.state = State::Ground;
            return;
        }
        // `held` starts with `ESC [`. A prefix is the first byte after it, and no parameter byte
        // follows an intermediate.
        let late_prefix = byte >= b'<' && self.held.len() > 2;
        let after_intermediate = byte >= b'0' && matches!(self.held.last(), Some(b' '..=b'/'));
        if late_prefix || after_intermediate {
            self.state = State::CsiIgnore;
        } else {
            self.hold(byte);
        }
    }

    /// Writes the CSI that ends with `last`, as far as it is kept.
    fn dispatch(&mut self, last: u8, out: &mut Vec<u8>) {
        if self.overlong {
            return;
        }
        let Some(body) = self.held.get(2..) else {
            return;
        };
        match rules::csi(body, last) {
            Some(Kept::Body(body)) => write_csi(out, &body, last),
            Some(Kept::Modes(mut modes)) => {
                for &(mode, _) in &modes {
                    match mode {
                        1004 => self.focus = last == b'h',
                        2026 => self.frame = last == b'h',
                        _ => {}
                    }
                }
                if self.profile == Profile::App {
                    modes.retain(|&(mode, _)| !rules::mouse(mode));
                }
                if !modes.is_empty() {
                    let items: Vec<&[u8]> = modes.iter().map(|&(_, item)| item).collect();
                    let body = [b"?".as_slice(), &items.join(&b';')].concat();
                    write_csi(out, &body, last);
                }
            }
            None => {}
        }
    }
}

fn write_csi(out: &mut Vec<u8>, body: &[u8], last: u8) {
    out.extend_from_slice(&[ESC, b'[']);
    out.extend_from_slice(body);
    out.push(last);
}
