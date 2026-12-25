//! The named keys, the text and paste rules, and the reader of live input. Pure: it says what
//! would go to a terminal and writes nothing.

use std::fmt;

#[cfg(test)]
mod tests;

/// The most characters one typed text holds.
pub const TEXT_MAX: usize = 1024;
/// The most bytes of UTF-8 one paste holds.
pub const PASTE_MAX: usize = 16 * 1024;
/// The most named keys one request holds.
pub const KEYS_MAX: usize = 8;
/// The most characters of one piece of a long text.
pub const CHUNK_CHARS: usize = 700;

const ESC: char = '\x1b';
const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";

/// A key with a name on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedKey {
    /// `Enter`.
    Enter,
    /// `Escape`.
    Escape,
    /// `Tab`.
    Tab,
    /// `BTab`, Shift-Tab.
    BTab,
    /// `Up`.
    Up,
    /// `Down`.
    Down,
    /// `Left`.
    Left,
    /// `Right`.
    Right,
    /// `Home`.
    Home,
    /// `End`.
    End,
    /// `PPage`, Page Up.
    PPage,
    /// `NPage`, Page Down.
    NPage,
    /// `BSpace`, Backspace.
    BSpace,
    /// `DC`, Delete.
    Dc,
    /// `C-c`.
    CtrlC,
    /// `C-u`.
    CtrlU,
    /// `C-k`.
    CtrlK,
    /// `C-a`.
    CtrlA,
    /// `C-e`.
    CtrlE,
    /// `C-l`.
    CtrlL,
    /// `C-r`.
    CtrlR,
    /// `C-w`.
    CtrlW,
    /// `C-Home`.
    CtrlHome,
    /// `C-End`.
    CtrlEnd,
}

/// Each key with its name and the bytes a terminal sends for it, in the order of the variants.
const TABLE: [(NamedKey, &str, &[u8]); 24] = [
    (NamedKey::Enter, "Enter", b"\r"),
    (NamedKey::Escape, "Escape", b"\x1b"),
    (NamedKey::Tab, "Tab", b"\t"),
    (NamedKey::BTab, "BTab", b"\x1b[Z"),
    (NamedKey::Up, "Up", b"\x1b[A"),
    (NamedKey::Down, "Down", b"\x1b[B"),
    (NamedKey::Left, "Left", b"\x1b[D"),
    (NamedKey::Right, "Right", b"\x1b[C"),
    (NamedKey::Home, "Home", b"\x1b[1~"),
    (NamedKey::End, "End", b"\x1b[4~"),
    (NamedKey::PPage, "PPage", b"\x1b[5~"),
    (NamedKey::NPage, "NPage", b"\x1b[6~"),
    (NamedKey::BSpace, "BSpace", b"\x7f"),
    (NamedKey::Dc, "DC", b"\x1b[3~"),
    (NamedKey::CtrlC, "C-c", b"\x03"),
    (NamedKey::CtrlU, "C-u", b"\x15"),
    (NamedKey::CtrlK, "C-k", b"\x0b"),
    (NamedKey::CtrlA, "C-a", b"\x01"),
    (NamedKey::CtrlE, "C-e", b"\x05"),
    (NamedKey::CtrlL, "C-l", b"\x0c"),
    (NamedKey::CtrlR, "C-r", b"\x12"),
    (NamedKey::CtrlW, "C-w", b"\x17"),
    (NamedKey::CtrlHome, "C-Home", b"\x1b[1;5H"),
    (NamedKey::CtrlEnd, "C-End", b"\x1b[1;5F"),
];

impl NamedKey {
    /// Every named key.
    pub const ALL: [Self; 24] = [
        Self::Enter,
        Self::Escape,
        Self::Tab,
        Self::BTab,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::Home,
        Self::End,
        Self::PPage,
        Self::NPage,
        Self::BSpace,
        Self::Dc,
        Self::CtrlC,
        Self::CtrlU,
        Self::CtrlK,
        Self::CtrlA,
        Self::CtrlE,
        Self::CtrlL,
        Self::CtrlR,
        Self::CtrlW,
        Self::CtrlHome,
        Self::CtrlEnd,
    ];

