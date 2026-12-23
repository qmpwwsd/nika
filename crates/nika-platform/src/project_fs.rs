//! Reads, listings and writes of a user's project (rules 9 and 11). An agent can write in the
//! project at the same time, so every folder from the root down is checked before a file is opened
//! or a byte is written, and checked again afterwards.
//!
//! A read or a listing that finds something else at the second check gives nothing. A written file
//! goes in through a temp file and a rename, and after the rename the target must still resolve
//! below the root, else the write is refused. Only the file nika wrote is then removed, and only
//! when it can be recognised; anything else at the target stays, and the written file may then be
//! outside. The file found there must be the one written.
//!
//! What differs between the OSes lives in `unix` and `windows`; the order of the steps is here.
//!
//! Over 400 lines: the reads, the listing and the write share one walk of the folders and its
//! rules, which are easier to hold side by side.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[cfg(any(windows, test))]
use crate::fsrules::key_text;
use crate::fsrules::{NameRules, check_built_path, check_rel_path, new_file_mode};
use crate::paths::real_path;
use crate::private_fs::{self, FsError};
use crate::user::Owner;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use self::unix as sys;
#[cfg(windows)]
use self::windows as sys;

/// The one check of an existing folder, which the backups make too.
pub(crate) use self::sys::check_folder;
/// The user's primary group on Unix, `None` on Windows.
pub(crate) use self::sys::primary_gid;

/// Takes the bytes of an open file, whose size at the open it is given.
type Content<'a> = dyn Fn(&fs::File, u64) -> Result<Vec<u8>, FsError> + 'a;

/// The step of a write that gives the temp file, by its open handle, the old file's permissions.
type SetAccess = dyn Fn(&fs::File, Option<&sys::Access>, u32) -> io::Result<()>;

/// What a file that is not there yet is made with.
///
/// An existing file keeps its permissions: on Unix its mode minus group and other write, on
/// Windows its DACL exactly as it was; entries its folder gives now are not added. The owner and
/// the integrity label are not copied. A Windows file with no DACL at all, open to everyone, is
/// replaced by one with the ACL of its folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewFile {
    /// Mode 0600 on Unix, the folder's ACL on Windows.
    Private,
    /// Mode 0644 on Unix, the folder's ACL on Windows.
    Shared,
}

/// The most entries [`ProjectRoot::list`] reads of one folder.
pub const LIST_READ_MAX: usize = 10_000;

/// What a name in a folder of a project is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    /// A file.
    File,
    /// A folder.
    Folder,
    /// A link, on Windows any reparse point, or anything that is neither a file nor a folder.
    Other,
}

/// The root folder of a project, checked and resolved, that reads and writes stay below.
#[derive(Debug, Clone)]
pub struct ProjectRoot {
    root: PathBuf,
    owner: Owner,
    primary_gid: Option<u32>,
}

impl ProjectRoot {
    /// Takes `root` as the folder writes go below: a folder itself (not a link), `owner`'s, that
    /// other users cannot write to. What is kept is its real path. A path that ends in a
    /// separator is judged as the folder it leads to on Unix, and as the link itself, which is
    /// refused, on Windows.
    ///
    /// # Errors
    ///
    /// [`FsError::Link`], [`FsError::NotADir`], [`FsError::ForeignOwner`],
    /// [`FsError::LooseMode`], [`FsError::BadName`] (Windows: a path that would be read as
    /// another, or that is not Unicode), or [`FsError::Io`] (a missing folder is `Io(NotFound)`).
    pub fn open(root: &Path, owner: &Owner) -> Result<Self, FsError> {
        // Before the path is touched: Windows contacts the host of a network path and offers
        // it the user's login. Windows reads only Unicode paths; Unix refuses nothing here.
        match root.to_str() {
            Some(given) => check_built_path(given, NameRules::HOST)?,
            None if cfg!(windows) => return Err(FsError::BadName),
            None => {}
        }
        let primary_gid = primary_gid();
        // The path as given, before `real_path` would follow a link at its end.
        check_folder(root, owner, primary_gid, true)?;
        let root = real_path(root)?;
        check_built_path(&root.to_string_lossy(), NameRules::HOST)?;
        Ok(Self {
            root,
            owner: owner.clone(),
            primary_gid,
        })
    }

