//! The rules for names, paths, modes and owners, as pure functions.
//!
//! Nothing here touches the disk or asks the OS: a caller says whose rules apply ([`NameRules`])
//! and hands in the values. So every rule, the Windows ones included, is compiled and tested on
//! every OS.

use crate::private_fs::FsError;

/// The most bytes a name may have.
const MAX_NAME_BYTES: usize = 255;

/// The most UTF-16 units a Windows path may have, its NUL not counted.
const MAX_WINDOWS_PATH_UNITS: usize = 259;

/// The characters Windows allows in no name.
const WINDOWS_FORBIDDEN: [char; 7] = ['<', '>', ':', '"', '|', '?', '*'];

/// The device names Windows keeps for itself, with any extension and in any case.
const WINDOWS_DEVICES: [&str; 32] = [
    "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    "COM¹", "COM²", "COM³", "LPT¹", "LPT²", "LPT³", "CONIN$", "CONOUT$",
];

/// The start of a Windows path written in its verbatim form.
const VERBATIM: &str = r"\\?\";

/// The start of a network path written in its verbatim form.
const VERBATIM_UNC: &str = r"\\?\UNC\";

/// Whose rules a name or a path is judged by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameRules {
    /// The rules of Unix.
    Unix,
    /// The rules of Windows.
    Windows,
}

impl NameRules {
    /// The rules of the OS this program was built for.
    pub const HOST: Self = if cfg!(windows) {
        Self::Windows
    } else {
        Self::Unix
    };
}

/// Checks `name`, one part of a path that came from data.
///
/// Every OS refuses an empty name, `.`, `..`, a `/`, a `\`, a NUL and more than 255 bytes.
/// Windows also refuses `< > : " | ? *`, a control character below U+0020, a trailing `.` or
/// space, a reserved device name with any extension, and an 8.3 short form (`~` and a digit).
///
/// # Errors
///
/// [`FsError::BadName`].
pub fn check_data_name(name: &str, rules: NameRules) -> Result<(), FsError> {
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name.len() > MAX_NAME_BYTES
        || name.contains(['/', '\\', '\0'])
        || (rules == NameRules::Windows && is_bad_windows_name(name));
    if bad { Err(FsError::BadName) } else { Ok(()) }
}

/// What Windows refuses on top of what every OS does.
fn is_bad_windows_name(name: &str) -> bool {
    name.contains(WINDOWS_FORBIDDEN)
        || name.chars().any(|c| c < ' ')
        || name.ends_with(['.', ' '])
        || is_device_name(name)
        || has_short_form(name)
}

/// The part of `name` before its first `.`, trailing spaces left out, is a device's name.
fn is_device_name(name: &str) -> bool {
    let stem = name
        .split_once('.')
        .map_or(name, |(stem, _)| stem)
        .trim_end_matches(' ');
    WINDOWS_DEVICES
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
}

/// `name` holds a `~` with a digit after it, as the 8.3 short forms do.
fn has_short_form(name: &str) -> bool {
    name.as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'~' && pair[1].is_ascii_digit())
}

/// Splits `rel`, a path below a root, at `/` only and checks every part with
/// [`check_data_name`].
///
/// # Errors
///
/// [`FsError::BadName`], also for an absolute path, an empty part and an empty `rel`.
pub fn check_rel_path(rel: &str, rules: NameRules) -> Result<Vec<&str>, FsError> {
    rel.split('/')
        .map(|part| check_data_name(part, rules).map(|()| part))
        .collect()
}

/// Checks a whole path before it is handed to Windows: no `:` past the drive's, at most 259
/// UTF-16 units, no two slashes of either kind at the start (a network or a verbatim path), no
/// `?` (no file name holds one; `\??\` starts a device path), and no part that Windows would read
/// as another: one ending in `.` or a space, or a device name with any extension. An 8.3 short
/// form is allowed here. Unix refuses nothing.
///
/// # Errors
///
/// [`FsError::BadName`].
pub fn check_built_path(path: &str, rules: NameRules) -> Result<(), FsError> {
    let bad = rules == NameRules::Windows
        && (path.chars().skip(2).any(|c| c == ':')
            || path.encode_utf16().count() > MAX_WINDOWS_PATH_UNITS
            || starts_with_two_slashes(path)
            || path.contains('?')
            || path.split(['/', '\\']).any(is_rewritten_part));
    if bad { Err(FsError::BadName) } else { Ok(()) }
}

