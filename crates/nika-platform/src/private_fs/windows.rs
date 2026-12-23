//! The Windows side of the private file operations. Every open asks for the file itself and not
//! what a link leads to (`FILE_FLAG_OPEN_REPARSE_POINT`), and a reparse point is refused. The
//! owner is read from the open handle (`GetSecurityInfo`); a folder is made private with a
//! protected DACL that lets the user in and nobody else.
//!
//! This module compiles on every CI run but its tests run only on Windows.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::iter;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::thread;

use ::windows::Win32::Foundation::{GENERIC_WRITE, HANDLE, HLOCAL, LocalFree};
use ::windows::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetSecurityInfo, SE_FILE_OBJECT, SetSecurityInfo,
};
use ::windows::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAceEx, CONTAINER_INHERIT_ACE,
    DACL_SECURITY_INFORMATION, GetLengthSid, InitializeAcl, OBJECT_INHERIT_ACE,
    OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
};
use ::windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ALL_ACCESS, FILE_APPEND_DATA, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_TYPE_DISK, GetFileInformationByHandle, GetFileType,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, READ_CONTROL, WRITE_DAC,
};
use ::windows::core::PCWSTR;

use super::{FileId, FsError, replace_with_retry};
use crate::fsrules::owner_verdict;
use crate::user::{Owner, win};

/// Creates `path` and every missing parent.
///
/// A path that is already there, as a folder or not, is left for [`open_private_dir`] to judge.
pub(super) fn create_dir_all_private(path: &Path) -> Result<(), FsError> {
    match fs::create_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(e.into()),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// The handle names something on a disk, not a pipe or a device.
#[allow(unsafe_code, reason = "GetFileType only reads the handle's kind")]
pub(crate) fn is_disk(file: &File) -> bool {
    // SAFETY: the handle is borrowed from `file`, which stays open for the call.
    unsafe { GetFileType(HANDLE(file.as_raw_handle())) == FILE_TYPE_DISK }
}

/// Opens `path` itself (a link is not followed, a folder can be opened) with the access rights
/// `access`.
pub(crate) fn open_handle(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)
}

#[allow(
    unsafe_code,
    reason = "GetFileInformationByHandle fills a struct the caller owns"
)]
pub(crate) fn handle_info(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is borrowed from `file`, which stays open for the call, and `info` is a
    // live out struct.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &raw mut info) }?;
    Ok(info)
}

/// The handle names a link (a reparse point).
pub(crate) fn is_link(info: &BY_HANDLE_FILE_INFORMATION) -> bool {
    info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

/// The handle names a folder.
pub(crate) fn is_dir(info: &BY_HANDLE_FILE_INFORMATION) -> bool {
    info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0
}

/// Opens the folder at `path`, checks the handle (a folder, not a link, owned by `owner`) and
/// sets its DACL to the user only.
pub(super) fn open_private_dir(path: &Path, owner: &Owner) -> Result<File, FsError> {
    let dir = open_handle(path, (FILE_READ_ATTRIBUTES | READ_CONTROL | WRITE_DAC).0)?;
    let info = handle_info(&dir)?;
    if is_link(&info) {
        return Err(FsError::Link);
    }
    if !is_dir(&info) {
        return Err(FsError::NotADir);
    }
    check_file_owner(&dir, owner)?;
    grant_user_only(&dir, owner)?;
    Ok(dir)
}

/// Checks that the open `file` belongs to `owner`.
///
/// The owner is the SID itself, or, when `owner` is the user of this process, the SID that owns
/// the objects the process creates: for an elevated administrator that is the Administrators
/// group, not the user.
pub(super) fn check_file_owner(file: &File, owner: &Owner) -> Result<(), FsError> {
    let Owner::Sid(want) = owner else {
        return Err(FsError::ForeignOwner);
    };
    let have = owner_sid_of(file)?;
    // The token is read only as far as the answer needs it, so a file `want` owns passes even
    // when the token cannot be read.
    if have == *want {
        return Ok(());
    }
    let process_user = win::token_user_sid()?;
    let default_owner = if *want == process_user {
        win::token_default_owner_sid()?
    } else {
        String::new()
    };
    if owner_verdict(&have, want, &process_user, &default_owner) {
        Ok(())
    } else {
        Err(FsError::ForeignOwner)
    }
}

#[allow(
    unsafe_code,
    reason = "GetSecurityInfo allocates a descriptor that is read and freed here"
)]
fn owner_sid_of(file: &File) -> io::Result<String> {
    let mut owner = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the handle is borrowed from `file`, which stays open for the call and was opened
    // with READ_CONTROL, and both out pointers are live.
    unsafe {
        GetSecurityInfo(
            HANDLE(file.as_raw_handle()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&raw mut owner),
            None,
            None,
            None,
            Some(&raw mut descriptor),
        )
    }
    .ok()?;
    let sid = win::sid_to_string(owner);
    // SAFETY: the descriptor was allocated by the call above, the owner SID points into it and
    // has been copied out, and the descriptor is freed only here. A failed free leaks one small
    // block, so the result is dropped.
    let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    sid
}