    /// The key with this wire name, spelled exactly.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        TABLE.iter().find(|row| row.1 == name).map(|row| row.0)
    }

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        TABLE[self as usize].1
    }

    /// The bytes that go to the terminal.
    #[must_use]
    pub const fn bytes(self) -> &'static [u8] {
        TABLE[self as usize].2
    }

    /// The key that these bytes, all of them, are. The other forms of the arrows, Home and End
    /// are read too.
    fn read(bytes: &[u8]) -> Option<Self> {
        match bytes {
            b"\x1bOA" => Some(Self::Up),
            b"\x1bOB" => Some(Self::Down),
            b"\x1bOC" => Some(Self::Right),
            b"\x1bOD" => Some(Self::Left),
            b"\x1b[H" | b"\x1bOH" => Some(Self::Home),
            b"\x1b[F" | b"\x1bOF" => Some(Self::End),
            _ => TABLE.iter().find(|row| row.2 == bytes).map(|row| row.0),
        }
    }
}

/// The text to type, or `None` when it is empty, over [`TEXT_MAX`] or holds a control character.
#[must_use]
pub fn typed_text(text: &str) -> Option<&str> {
    let fits = !text.is_empty() && text.chars().count() <= TEXT_MAX;
    (fits && !text.chars().any(char::is_control)).then_some(text)
}

/// The text to paste: CRLF and CR become LF, and every other control but tab and LF is dropped.
/// `None` when the result is empty or over [`PASTE_MAX`] bytes.
#[must_use]
pub fn paste_text(text: &str) -> Option<String> {
    let kept: String = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|&c| c == '\t' || c == '\n' || !c.is_control())
        .collect();
    (!kept.is_empty() && kept.len() <= PASTE_MAX).then_some(kept)
}

/// The text between the two marks of a bracketed paste. The text comes from [`paste_text`], so
/// it holds no mark of its own.
#[must_use]
pub fn bracketed(text: &str) -> Vec<u8> {
    [PASTE_START, text, PASTE_END].concat().into_bytes()
}

/// The text in pieces of at most [`CHUNK_CHARS`] characters.
#[must_use]
pub fn chunks(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let cut = rest.char_indices().nth(CHUNK_CHARS);
        let (part, after) = rest.split_at(cut.map_or(rest.len(), |(at, _)| at));
        parts.push(part);
        rest = after;
    }
    parts
}

/// One piece of live input. Its `Debug` shows no typed text.
#[derive(Clone, PartialEq, Eq)]
pub enum InputPiece {
    /// Printable characters, with no control among them.
    Text(String),
    /// A named key.
    Key(NamedKey),
    /// The text of a bracketed paste, as [`paste_text`] leaves it.
    Paste(String),
}

impl fmt::Debug for InputPiece {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => write!(f, "Text({} chars)", text.chars().count()),
            Self::Key(key) => write!(f, "Key({})", key.as_str()),
            Self::Paste(text) => write!(f, "Paste({} chars)", text.chars().count()),
        }
    }
}

/// What a piece of live input is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveInput {
    /// The pieces in the order typed.
    Pieces {
        /// What goes to the terminal.
        pieces: Vec<InputPiece>,
        /// How many characters were left out.
        dropped: usize,
    },
    /// A line break outside a paste, beside other input or after an Escape. Nothing of the
    /// input goes out.
    LooseBreak,
}

/// Splits what a user typed into text, keys and pastes. Nothing is kept between calls.
#[must_use]
pub fn classify(data: &str) -> LiveInput {
    let mut reader = Reader::default();
    let mut rest = data;
    while !rest.is_empty() {
        rest = if let Some(body) = rest.strip_prefix(PASTE_START) {
            reader.paste(rest, body)
        } else if rest.starts_with(ESC) {
            match reader.escape(rest) {
                Some(after) => after,
                None => return LiveInput::LooseBreak,
            }
        } else {
            reader.plain(rest)
        };
    }
    reader.finish()
}

fn is_break(c: char) -> bool {
    c == '\r' || c == '\n'
}