/// Windows reads any two slashes at the start as `\\`.
fn starts_with_two_slashes(path: &str) -> bool {
    matches!(path.as_bytes(), [b'/' | b'\\', b'/' | b'\\', ..])
}

/// Windows would drop the end of `part`, or take it for a device.
fn is_rewritten_part(part: &str) -> bool {
    part.ends_with(['.', ' ']) || is_device_name(part)
}

/// The text of the real path `real` as a project key is made from it.
///
/// Unix: the text as it is. Windows: `\\?\X:\…` becomes `X:\…`, `\\?\UNC\…` becomes `\\…`, and
/// the result is in lower case, so the spellings of one path give one text.
#[must_use]
pub fn key_text(real: &str, rules: NameRules) -> String {
    match rules {
        NameRules::Unix => real.to_owned(),
        NameRules::Windows => without_verbatim_prefix(real, rules).to_lowercase(),
    }
}

/// `real` is on another machine: a Windows path that starts with `\\` once its verbatim prefix
/// is rewritten.
#[must_use]
pub fn is_network_path(real: &str, rules: NameRules) -> bool {
    rules == NameRules::Windows && without_verbatim_prefix(real, rules).starts_with(r"\\")
}

/// `text` is a path on a drive of this machine: on Windows, with `/` read as `\`, one that starts
/// with `X:\`, or with `\\?\X:\` where the prefix is written with backslashes. Any other spelling
/// of the prefix leaves Windows' path folding on, so a later `..` can lead away from the drive.
/// Unix has no other kind of path.
///
/// Ask this before the disk sees a path that came from data: every other spelling on Windows may
/// name another machine or a device.
#[must_use]
pub fn is_drive_path(text: &str, rules: NameRules) -> bool {
    match rules {
        NameRules::Unix => true,
        NameRules::Windows => {
            let rest = text.strip_prefix(VERBATIM).unwrap_or(text);
            starts_with_drive(&rest.replace('/', r"\"))
        }
    }
}

/// `real` with the verbatim prefix of a Windows drive or network path rewritten to the plain
/// form, its case kept. Any other path, and every Unix path, comes back as it is.
pub(crate) fn without_verbatim_prefix(real: &str, rules: NameRules) -> String {
    if rules == NameRules::Windows {
        if let Some(share) = real.strip_prefix(VERBATIM_UNC) {
            return format!(r"\\{share}");
        }
        if let Some(rest) = real.strip_prefix(VERBATIM)
            && starts_with_drive(rest)
        {
            return rest.to_owned();
        }
    }
    real.to_owned()
}

/// `text` starts with `X:\`.
fn starts_with_drive(text: &str) -> bool {
    matches!(text.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic())
}

/// Judges the mode of an existing folder nika is about to write below.
///
/// A folder others can write is refused. A group-writable one passes only on Linux, inside a
/// project, when its group is the user's primary group.
///
/// # Errors
///
/// [`FsError::LooseMode`].
pub fn folder_mode_verdict(
    mode: u32,
    gid: u32,
    primary_gid: Option<u32>,
    linux: bool,
    project: bool,
) -> Result<(), FsError> {
    let own_group = linux && project && primary_gid == Some(gid);
    if mode & 0o002 != 0 || (mode & 0o020 != 0 && !own_group) {
        Err(FsError::LooseMode)
    } else {
        Ok(())
    }
}

/// The mode a written file gets: an existing file keeps its permissions minus group and other
/// write; a new one is 0600 when `private`, else 0644.
#[must_use]
pub fn new_file_mode(existing: Option<u32>, private: bool) -> u32 {
    match existing {
        Some(mode) => mode & 0o777 & !0o022,
        None if private => 0o600,
        None => 0o644,
    }
}

/// Whether a file owned by `file_owner` counts as owned by `want` (all four are SIDs as text).
///
/// It does when the two are the same, or when `want` is the user of this process and the owner is
/// the one this process gives new objects: for an elevated administrator that is the
/// Administrators group, not the user.
#[must_use]
pub fn owner_verdict(
    file_owner: &str,
    want: &str,
    process_user: &str,
    default_owner: &str,
) -> bool {
    file_owner == want || (want == process_user && file_owner == default_owner)
}

#[cfg(test)]
mod tests;
