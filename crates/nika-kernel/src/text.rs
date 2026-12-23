//! Display text from files an agent can write, cleaned before it reaches a terminal or a page.
//!
//! The rules are those of `src/text.js` of 0.x, with one change: a text is cut by characters,
//! not by UTF-16 units, so a cut never splits a surrogate pair. Whole terminal escape sequences
//! go first, so `ESC [2m text` reads `text` and not `[2m text`.

/// The default limit of [`clean`], in characters.
pub const CLEAN_MAX: usize = 500;

/// The default limit of [`clean_block`], in characters.
pub const CLEAN_BLOCK_MAX: usize = 32_768;

/// The limit of [`display_path`], in characters.
const PATH_MAX: usize = 1000;

/// The bytes of one escape sequence that follow its `ESC`, or `None` when `rest` starts none.
type Sequence = fn(&[u8]) -> Option<usize>;

/// CSI: `[`, parameters, intermediates and one final byte.
fn csi(rest: &[u8]) -> Option<usize> {
    let body = rest.strip_prefix(b"[")?;
    let params = body.iter().take_while(|b| matches!(b, 0x30..=0x3f)).count();
    let marks = body[params..]
        .iter()
        .take_while(|b| matches!(b, 0x20..=0x2f))
        .count();
    let last = body.get(params + marks)?;
    matches!(last, 0x40..=0x7e).then_some(params + marks + 2)
}

/// OSC: `]`, a payload up to `BEL` or `ESC`, then `BEL` or `ESC \` when one of them follows.
fn osc(rest: &[u8]) -> Option<usize> {
    let body = rest.strip_prefix(b"]")?;
    let payload = body
        .iter()
        .take_while(|b| !matches!(b, 0x07 | 0x1b))
        .count();
    let end = match &body[payload..] {
        [0x07, ..] => 1,
        [0x1b, b'\\', ..] => 2,
        _ => 0,
    };
    Some(1 + payload + end)
}

/// A two-character sequence: one byte from `@` to `_`.
fn two_char(rest: &[u8]) -> Option<usize> {
    matches!(rest.first()?, 0x40..=0x5f).then_some(1)
}

/// `text` without the sequences `sequence` finds, in one pass from left to right.
fn strip(text: &str, sequence: Sequence) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut kept, mut at) = (0, 0);
    while at < bytes.len() {
        let found = (bytes[at] == 0x1b)
            .then(|| sequence(&bytes[at + 1..]))
            .flatten();
        match found {
            // A sequence starts and ends next to an ASCII byte, so both cuts are between chars.
            Some(len) => {
                out.push_str(&text[kept..at]);
                at += 1 + len;
                kept = at;
            }
            None => at += 1,
        }
    }
    out.push_str(&text[kept..]);
    out
}

/// `text` without its escape sequences: CSI first, then OSC, then the two-character ones.
fn strip_escapes(text: &str) -> String {
    strip(&strip(&strip(text, csi), osc), two_char)
}

/// A control, zero-width or bidi code point, which [`clean`] and [`clean_block`] take out of
/// shown text (tabs and line ends apart, which [`clean_block`] keeps).
#[must_use]
pub const fn is_unsafe(c: char) -> bool {
    matches!(
        c,
        '\u{0}'..='\u{1f}'
            | '\u{7f}'..='\u{9f}'
            | '\u{061c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// What 0.x counts as white space: Unicode white space and the byte order mark.
fn is_blank(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// Single-line display text: escape sequences removed, unsafe code points turned into spaces,
/// white space collapsed and trimmed, then cut to `max` characters. `None` when nothing is left.
#[must_use]
pub fn clean(s: &str, max: usize) -> Option<String> {
    let spaced: String = strip_escapes(s)
        .chars()
        .map(|c| if is_unsafe(c) { ' ' } else { c })
        .collect();
    let words: Vec<&str> = spaced.split(is_blank).filter(|w| !w.is_empty()).collect();
    let cut: String = words.join(" ").chars().take(max).collect();
    (!cut.is_empty()).then_some(cut)
}

/// Multi-line display text: like [`clean`], but newlines and tabs stay, `\r\n` and `\r` become
/// `\n`, the text is cut to `max` characters and the white space at its end goes. `None` for blank
/// text. A page must still render it as text, never as markup.
#[must_use]
pub fn clean_block(s: &str, max: usize) -> Option<String> {
    let lines = strip_escapes(s).replace("\r\n", "\n").replace('\r', "\n");
    let cut: String = lines
        .chars()
        .map(|c| match c {
            '\t' | '\n' => c,
            c if is_unsafe(c) => ' ',
            c => c,
        })
        .take(max)
        .collect();
    let kept = cut.trim_end_matches(is_blank);
    (!kept.is_empty()).then(|| kept.to_owned())
}

/// `path` with `home` at its start written as `~`. Only a path inside `home` changes: `home`
/// itself, a sibling such as `/hx` for `/h`, and every path when `home` is empty stay as given.
#[must_use]
pub fn home_tilde(path: &str, home: &str) -> String {
    match path.strip_prefix(home) {
        Some(rest) if !home.is_empty() && rest.starts_with(['/', '\\']) => format!("~{rest}"),
        _ => path.to_owned(),
    }
}

/// A path as a page shows it: [`clean`]ed to at most 1000 characters, then [`home_tilde`].
#[must_use]
pub fn display_path(path: &str, home: &str) -> Option<String> {
    clean(path, PATH_MAX).map(|shown| home_tilde(&shown, home))
}

#[cfg(test)]
mod tests;