    /// Reads the file `rel` (parts joined with `/`) below the root, at most `max` bytes. No link
    /// below the root is followed, the file is `owner`'s with one name, and no folder is made.
    ///
    /// The folders are checked from the root down, the file is opened and read, and the folders
    /// are checked again. Then one look at the path must find the open file, with one name. So a
    /// folder swapped for a link before the open and put back before that look gives
    /// [`FsError::Escaped`], and one swapped after the open and put back changes nothing. A
    /// folder above the root is not looked at again.
    ///
    /// What this cannot stop, on Unix: a program that can write the project lets the open reach a
    /// file outside (through a folder swapped for a link, or a hard link of that file at `rel`
    /// that is gone before the count), has real folders there for the second walk, and swaps a
    /// folder for a link again before the look at the path. The bytes are then those of that
    /// file, one of `owner`'s with one name. Windows also compares the path of the open file.
    ///
    /// # Errors
    ///
    /// [`FsError::BadName`] for `rel`; [`FsError::Link`], [`FsError::NotADir`],
    /// [`FsError::ForeignOwner`] or [`FsError::LooseMode`] for a folder; [`FsError::Link`],
    /// [`FsError::NotRegular`] or [`FsError::ForeignOwner`] for the file; [`FsError::TooLarge`];
    /// [`FsError::Escaped`] when the path no longer names the open file; [`FsError::Io`] otherwise
    /// (a missing part is `Io(NotFound)`).
    pub fn read(&self, rel: &str, max: u64) -> Result<Vec<u8>, FsError> {
        self.read_inner(rel, max, &|| {}, &|| {}, &|| {})
    }

    /// The first `max` bytes of the file `rel`, which may be of any size; with every check of
    /// [`Self::read`], and its errors but [`FsError::TooLarge`]. Nothing past `max` is read.
    ///
    /// # Errors
    ///
    /// As [`Self::read`].
    pub fn read_head(&self, rel: &str, max: u64) -> Result<Vec<u8>, FsError> {
        self.read_head_inner(rel, max, &|| {}, &|| {}, &|| {})
    }

    /// [`Self::read`] with three hooks where a test changes the project: `before_open` runs after
    /// the first check of the folders, `after_open` after the open, `after_look` after the look at
    /// the path.
    pub(crate) fn read_inner(
        &self,
        rel: &str,
        max: u64,
        before_open: &dyn Fn(),
        after_open: &dyn Fn(),
        after_look: &dyn Fn(),
    ) -> Result<Vec<u8>, FsError> {
        let whole = |file: &fs::File, len| private_fs::read_bounded(file, len, max);
        self.read_checked(rel, &whole, before_open, after_open, after_look)
    }

