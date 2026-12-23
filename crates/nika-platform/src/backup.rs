//! Byte copies of project files, taken before a write, and the pruning of old ones (rule 11).
//!
//! Each write has its own folder named after the time, `YYYYMMDDTHHMMSSZ`, with `-1` to `-99`
//! when that name is taken: the names 0.x wrote too, so its backups are pruned with the new ones.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::fsrules::{NameRules, check_rel_path};
use crate::private_fs::{FsError, ensure_private_dir, write_private_atomic};
use crate::project_fs::check_folder;
use crate::user::Owner;

/// How many backup folders a project keeps.
pub const BACKUP_KEEP: usize = 10;

/// The largest file a backup takes.
pub const BACKUP_MAX: u64 = 1_048_576;

/// The last suffix tried when a stamp's folder is taken.
const LAST_SUFFIX: u32 = 99;

/// The length of `YYYYMMDDTHHMMSSZ`.
const STAMP_LEN: usize = 16;

/// The name of the backup folder of the time `unix_secs`, in UTC.
#[must_use]
pub fn backup_stamp(unix_secs: u64) -> String {
    let (year, month, day) = civil_date(unix_secs / 86_400);
    let second = unix_secs % 86_400;
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        second / 3600,
        second / 60 % 60,
        second % 60
    )
}

/// The time `unix_ms` in UTC as `YYYY-MM-DDTHH:MM:SS.mmmZ`, the form 0.x stored in its files.
#[must_use]
pub fn iso_stamp(unix_ms: u64) -> String {
    let unix_secs = unix_ms / 1000;
    let (year, month, day) = civil_date(unix_secs / 86_400);
    let second = unix_secs % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        second / 3600,
        second / 60 % 60,
        second % 60,
        unix_ms % 1000
    )
}

/// The year, month and day that is `days` days after 1970-01-01. Years are counted from March, so
/// that the leap day is the last day of one, in spans of 400 years (146097 days).
fn civil_date(days: u64) -> (u64, u64, u64) {
    // Days since 0000-03-01.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    // Months from March, 0 to 11.
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    (year, month, day)
}

