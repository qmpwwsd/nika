//! Whether a path can be handed to an agent: the chain of folders above it can be written by the
//! user and root only (S12).
//!
//! A path nika puts into an agent's env, argv or settings must not be one another user can swap
//! for something else. The check says so for the whole chain, from the root down.

use std::path::{Path, PathBuf};

use crate::user::Owner;

/// Why a path is not trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Untrusted {
    /// This folder, or the file itself, is the first one from the root that the user and root do
    /// not alone control: it belongs to someone else, can be written by its group or by anyone,
    /// is a link, or cannot be read. The path is the real path of that entry, or the path asked
    /// for when it does not resolve.
    Folder(PathBuf),
    /// This OS has no check yet (Windows: S11 is E2). Nothing is known about the path.
    NotChecked,
}

/// Checks that every folder from the root down to `path`, and `path` itself, belongs to `owner` or
/// to root and cannot be written by its group or by anyone else. A sticky world-writable folder
/// such as `/tmp` is not trusted.
///
/// The real path is checked: links are resolved first (`/var` is a link on macOS), and the answer
/// is about the entries of that real path only. A link in `path` is judged by its target, and the
/// folder that holds the link is not examined, so if someone else can write there they can swap
/// the link afterwards. Hand on the real path (`fs::canonicalize`), never the one passed in here,
/// and a path that holds no link is the one that was judged.
///
/// The check reads the folders at one moment; a folder swapped afterwards by a program of the
/// same user is outside what it can say (a single-user machine is assumed, rule 10).
///
/// Windows answers [`Untrusted::NotChecked`] for every path.
///
/// # Errors
///
/// [`Untrusted::Folder`] with the first entry from the root that is not trusted, or with `path`
/// when it does not resolve; [`Untrusted::NotChecked`] on Windows.
pub fn trusted_chain(path: &Path, owner: &Owner) -> Result<(), Untrusted> {
    #[cfg(unix)]
    {
        unix::chain(path, owner)
    }
    #[cfg(windows)]
    {
        let _ = (path, owner);
        Err(Untrusted::NotChecked)
    }
}

#[cfg(unix)]
mod unix {
    use std::fs::{self, Metadata};
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    use super::Untrusted;
    use crate::user::Owner;

    /// The bits of a mode that let the group or anyone else write.
    const GROUP_OR_WORLD_WRITE: u32 = 0o022;

    /// Checks each entry of the real path of `path`, from the root down.
    pub(super) fn chain(path: &Path, owner: &Owner) -> Result<(), Untrusted> {
        let real = fs::canonicalize(path).map_err(|_| Untrusted::Folder(path.to_path_buf()))?;
        let mut so_far = PathBuf::new();
        for component in real.components() {
            so_far.push(component);
            let trusted =
                fs::symlink_metadata(&so_far).is_ok_and(|meta| entry_trusted(&meta, owner));
            if !trusted {
                return Err(Untrusted::Folder(so_far));
            }
        }
        Ok(())
    }

    /// The entry is not a link (the real path holds none, so one is a swap since), belongs to
    /// root or `owner`, and cannot be written by its group or by anyone.
    fn entry_trusted(meta: &Metadata, owner: &Owner) -> bool {
        !meta.file_type().is_symlink()
            && owned_by_root_or(meta.uid(), owner)
            && mode_is_closed(meta.mode())
    }

    /// `uid` is root's, or the user id `owner` names. A Windows SID is nobody's on Unix.
    fn owned_by_root_or(uid: u32, owner: &Owner) -> bool {
        uid == 0 || *owner == Owner::Uid(uid)
    }

    /// No write bit is set for the group or for others, whatever else the mode holds (a sticky
    /// bit does not make a world-writable folder safe).
    fn mode_is_closed(mode: u32) -> bool {
        mode & GROUP_OR_WORLD_WRITE == 0
    }

    #[cfg(test)]
    mod tests {
        use super::mode_is_closed;

        #[test]
        fn pos_modes_without_group_or_world_write_are_closed() {
            for mode in [0o700, 0o755, 0o750, 0o644, 0o100_755, 0o040_700, 0o4755] {
                assert!(mode_is_closed(mode), "mode {mode:o}");
            }
        }

        #[test]
        fn neg_modes_with_group_or_world_write_are_open() {
            for mode in [0o770, 0o775, 0o757, 0o777, 0o1777, 0o020, 0o002, 0o100_666] {
                assert!(!mode_is_closed(mode), "mode {mode:o}");
            }
        }
    }
}