    /// [`Self::read_head`] with the hooks of [`Self::read_inner`].
    pub(crate) fn read_head_inner(
        &self,
        rel: &str,
        max: u64,
        before_open: &dyn Fn(),
        after_open: &dyn Fn(),
        after_look: &dyn Fn(),
    ) -> Result<Vec<u8>, FsError> {
        let head = |file: &fs::File, _| {
            let mut bytes = Vec::new();
            file.take(max).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        self.read_checked(rel, &head, before_open, after_open, after_look)
    }

    /// The one read of a file below the root: every check, with `content` taking the bytes of the
    /// open file, whose size at the open it is given.
    fn read_checked(
        &self,
        rel: &str,
        content: &Content<'_>,
        before_open: &dyn Fn(),
        after_open: &dyn Fn(),
        after_look: &dyn Fn(),
    ) -> Result<Vec<u8>, FsError> {
        let parts = check_rel_path(rel, NameRules::HOST)?;
        let Some((name, folders)) = parts.split_last() else {
            return Err(FsError::BadName);
        };
        let mut target = self.root.clone();
        target.extend(folders);
        target.push(name);
        check_built_path(&target.to_string_lossy(), NameRules::HOST)?;
        self.walk(folders, false)?;
        before_open();
        let (file, len) = sys::open_file(&target, &self.owner)?;
        if private_fs::link_count(&file)? != 1 {
            return Err(FsError::NotRegular);
        }
        after_open();
        let bytes = content(&file, len)?;
        self.walk(folders, false)?;
        // `file` stays open to here, so its identity cannot pass to another file. The path's
        // identity and link count come from one look: a second name would let the path be a hard
        // link to a file from outside, and could be gone again before a second look.
        let (found, names) = private_fs::identity_and_links(&target)?;
        after_look();
        if found != private_fs::identity_of_file(&file)?
            || names != 1
            || !sys::is_at(&file, &target)
        {
            return Err(FsError::Escaped);
        }
        Ok(bytes)
    }

    /// The names in the folder `rel` (parts joined with `/`) below the root, with what each is,
    /// sorted by name, the first `max`. A name that is not Unicode is left out.
    ///
    /// At most [`LIST_READ_MAX`] entries are read. In a folder that holds more, the answer is the
    /// first `max` by name of those the OS gave first, not of all.
    ///
    /// The folders are checked as [`Self::read`] checks them, before and after, and `rel` must be
    /// the same folder both times. What this cannot stop: a folder swapped for a link before the
    /// listing opens it and put back before the second check gives the names and kinds (never
    /// the content) of the folder the link leads to.
    ///
    /// # Errors
    ///
    /// [`FsError::BadName`] for `rel`; [`FsError::Link`], [`FsError::NotADir`],
    /// [`FsError::ForeignOwner`] or [`FsError::LooseMode`] for a folder; [`FsError::Escaped`]
    /// when `rel` became another folder; [`FsError::Io`] otherwise (a missing part is
    /// `Io(NotFound)`).
    pub fn list(&self, rel: &str, max: usize) -> Result<Vec<(String, NodeKind)>, FsError> {
        self.list_inner(rel, max, LIST_READ_MAX, &|| {}, &|| {})
    }

    /// [`Self::list`] reading at most `bound` entries, with two hooks where a test swaps a
    /// folder: `before_list` runs after the first check of the folders, `after_list` after the
    /// entries are read.
    pub(crate) fn list_inner(
        &self,
        rel: &str,
        max: usize,
        bound: usize,
        before_list: &dyn Fn(),
        after_list: &dyn Fn(),
    ) -> Result<Vec<(String, NodeKind)>, FsError> {
        let parts = check_rel_path(rel, NameRules::HOST)?;
        let mut target = self.root.clone();
        target.extend(&parts);
        check_built_path(&target.to_string_lossy(), NameRules::HOST)?;
        self.walk(&parts, false)?;
        before_list();
        let listed = private_fs::file_identity(&target)?;
        let mut entries = read_entries(&target, bound)?;
        after_list();
        self.walk(&parts, false)?;
        if private_fs::file_identity(&target)? != listed {
            return Err(FsError::Escaped);
        }
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        entries.truncate(max);
        Ok(entries)
    }

    /// Writes `bytes` to `rel` (parts joined with `/`) below the root, so that a reader sees the
    /// old content or the new, never a mix, and gives back the file's path below the real root.
    /// Missing folders are made with mode 0755.
    ///
    /// No backup is taken: the caller does that first, with the bytes of [`Self::read`] given to
    /// `backup::backup_bytes`, and writes nothing when either fails.
    ///
    /// A change that someone else makes to the old file's mode or DACL between the read of it and
    /// the rename is lost. When the rename fails and the old DACL denies delete, a temp file with
    /// the new bytes and that DACL can stay beside the old file.
    ///
    /// # Errors
    ///
    /// [`FsError::BadName`] for `rel`; [`FsError::Link`], [`FsError::NotADir`],
    /// [`FsError::ForeignOwner`] or [`FsError::LooseMode`] for a folder; [`FsError::Link`],
    /// [`FsError::NotRegular`] or [`FsError::ForeignOwner`] for an existing target;
    /// [`FsError::Escaped`] when the written file did not stay below the root, or when the file
    /// at the target is not the one written or cannot be told apart. Only the file nika wrote is
    /// removed, and only when it can be recognised; anything else at the target stays, and the
    /// written file may then be outside the root. [`FsError::Exists`] or [`FsError::Io`]
    /// otherwise, also when the old file's permissions cannot be read or given to the new one,
    /// and then the old file stays; `Io` can also come after the new content has landed, when
    /// only the flush of the folder failed.
    pub fn write(&self, rel: &str, bytes: &[u8], new: NewFile) -> Result<PathBuf, FsError> {
        self.write_inner(rel, bytes, new, &|| {}, &|| {})
    }

    /// [`Self::write`] with two hooks where a test swaps a folder: `before_temp` runs after the
    /// checks and before the temp file, `before_check` after the rename and before the checks of
    /// what was written.
    pub(crate) fn write_inner(
        &self,
        rel: &str,
        bytes: &[u8],
        new: NewFile,
        before_temp: &dyn Fn(),
        before_check: &dyn Fn(),
    ) -> Result<PathBuf, FsError> {
        self.write_with(rel, bytes, new, before_temp, before_check, &sys::set_access)
    }

    /// [`Self::write_inner`] with the step that gives the temp file its permissions, which a
    /// test makes fail.
    pub(crate) fn write_with(
        &self,
        rel: &str,
        bytes: &[u8],
        new: NewFile,
        before_temp: &dyn Fn(),
        before_check: &dyn Fn(),
        set_access: &SetAccess,
    ) -> Result<PathBuf, FsError> {
        let parts = check_rel_path(rel, NameRules::HOST)?;
        // `split` always gives one part, and the check refuses an empty one.
        let Some((name, folders)) = parts.split_last() else {
            return Err(FsError::BadName);
        };
        let mut dir = self.root.clone();
        dir.extend(folders);
        let target = dir.join(name);
        // The temp file's path is the longest of the write: refuse it before anything is made.
        for path in [&target, &dir.join(private_fs::temp_name(name, 0))] {
            check_built_path(&path.to_string_lossy(), NameRules::HOST)?;
        }
        self.walk(folders, true)?;
        private_fs::check_target(&target, &self.owner)?;
        let mode = new_file_mode(sys::existing_mode(&target)?, new == NewFile::Private);
        // Read before the temp file is made: what cannot be read refuses the write.
        let access = sys::existing_access(&target)?;
        before_temp();
        let mut flushed = Ok(());
        // Which file nika wrote, read from the temp file's handle.
        let mut written = None;
        private_fs::write_temp_then(
            &dir,
            name,
            bytes,
            private_fs::random_suffix,
            // Before the bytes are written: they are never in a file with another list.
            |file| set_access(file, access.as_ref(), mode),
            |temp, identity| {
                written = identity;
                private_fs::replace(temp, &target)?;
                // Kept for later: the check below runs whether or not the flush worked.
                flushed = sys::sync_folder(&dir);
                Ok(())
            },
        )?;
        before_check();
        sys::remove_unless_inside(&self.root, &target, &self.owner, written)?;
        // Last, after the path was judged: a swap that was undone again leaves real folders and
        // another file at `target`. It is not nika's, so it stays.
        match (written, private_fs::file_identity(&target)) {
            (Some(written), Ok(found)) if written == found => {}
            _ => return Err(FsError::Escaped),
        }
        flushed?;
        Ok(target)
    }

    /// Checks every folder from the root down through `folders`, making those that are not there
    /// when `make` is set.
    fn walk(&self, folders: &[&str], make: bool) -> Result<(), FsError> {
        let check = |dir: &Path| check_folder(dir, &self.owner, self.primary_gid, true);
        let mut dir = self.root.clone();
        check(&dir)?;
        for part in folders {
            dir.push(part);
            match check(&dir) {
                Err(FsError::Io(io::ErrorKind::NotFound)) if make => {
                    sys::create_folder(&dir)?;
                    check(&dir)?;
                }
                checked => checked?,
            }
        }
        Ok(())
    }
}

/// The first `bound` entries the OS gives of the folder `dir`, without those whose name is not
/// Unicode or that are gone again.
fn read_entries(dir: &Path, bound: usize) -> Result<Vec<(String, NodeKind)>, FsError> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)?.take(bound) {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        match sys::node_kind(&entry) {
            Ok(kind) => entries.push((name, kind)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(entries)
}

/// Whether the path `real`, as Windows gives it for an open handle, is below the folder `root`.
/// Both may carry the verbatim prefix, and case does not count.
#[cfg(any(windows, test))]
fn is_below(real: &str, root: &str) -> bool {
    let root = key_text(root, NameRules::Windows);
    // A drive's root ends in the separator, every other folder does not.
    key_text(real, NameRules::Windows)
        .strip_prefix(root.trim_end_matches('\\'))
        .and_then(|rest| rest.strip_prefix('\\'))
        .is_some_and(|below| !below.is_empty())
}

#[cfg(test)]
mod tests;
