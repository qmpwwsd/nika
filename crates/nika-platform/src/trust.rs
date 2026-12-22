//! Whether a path can be handed to an agent: no other user can swap anything on the chain of
//! folders above it (S12).
//!
//! A path nika puts into an agent's env, argv or settings must not be one another user can swap
//! for something else. The check says so for the whole chain, from the root down.

use std::path::{Path, PathBuf};

use crate::user::Owner;

#[cfg(any(windows, test))]
mod ace;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

/// Why a path is not trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Untrusted {
    /// This folder, or the file itself, is the first one from the root that another user could
    /// swap: it belongs to someone else, gives others the right to change it, is a link, or
    /// cannot be read. The path is the real path of that entry, or the path asked for when it
    /// does not resolve (Windows: also for a network path or an owner that is no SID).
    Folder(PathBuf),
}

/// Checks that no other user can swap a folder from the root down to `path`, or `path` itself.
///
/// Unix: each entry belongs to `owner` or to root, and cannot be written by its group or by
/// anyone else; on Linux a folder that only the user's own primary group can also write to is
/// trusted, and only when `owner` is the user of this process (R-35). A file is never group- or
/// world-writable. A sticky world-writable folder such as `/tmp` is not trusted.
///
/// Windows: each entry is owned by `owner`, SYSTEM, Administrators or `TrustedInstaller`, is no
/// reparse point, has a DACL, and that DACL lets nobody else delete it, change its rights or
/// owner, or delete what is in it. The program's folder (`path` itself when it is a folder,
/// else the folder of the file) and the file must let nobody else add or write anything either:
/// that folder is first in an agent's `PATH`.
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
/// # Errors
///
/// [`Untrusted::Folder`] with the first entry from the root that is not trusted, or with `path`
/// when it does not resolve.
pub fn trusted_chain(path: &Path, owner: &Owner) -> Result<(), Untrusted> {
    #[cfg(unix)]
    {
        unix::chain(path, owner)
    }
    #[cfg(windows)]
    {
        windows::chain(path, owner)
    }
}

#[cfg(unix)]
mod unix {
    use std::fs::{self, Metadata};
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    use super::Untrusted;
    use crate::fsrules::folder_mode_verdict;
    use crate::project_fs::primary_gid;
    use crate::user::{Owner, current_owner};

    /// The bits of a mode that let the group or anyone else write.
    const GROUP_OR_WORLD_WRITE: u32 = 0o022;

    /// Checks each entry of the real path of `path`, from the root down.
    pub(super) fn chain(path: &Path, owner: &Owner) -> Result<(), Untrusted> {
        let real = fs::canonicalize(path).map_err(|_| Untrusted::Folder(path.to_path_buf()))?;
        // The group of this process says something about its own user only.
        let primary = current_owner()
            .ok()
            .filter(|me| me == owner)
            .and_then(|_| primary_gid());
        let mut so_far = PathBuf::new();
        for component in real.components() {
            so_far.push(component);
            let trusted = fs::symlink_metadata(&so_far)
                .is_ok_and(|meta| entry_trusted(&meta, owner, primary));
            if !trusted {
                return Err(Untrusted::Folder(so_far));
            }
        }
        Ok(())
    }

    /// The entry is not a link (the real path holds none, so one is a swap since), belongs to
    /// root or `owner`, and its mode lets no other user write it.
    fn entry_trusted(meta: &Metadata, owner: &Owner, primary_gid: Option<u32>) -> bool {
        !meta.file_type().is_symlink()
            && owned_by_root_or(meta.uid(), owner)
            && entry_is_closed(
                meta.is_dir(),
                meta.mode(),
                meta.gid(),
                primary_gid,
                cfg!(target_os = "linux"),
            )
    }

    /// A folder is judged by [`folder_mode_verdict`], which on Linux lets the user's primary
    /// group write; anything else by [`mode_is_closed`].
    fn entry_is_closed(
        is_folder: bool,
        mode: u32,
        gid: u32,
        primary_gid: Option<u32>,
        linux: bool,
    ) -> bool {
        if is_folder {
            folder_mode_verdict(mode, gid, primary_gid, linux, true).is_ok()
        } else {
            mode_is_closed(mode)
        }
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
        use super::{entry_is_closed, mode_is_closed};

        #[test]
        fn pos_linux_folder_that_only_the_primary_group_also_writes_is_closed() {
            for mode in [0o770, 0o720, 0o2775, 0o040_770] {
                assert!(
                    entry_is_closed(true, mode, 100, Some(100), true),
                    "mode {mode:o}"
                );
            }
        }

        #[test]
        fn neg_group_write_is_open_for_files_other_groups_no_group_and_other_os() {
            // A file is strict, whatever its group.
            assert!(!entry_is_closed(false, 0o770, 100, Some(100), true));
            // Another group, no group known (another owner asked), and macOS.
            assert!(!entry_is_closed(true, 0o770, 101, Some(100), true));
            assert!(!entry_is_closed(true, 0o770, 100, None, true));
            assert!(!entry_is_closed(true, 0o770, 100, Some(100), false));
            // World write is refused everywhere, sticky or not.
            for mode in [0o707, 0o702, 0o777, 0o1777] {
                assert!(
                    !entry_is_closed(true, mode, 100, Some(100), true),
                    "mode {mode:o}"
                );
            }
        }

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