/// The length of the CSI or SS3 sequence that starts `data`, when it is complete.
fn sequence_len(data: &str) -> Option<usize> {
    let bytes = data.as_bytes();
    let mut at = 2;
    match bytes.get(..2)? {
        b"\x1b[" => {
            let run = |from: usize, low: u8, high: u8| {
                let tail = bytes[from..].iter();
                from + tail.take_while(|&&b| (low..=high).contains(&b)).count()
            };
            at = run(run(at, 0x30, 0x3f), 0x20, 0x2f);
        }
        b"\x1bO" => {}
        _ => return None,
    }
    (0x40..=0x7e).contains(bytes.get(at)?).then_some(at + 1)
}

/// The pieces read so far.
#[derive(Default)]
struct Reader {
    pieces: Vec<InputPiece>,
    dropped: usize,
    breaks: usize,
    enter: bool,
    /// A paste was dropped. It still counts as other input beside a line break.
    paste_dropped: bool,
}

impl Reader {
    fn character(&mut self, c: char) {
        if let Some(InputPiece::Text(text)) = self.pieces.last_mut() {
            text.push(c);
        } else {
            self.pieces.push(InputPiece::Text(c.into()));
        }
    }

    fn drop_all(&mut self, data: &str) {
        self.dropped += data.chars().count();
    }

    /// Reads one character that is not an Escape.
    fn plain<'a>(&mut self, data: &'a str) -> &'a str {
        let mut chars = data.chars();
        let Some(c) = chars.next() else { return data };
        let after = chars.as_str();
        if is_break(c) {
            self.breaks += 1;
            self.enter = c == '\r';
        } else if !c.is_control() {
            self.character(c);
        } else if let Some(key) = NamedKey::read(&data.as_bytes()[..c.len_utf8()]) {
            self.pieces.push(InputPiece::Key(key));
        } else {
            self.dropped += 1;
        }
        after
    }

    /// Reads what an Escape starts. `None` for an Escape before a line break.
    fn escape<'a>(&mut self, data: &'a str) -> Option<&'a str> {
        let after = &data[1..];
        if after.is_empty() {
            self.pieces.push(InputPiece::Key(NamedKey::Escape));
            return Some(after);
        }
        if after.starts_with(is_break) {
            return None;
        }
        // Before a paste only this Escape goes: the start mark is read as a paste.
        if after.starts_with(ESC) && !after.starts_with(PASTE_START) {
            if after[1..].starts_with(is_break) {
                return None;
            }
            let length = 1 + sequence_len(after).unwrap_or(1);
            self.drop_all(&data[..length]);
            return Some(&data[length..]);
        }
        let Some(length) = sequence_len(data) else {
            self.dropped += 1;
            return Some(after);
        };
        match NamedKey::read(&data.as_bytes()[..length]) {
            Some(key) => self.pieces.push(InputPiece::Key(key)),
            None => self.drop_all(&data[..length]),
        }
        Some(&data[length..])
    }

    /// Reads a paste: `data` starts with the start mark and `body` follows it. A paste with no
    /// end mark, or with a second start mark, takes the rest of the input with it, and a line
    /// break there counts as a break of the input.
    fn paste<'a>(&mut self, data: &'a str, body: &'a str) -> &'a str {
        let end = body.find(PASTE_END);
        let Some(end) = end.filter(|&end| !body[..end].contains(PASTE_START)) else {
            self.drop_all(data);
            self.paste_dropped = true;
            self.breaks += usize::from(data.contains(is_break));
            return "";
        };
        let length = PASTE_START.len() + end + PASTE_END.len();
        if let Some(text) = paste_text(&body[..end]) {
            self.pieces.push(InputPiece::Paste(text));
        } else {
            self.drop_all(&data[..length]);
            self.paste_dropped = true;
        }
        &data[length..]
    }

    /// A line break goes out only alone: CR as `Enter`, LF not at all.
    fn finish(mut self) -> LiveInput {
        if self.breaks > 0 {
            if self.breaks > 1 || !self.pieces.is_empty() || self.paste_dropped {
                return LiveInput::LooseBreak;
            }
            if self.enter {
                self.pieces.push(InputPiece::Key(NamedKey::Enter));
            } else {
                self.dropped += 1;
            }
        }
        LiveInput::Pieces {
            pieces: self.pieces,
            dropped: self.dropped,
        }
    }
}
