//! The rules of an edit of a skill's text: what is taken from the page, and the bytes that are
//! written.
//!
//! A file keeps its byte order mark and its line ends: those of the page's text do not count.

use crate::features::extensions::domain::Judged;

/// The most bytes of a `SKILL.md` that nika reads or writes.
pub(crate) const TEXT_MAX: usize = 65_536;

const MARK: char = '\u{feff}';

/// Why a text is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextProblem {
    /// It holds a character shown text would lose, or a CR that ends no line.
    ControlCharacter,
    /// It is larger than [`TEXT_MAX`], as it is or with the file's line ends.
    TooLarge,
    /// It has no closed `---` header with a description.
    NoDescription,
}

/// What an apply writes. It holds the user's text, so it has no `Debug`.
pub(crate) struct Plan {
    /// The file, from the project's folder.
    pub rel: String,
    /// The file's new bytes.
    pub next: Vec<u8>,
    /// The digest of the file, what it holds and what it would hold.
    pub hash: String,
}

/// `text` as it is judged: no byte order mark at its start, and LF line ends.
pub(crate) fn normalized(text: &str) -> String {
    text.strip_prefix(MARK)
        .unwrap_or(text)
        .replace("\r\n", "\n")
}

/// Whether the page's `text` is taken; `judged` is what [`normalized`] text was found to be.
///
/// # Errors
///
/// The first of the three that holds.
pub(crate) fn check_text(text: &str, judged: Judged) -> Result<(), TextProblem> {
    if judged.reason.is_some() || normalized(text).contains('\r') {
        Err(TextProblem::ControlCharacter)
    } else if text.len() > TEXT_MAX {
        Err(TextProblem::TooLarge)
    } else if !judged.has_description {
        Err(TextProblem::NoDescription)
    } else {
        Ok(())
    }
}

/// The bytes that `text` makes of the file `rel`, which holds `current`: with the file's line ends
/// (LF when it has none) and its byte order mark.
///
/// # Errors
///
/// [`TextProblem::TooLarge`] when they are more than [`TEXT_MAX`].
pub(crate) fn plan(
    rel: String,
    current: &[u8],
    text: &str,
    digest: &dyn Fn(&[u8]) -> String,
) -> Result<Plan, TextProblem> {
    let mut next = normalized(text);
    if current.windows(2).any(|pair| pair == b"\r\n") {
        next = next.replace('\n', "\r\n");
    }
    if current.starts_with("\u{feff}".as_bytes()) {
        next.insert(0, MARK);
    }
    if next.len() > TEXT_MAX {
        return Err(TextProblem::TooLarge);
    }
    let next = next.into_bytes();
    let mut covered = u64::try_from(rel.len())
        .unwrap_or(u64::MAX)
        .to_be_bytes()
        .to_vec();
    covered.extend_from_slice(rel.as_bytes());
    covered.extend_from_slice(digest(current).as_bytes());
    covered.extend_from_slice(&next);
    Ok(Plan {
        hash: digest(&covered),
        rel,
        next,
    })
}
