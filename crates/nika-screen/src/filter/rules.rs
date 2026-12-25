//! The keep-list: which characters, CSI sequences, modes and SGR arguments pass.

/// The parameters of one CSI, subparameters included, as `vte` counts them.
const PARAM_LIMIT: usize = 32;
/// The final bytes kept without a prefix or an intermediate; `J` and `m` have rules of their own.
const PLAIN: &[u8] = b"@ABCDEFGHIKLMPSTXZ`abdefrsu";
/// The finals whose first parameter is a count of characters or lines.
const COUNTED: &[u8] = b"@LMPSTXb";
/// The highest count of those: one row of the widest terminal. A screen draws the character of
/// `CSI b` (repeat) once per count, so a few bytes with large counts would keep it busy for
/// seconds. The others stop at the size of the screen; they are capped by ruling P-1.
const COUNT_LIMIT: u16 = 400;

/// What of a CSI is kept.
pub(super) enum Kept<'a> {
    /// Everything between `CSI` and the final byte.
    Body(Vec<u8>),
    /// The allowed modes of a `CSI ?` `h` or `l`, each with its digits.
    Modes(Vec<(u16, &'a [u8])>),
}

/// Whether a character of more than one byte passes: no C1 control, no replacement character and
/// none of the invisible characters named here; U+200D stays, because an emoji needs it. The tag
/// characters are among them, so a flag built from them shows as the plain black flag.
pub(super) fn shown(c: char) -> bool {
    !matches!(
        c,
        '\u{80}'..='\u{9f}'
            | '\u{fffd}'
            | '\u{61c}'
            | '\u{200b}'
            | '\u{200c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

/// A mode that the `App` profile drops too.
pub(super) fn mouse(mode: u16) -> bool {
    matches!(mode, 1000 | 1002..=1006)
}

fn allowed(mode: u16) -> bool {
    mouse(mode) || matches!(mode, 1 | 25 | 1049 | 2004 | 2026)
}

/// The value of the digits at the start of `item`, as `vte` reads them: empty is 0, and it never
/// passes `u16::MAX`.
fn number(item: &[u8]) -> u16 {
    item.iter()
        .take_while(|byte| byte.is_ascii_digit())
        .fold(0, |value: u16, &byte| {
            value
                .saturating_mul(10)
                .saturating_add(u16::from(byte - b'0'))
        })
}

/// The rule of one CSI: `body` is what stands between `CSI` and the final byte `last`.
pub(super) fn csi(body: &[u8], last: u8) -> Option<Kept<'_>> {
    let (private, rest) = match body.split_first() {
        Some((b'?', rest)) => (true, rest),
        _ => (false, body),
    };
    let mut parts = rest.splitn(2, |&byte| byte < b'0');
    let params = parts.next()?;
    let intermediate = parts.next();
    // `0` to `;` are the digits, `:` and `;`: any other prefix fails here.
    if !params.iter().all(|byte| (b'0'..=b';').contains(byte))
        || params.split(|&byte| byte == b';' || byte == b':').count() > PARAM_LIMIT
    {
        return None;
    }
    let colon = params.contains(&b':');
    let keep = || Some(Kept::Body(body.to_vec()));
    if intermediate.is_some() {
        // `ESC [ Ps SP q`: the space is the last byte before the final one.
        let space = rest.len() == params.len() + 1 && rest.ends_with(b" ");
        return if space && !private && !colon && last == b'q' {
            keep()
        } else {
            None
        };
    }
    if last == b'm' && !private {
        return sgr(params).map(Kept::Body);
    }
    if colon {
        return None;
    }
    match (private, last) {
        (_, b'J') if !params.contains(&b';') && number(params) <= 2 => keep(),
        (true, b'K') => keep(),
        (true, b'h' | b'l') => modes(params),
        // `number` reads the first parameter, the only one that a count has.
        (false, _) if COUNTED.contains(&last) && number(params) > COUNT_LIMIT => {
            Some(Kept::Body(COUNT_LIMIT.to_string().into_bytes()))
        }
        (false, _) if PLAIN.contains(&last) => keep(),
        _ => None,
    }
}

fn modes(params: &[u8]) -> Option<Kept<'_>> {
    let kept: Vec<_> = params
        .split(|&byte| byte == b';')
        .map(|item| (number(item), item))
        .filter(|&(mode, _)| allowed(mode))
        .collect();
    (!kept.is_empty()).then_some(Kept::Modes(kept))
}

/// An SGR without the underline colour (58), which `vt100` reads as blink and bold. `None` when
/// nothing is left, because `ESC [ m` would be a reset.
fn sgr(params: &[u8]) -> Option<Vec<u8>> {
    let items: Vec<&[u8]> = params.split(|&byte| byte == b';').collect();
    let selector = |at: usize| {
        items
            .get(at)
            .filter(|item| !item.contains(&b':'))
            .map(|item| number(item))
    };
    let mut kept: Vec<&[u8]> = Vec::new();
    let mut at = 0;
    while let Some(&item) = items.get(at) {
        let colon = item.contains(&b':');
        // The items that this attribute takes, with its colour arguments.
        let taken = match (number(item), selector(at + 1)) {
            (58, _) if colon => {
                at += 1;
                continue;
            }
            (58, Some(5)) => {
                at += 3;
                continue;
            }
            (58, Some(2)) => {
                at += 5;
                continue;
            }
            // With any other argument the rest goes too.
            (58, _) => break,
            (38 | 48, Some(5)) if !colon => 3,
            (38 | 48, Some(2)) if !colon => 5,
            // A colour with another selector. An underline colour behind it would take out
            // items that a second pass reads differently, so then all of it goes.
            (38 | 48, _) if !colon && items.iter().skip(at + 1).any(|item| number(item) == 58) => {
                break;
            }
            _ => 1,
        };
        kept.extend(items.iter().skip(at).take(taken));
        at += taken;
    }
    let body = kept.join(&b';');
    if kept.len() == items.len() {
        Some(body)
    } else if kept.is_empty() {
        None
    } else if body.is_empty() {
        // One empty item is left, which is a reset that the sequence asked for.
        Some(b"0".to_vec())
    } else {
        Some(body)
    }
}