fn grant_user_only(dir: &File, owner: &Owner) -> Result<(), FsError> {
    let Owner::Sid(text) = owner else {
        return Err(FsError::ForeignOwner);
    };
    Ok(with_sid(text, |sid| set_user_only_dacl(dir, sid))?)
}

/// Runs `f` with the SID that `text` names (a SID in its string form, `S-1-…`) and frees the SID
/// when `f` returns, so the `PSID` must not be kept past `f`.
#[allow(
    unsafe_code,
    reason = "a SID is made from its string form and freed after use"
)]
pub(crate) fn with_sid<T>(text: &str, f: impl FnOnce(PSID) -> io::Result<T>) -> io::Result<T> {
    let wide: Vec<u16> = text.encode_utf16().chain(iter::once(0)).collect();
    let mut sid = PSID::default();
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call, and `sid` is a
    // live out pointer.
    unsafe { ConvertStringSidToSidW(PCWSTR(wide.as_ptr()), &raw mut sid) }
        .map_err(io::Error::from)?;
    let result = f(sid);
    // SAFETY: the SID was allocated by the call above and is freed only here. A failed free
    // leaks one small block, so the result is dropped.
    let _ = unsafe { LocalFree(Some(HLOCAL(sid.0))) };
    result
}

/// Replaces the DACL of `dir` with one that gives `sid` all access, to the folder and to what is
/// created in it, and does not inherit from the parent.
#[allow(
    unsafe_code,
    reason = "the ACL is built in a buffer the caller owns and set through the folder's handle"
)]
fn set_user_only_dacl(dir: &File, sid: PSID) -> io::Result<()> {
    let acl = user_only_acl(sid)?;
    // SAFETY: the handle is borrowed from `dir`, which stays open for the call and was opened
    // with WRITE_DAC; `acl` holds a valid ACL and outlives the call.
    unsafe {
        SetSecurityInfo(
            HANDLE(dir.as_raw_handle()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(acl.as_ptr().cast::<ACL>()),
            None,
        )
    }
    .ok()?;
    Ok(())
}

/// An ACL with one entry, full access for `sid` inherited by files and folders below. The buffer
/// is made of 4-byte words because an ACL must be aligned to 4 bytes.
#[allow(
    unsafe_code,
    reason = "the ACL is initialised and filled in place with Win32 calls"
)]
pub(crate) fn user_only_acl(sid: PSID) -> io::Result<Vec<u32>> {
    // SAFETY: `sid` is a valid SID made by the caller.
    let sid_bytes = usize::try_from(unsafe { GetLengthSid(sid) })
        .map_err(|_| io::Error::other("SID too long"))?;
    // The header, one allowed-access entry (whose last word is the first word of the SID) and the
    // rest of the SID.
    let bytes = size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>() - size_of::<u32>() + sid_bytes;
    let words = bytes.div_ceil(4);
    let size = u32::try_from(words * 4).map_err(|_| io::Error::other("ACL too large"))?;
    let mut acl = vec![0_u32; words];
    let ptr = acl.as_mut_ptr().cast::<ACL>();
    // SAFETY: `ptr` points at `size` writable bytes, aligned to 4.
    unsafe { InitializeAcl(ptr, size, ACL_REVISION) }?;
    // SAFETY: the ACL was initialised above with room for this one entry, and `sid` is valid.
    unsafe {
        AddAccessAllowedAceEx(
            ptr,
            ACL_REVISION,
            CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE,
            FILE_ALL_ACCESS.0,
            sid,
        )
    }?;
    Ok(acl)
}

/// How many names the open `file` has (hard links).
pub(super) fn link_count(file: &File) -> Result<u64, FsError> {
    Ok(u64::from(handle_info(file)?.nNumberOfLinks))
}

/// An existing target of a write must be a regular file with one link, owned by `owner`; no
/// target is fine.
pub(super) fn check_target(path: &Path, owner: &Owner) -> Result<(), FsError> {
    let file = match open_handle(path, (FILE_READ_ATTRIBUTES | READ_CONTROL).0) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let info = handle_info(&file)?;
    if is_link(&info) {
        Err(FsError::Link)
    } else if is_dir(&info) || info.nNumberOfLinks != 1 {
        Err(FsError::NotRegular)
    } else {
        check_file_owner(&file, owner)
    }
}