/// Makes a new folder for one write's backups in `dir`, the project's backups folder (made private
/// when it is not there): `<dir>/<stamp>`, or with `-1` to `-99` when that name is taken. A name
/// that is there is never reused.
///
/// # Errors
///
/// [`FsError::BadName`] when `stamp` is not `YYYYMMDDTHHMMSSZ`, before anything is made;
/// [`FsError::Exists`] when every name is taken; else as [`ensure_private_dir`].
pub fn begin_backup(dir: &Path, stamp: &str, owner: &Owner) -> Result<PathBuf, FsError> {
    // The time is the whole name: no suffix, and nothing else that would be joined to `dir`.
    if parse_stamp(stamp).is_none_or(|(time, _)| time != stamp) {
        return Err(FsError::BadName);
    }
    ensure_private_dir(dir, owner)?;
    for suffix in 0..=LAST_SUFFIX {
        let set = dir.join(set_name(stamp, suffix));
        // Not recursive, so it fails when anything has the name, a link that leads nowhere too.
        match fs::create_dir(&set) {
            Ok(()) => {
                ensure_private_dir(&set, owner)?;
                return Ok(set);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(FsError::Exists)
}

/// Writes `bytes`, which the caller has read from a project file, to `<set>/<rel>` (`rel` has its
/// parts joined with `/`), in private folders and a private file, and gives back the copy's path.
/// One set holds one copy of a file.
///
/// The caller writes over the project file only when this succeeded: nothing else checks that a
/// backup was taken.
///
/// # Errors
///
/// [`FsError::BadName`] for `rel`; [`FsError::TooLarge`] for more than [`BACKUP_MAX`] bytes;
/// [`FsError::Exists`] when the set has something of that name; else as [`ensure_private_dir`]
/// for the folders and [`write_private_atomic`] for the copy.
pub fn backup_bytes(
    bytes: &[u8],
    set: &Path,
    rel: &str,
    owner: &Owner,
) -> Result<PathBuf, FsError> {
    let parts = check_rel_path(rel, NameRules::HOST)?;
    let Some((name, folders)) = parts.split_last() else {
        return Err(FsError::BadName);
    };
    if !u64::try_from(bytes.len()).is_ok_and(|len| len <= BACKUP_MAX) {
        return Err(FsError::TooLarge);
    }
    let mut dir = set.to_path_buf();
    ensure_private_dir(&dir, owner)?;
    for folder in folders {
        dir.push(folder);
        ensure_private_dir(&dir, owner)?;
    }
    let copy = dir.join(name);
    // The write below would replace it.
    match fs::symlink_metadata(&copy) {
        Ok(_) => return Err(FsError::Exists),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    write_private_atomic(&dir, name, bytes, owner)?;
    Ok(copy)
}

/// Removes the one backup folder `<dir>/<set>`, a name [`begin_backup`] gives, with what is in
/// it. A link inside it goes, never what it leads to.
///
/// # Errors
///
/// [`FsError::BadName`] for `set`; [`FsError::Link`], [`FsError::NotADir`],
/// [`FsError::ForeignOwner`] or [`FsError::LooseMode`] for `dir`; [`FsError::Link`],
/// [`FsError::NotADir`] or [`FsError::ForeignOwner`] for the set, which then stays;
/// [`FsError::Io`] otherwise.
pub fn drop_backup(dir: &Path, set: &str, owner: &Owner) -> Result<(), FsError> {
    if parse_stamp(set).is_none() {
        return Err(FsError::BadName);
    }
    check_folder(dir, owner, None, false)?;
    let path = dir.join(set);
    check_set(&path, owner)?;
    remove_set(&path)
}

/// The name of the set of `stamp` with the suffix `suffix`, 0 for none.
fn set_name(stamp: &str, suffix: u32) -> String {
    match suffix {
        0 => stamp.to_owned(),
        n => format!("{stamp}-{n}"),
    }
}

/// `path` is a backup folder nika may remove: a folder itself, `owner`'s.
fn check_set(path: &Path, owner: &Owner) -> Result<(), FsError> {
    // The mode is judged last, after the type and the owner, and does not matter here: under a
    // umask of 002 an old backup may be group-writable.
    match check_folder(path, owner, None, false) {
        Err(FsError::LooseMode) => Ok(()),
        checked => checked,
    }
}

/// Removes a folder that passed [`check_set`]. Never follows a link, on Unix or Windows.
fn remove_set(path: &Path) -> Result<(), FsError> {
    Ok(fs::remove_dir_all(path)?)
}

/// Removes the oldest backup folders in `dir` beyond `keep`, and gives their names, oldest first.
/// `current` counts among them and is never removed.
///
/// Only a folder itself, `owner`'s, whose name is a stamp is counted or removed; a link, a file
/// or any other name is left alone. A missing `dir` is nothing to do.
///
/// # Errors
///
/// [`FsError::Link`], [`FsError::NotADir`], [`FsError::ForeignOwner`] or [`FsError::LooseMode`]
/// for `dir`, and [`FsError::Io`] otherwise.
pub fn prune_backups(
    dir: &Path,
    keep: usize,
    current: &str,
    owner: &Owner,
) -> Result<Vec<String>, FsError> {
    match check_folder(dir, owner, None, false) {
        Err(FsError::Io(io::ErrorKind::NotFound)) => return Ok(Vec::new()),
        checked => checked?,
    }
    let mut stamps = Vec::new();
    for entry in fs::read_dir(dir)? {
        let Ok(name) = entry?.file_name().into_string() else {
            continue;
        };
        let Some((time, suffix)) = parse_stamp(&name) else {
            continue;
        };
        if check_set(&dir.join(&name), owner).is_ok() {
            stamps.push((time.to_owned(), suffix, name));
        }
    }
    stamps.sort();
    let surplus = stamps.len().saturating_sub(keep);
    let mut removed = Vec::new();
    for (_, _, name) in stamps.into_iter().take(surplus) {
        if name != current {
            remove_set(&dir.join(&name))?;
            removed.push(name);
        }
    }
    Ok(removed)
}

/// The time and the suffix (0 when there is none) of a name nika wrote: `YYYYMMDDTHHMMSSZ` with
/// ASCII digits, then nothing or `-` and a suffix of one or two digits with no leading zero.
/// Every such name is one [`set_name`] gives.
fn parse_stamp(name: &str) -> Option<(&str, u32)> {
    let (time, rest) = name.split_at_checked(STAMP_LEN)?;
    let shaped = time.bytes().enumerate().all(|(at, byte)| match at {
        8 => byte == b'T',
        15 => byte == b'Z',
        _ => byte.is_ascii_digit(),
    });
    if !shaped {
        return None;
    }
    if rest.is_empty() {
        return Some((time, 0));
    }
    let digits = rest.strip_prefix('-')?;
    let numbered = (1..=2).contains(&digits.len())
        && !digits.starts_with('0')
        && digits.bytes().all(|b| b.is_ascii_digit());
    if !numbered {
        return None;
    }
    digits.parse().ok().map(|n| (time, n))
}

#[cfg(test)]
mod tests;