/// Creates the new file `path`, never following a link and never reusing a name. It takes the
/// DACL of its folder (of a private folder: the user only). The handle may set another one, as a
/// project write does to keep the replaced file's. The handle shares nothing, so no other process
/// can open the file for its data until it is closed, with its final list set.
pub(super) fn create_temp(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        // `create_new` asks for `write`; the rights below take the place of the ones it means.
        .write(true)
        .access_mode(GENERIC_WRITE.0 | WRITE_DAC.0)
        .share_mode(0)
        .create_new(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
}

/// Renames `from` over `to`, again after a pause while another process holds one of them (a
/// held `from` gives a sharing violation, a held `to` an access denied), and does not return
/// before the rename is on disk.
pub(super) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    let mut failure = None;
    let renamed = replace_with_retry(
        &mut || {
            move_over(from, to).map_err(|e| {
                let code = e.raw_os_error().map_or(0, i32::cast_unsigned);
                failure = Some(e);
                code
            })
        },
        &mut thread::sleep,
    );
    renamed
        .map_err(|code| failure.unwrap_or_else(|| io::Error::from_raw_os_error(code.cast_signed())))
}

/// One rename of `from` over `to`.
#[allow(
    unsafe_code,
    reason = "MoveFileExW takes the two paths as raw pointers"
)]
fn move_over(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide_path(from)?, wide_path(to)?);
    // SAFETY: both are NUL-terminated UTF-16 strings that outlive the call.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }?;
    Ok(())
}

/// `path` as a NUL-terminated UTF-16 string; a path with a NUL in it is refused.
fn wide_path(path: &Path) -> io::Result<Vec<u16>> {
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    if units.contains(&0) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    Ok(units.into_iter().chain(iter::once(0)).collect())
}

/// The rename above is written through, and a folder handle cannot be flushed on Windows.
#[allow(
    clippy::unnecessary_wraps,
    reason = "same signature as the Unix side, where the folder is flushed"
)]
pub(super) fn sync_dir(_dir: &File) -> io::Result<()> {
    Ok(())
}

/// Opens the file at `path` for reading, itself and not what a link leads to, and checks the
/// handle: a regular file owned by `owner`. Gives the file and its size.
pub(super) fn open_for_read(path: &Path, owner: &Owner) -> Result<(File, u64), FsError> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)?;
    let info = handle_info(&file)?;
    if is_link(&info) {
        return Err(FsError::Link);
    }
    if is_dir(&info) {
        return Err(FsError::NotRegular);
    }
    check_file_owner(&file, owner)?;
    let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    Ok((file, size))
}

/// Opens the file at `path` to append to it (creating it), itself and not what a link leads to,
/// and checks the handle: a regular file with one link, owned by `owner`. A new file takes the
/// DACL of its folder, which is the user only.
pub(super) fn open_for_append(path: &Path, owner: &Owner) -> Result<File, FsError> {
    // Appending alone (no `FILE_WRITE_DATA`) sends every write to the end of the file; the other
    // two rights are what the checks below read.
    let file = OpenOptions::new()
        .access_mode((FILE_APPEND_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL).0)
        .append(true)
        .create(true)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)?;
    let info = handle_info(&file)?;
    if is_link(&info) {
        return Err(FsError::Link);
    }
    if is_dir(&info) || info.nNumberOfLinks != 1 {
        return Err(FsError::NotRegular);
    }
    check_file_owner(&file, owner)?;
    Ok(file)
}

/// The identity and the link count of whatever is at `path`, from one query of one handle:
/// refused when it is a link, which is not followed.
pub(super) fn identity_and_links(path: &Path) -> Result<(FileId, u64), FsError> {
    let file = open_handle(path, FILE_READ_ATTRIBUTES.0)?;
    let info = handle_info(&file)?;
    if is_link(&info) {
        return Err(FsError::Link);
    }
    Ok((id_of(&info), u64::from(info.nNumberOfLinks)))
}

/// The identity of the file an open handle names.
pub(super) fn identity_of_file(file: &File) -> Result<FileId, FsError> {
    Ok(id_of(&handle_info(file)?))
}

fn id_of(info: &BY_HANDLE_FILE_INFORMATION) -> FileId {
    FileId {
        device: u64::from(info.dwVolumeSerialNumber),
        index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    }
}
