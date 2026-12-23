//! The Windows side of the project reads, listings and writes. A folder is judged on its own
//! handle (a reparse point is refused, the owner is read from it); a new file takes the ACL of
//! its folder and a replaced one keeps its DACL; what was written is judged by the path of its
//! handle.
//!
//! This module compiles on every CI run but its tests run only on Windows.
//!
//! Over 400 lines: the folder checks, the access lists and the judging of a written file share
//! the handle helpers and the imports.

use std::ffi::c_void;
use std::fs::{self, DirEntry, File};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr;
use std::slice;

use ::windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE};
use ::windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetKernelObjectSecurity, GetSecurityDescriptorControl,
    GetSecurityDescriptorDacl, InitializeSecurityDescriptor, PSECURITY_DESCRIPTOR,
    SE_DACL_AUTO_INHERIT_REQ, SE_DACL_AUTO_INHERITED, SE_DACL_PROTECTED, SECURITY_DESCRIPTOR,
    SECURITY_DESCRIPTOR_CONTROL, SetKernelObjectSecurity, SetSecurityDescriptorControl,
    SetSecurityDescriptorDacl,
};
use ::windows::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_NAME_NORMALIZED,
    FILE_READ_ATTRIBUTES, FileDispositionInfo, GetFinalPathNameByHandleW, READ_CONTROL,
    SetFileInformationByHandle,
};
use ::windows::core::BOOL;

use super::{NodeKind, is_below};
use crate::fsrules::{NameRules, key_text};
use crate::private_fs::{self, FileId, FsError};
use crate::user::Owner;

/// How often the final path is asked for while its length grows.
const FINAL_PATH_TRIES: u32 = 4;

/// The most UTF-16 units a Windows path can have.
const MAX_FINAL_PATH_UNITS: usize = 32_768;

/// The revision a security descriptor is initialised with (`SECURITY_DESCRIPTOR_REVISION`).
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

/// How often the stored descriptor is read while its size grows.
const DESCRIPTOR_TRIES: u32 = 3;

/// Windows has no primary group in the sense of the folder rules.
pub(crate) fn primary_gid() -> Option<u32> {
    None
}

/// `path` is a folder itself (not a reparse point) and `owner`'s. Modes and groups are Unix
/// rules, so the last two arguments are not read.
pub(crate) fn check_folder(
    path: &Path,
    owner: &Owner,
    _primary_gid: Option<u32>,
    _project: bool,
) -> Result<(), FsError> {
    let dir = private_fs::open_handle(path, (FILE_READ_ATTRIBUTES | READ_CONTROL).0)?;
    let info = private_fs::handle_info(&dir)?;
    if private_fs::is_link(&info) {
        return Err(FsError::Link);
    }
    if !private_fs::is_dir(&info) {
        return Err(FsError::NotADir);
    }
    private_fs::check_file_owner(&dir, owner)
}

/// Makes the folder `path`. One that someone else made a moment ago is left for the check to
/// judge.
pub(super) fn create_folder(path: &Path) -> Result<(), FsError> {
    match fs::create_dir(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(e.into()),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// Opens the file at `path` to read it, as [`private_fs::open_for_read`] does; the handle must
/// also be on a disk, not a pipe or a device.
pub(super) fn open_file(path: &Path, owner: &Owner) -> Result<(File, u64), FsError> {
    let (file, len) = private_fs::open_for_read(path, owner)?;
    if !private_fs::is_disk(&file) {
        return Err(FsError::NotRegular);
    }
    Ok((file, len))
}

/// Windows gives for the open `file` the path `path`, case aside: no junction stood on the way
/// to the file that was opened.
pub(super) fn is_at(file: &File, path: &Path) -> bool {
    let (Some(real), Some(asked)) = (final_path(file), path.to_str()) else {
        return false;
    };
    key_text(&real, NameRules::Windows) == key_text(asked, NameRules::Windows)
}

/// What the entry itself is; a reparse point of any kind is [`NodeKind::Other`].
pub(super) fn node_kind(entry: &DirEntry) -> io::Result<NodeKind> {
    // Read from the listing, and a link is not followed.
    let meta = entry.metadata()?;
    Ok(
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            NodeKind::Other
        } else if meta.is_file() {
            NodeKind::File
        } else if meta.is_dir() {
            NodeKind::Folder
        } else {
            NodeKind::Other
        },
    )
}

/// A file has no mode here.
#[allow(
    clippy::unnecessary_wraps,
    reason = "same signature as the Unix side, which reads the mode"
)]
pub(super) fn existing_mode(_path: &Path) -> Result<Option<u32>, FsError> {
    Ok(None)
}

/// What a replaced file keeps: its DACL. The owner and the integrity label are not read.
pub(crate) struct Access {
    /// The ACL's bytes as 4-byte words (an ACL is aligned to 4). `None` is a file with no DACL
    /// at all, which everyone may do anything with.
    dacl: Option<Vec<u32>>,
    /// The DACL's bits `SE_DACL_PROTECTED` and `SE_DACL_AUTO_INHERITED`.
    control: SECURITY_DESCRIPTOR_CONTROL,
}

/// The DACL of the file at `target`, `None` when there is no file. A DACL that cannot be read is
/// an error, never a missing one.
pub(super) fn existing_access(target: &Path) -> Result<Option<Access>, FsError> {
    let file = match private_fs::open_handle(target, (FILE_READ_ATTRIBUTES | READ_CONTROL).0) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    // A link put there since the check has a list of its own, which says nothing of a file.
    if private_fs::is_link(&private_fs::handle_info(&file)?) {
        return Err(FsError::Link);
    }
    Ok(Some(access_of(&file)?))
}

/// The DACL of the open `file`, which was opened with `READ_CONTROL`, as it is stored.
fn access_of(file: &File) -> io::Result<Access> {
    copy_access(&mut stored_descriptor(file)?)
}

/// The security descriptor of the open `file` with its DACL, self-relative and as it is stored,
/// in 8-byte words so that it is aligned. `GetSecurityInfo` is not used for this: what it hands
/// back for a list without `SE_DACL_AUTO_INHERITED` may be converted, and say "protected" of one
/// that is not.
#[allow(
    unsafe_code,
    reason = "GetKernelObjectSecurity fills a buffer the caller owns"
)]
fn stored_descriptor(file: &File) -> io::Result<Vec<u64>> {
    let handle = HANDLE(file.as_raw_handle());
    let mut needed = 0_u32;
    // SAFETY: the handle is borrowed from `file`, which stays open for the call and was opened
    // with READ_CONTROL; no buffer is given, and `needed` is live.
    let sized = unsafe {
        GetKernelObjectSecurity(
            handle,
            DACL_SECURITY_INFORMATION.0,
            None,
            0,
            &raw mut needed,
        )
    };
    match sized {
        Err(e) if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
        Err(e) => return Err(e.into()),
        // No descriptor fits in no bytes.
        Ok(()) => return Err(io::Error::from(io::ErrorKind::InvalidData)),
    }
    // The list can be replaced by a longer one between two calls, so the loop is bounded.
    for _ in 0..DESCRIPTOR_TRIES {
        let length = needed;
        let words = usize::try_from(length)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?
            .div_ceil(size_of::<u64>());
        let mut buffer = vec![0_u64; words];
        let pointer = PSECURITY_DESCRIPTOR(buffer.as_mut_ptr().cast::<c_void>());
        // SAFETY: the handle is as above, `buffer` holds at least `length` writable bytes, and
        // `needed` is live.
        let read = unsafe {
            GetKernelObjectSecurity(
                handle,
                DACL_SECURITY_INFORMATION.0,
                Some(pointer),
                length,
                &raw mut needed,
            )
        };
        match read {
            Ok(()) => return Ok(buffer),
            Err(e) if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(io::Error::other("the access list kept growing"))
}

/// Copies what [`Access`] keeps out of `stored`, which [`stored_descriptor`] filled.
#[allow(
    unsafe_code,
    reason = "the descriptor and its ACL are read through raw pointers"
)]
fn copy_access(stored: &mut [u64]) -> io::Result<Access> {
    let descriptor = PSECURITY_DESCRIPTOR(stored.as_mut_ptr().cast::<c_void>());
    let mut bits = 0_u16;
    let mut revision = 0_u32;
    // SAFETY: `descriptor` is the self-relative descriptor in `stored`, which outlives every use
    // of it here, and both out pointers are live.
    unsafe { GetSecurityDescriptorControl(descriptor, &raw mut bits, &raw mut revision) }?;
    let control = SECURITY_DESCRIPTOR_CONTROL(bits) & (SE_DACL_PROTECTED | SE_DACL_AUTO_INHERITED);
    let mut present = BOOL::default();
    let mut defaulted = BOOL::default();
    let mut acl: *mut ACL = ptr::null_mut();
    // SAFETY: `descriptor` is as above, and the three out pointers are live.
    unsafe {
        GetSecurityDescriptorDacl(
            descriptor,
            &raw mut present,
            &raw mut acl,
            &raw mut defaulted,
        )
    }?;
    // A list that is not there and a null list are both open to everyone.
    if !present.as_bool() || acl.is_null() {
        return Ok(Access {
            dacl: None,
            control,
        });
    }
    // SAFETY: `acl` is not null and points into the live descriptor; an ACL starts with its
    // header.
    let size = usize::from(unsafe { (*acl).AclSize });
    if !size.is_multiple_of(size_of::<u32>()) {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    // SAFETY: an ACL is `AclSize` bytes long, all inside the live descriptor.
    let bytes = unsafe { slice::from_raw_parts(acl.cast::<u8>(), size) };
    let words = bytes.as_chunks().0.iter();
    Ok(Access {
        dacl: Some(words.map(|word| u32::from_ne_bytes(*word)).collect()),
        control,
    })
}

/// Gives the open `file`, which was opened with `WRITE_DAC`, exactly the old file's DACL: what
/// the folder gives now is not merged in. With no old file, or an old one without a DACL, the file
/// keeps the ACL it has from its folder.
#[allow(
    unsafe_code,
    reason = "a security descriptor is built over an ACL the caller owns and set through a handle"
)]
pub(super) fn set_access(file: &File, access: Option<&Access>, _mode: u32) -> io::Result<()> {
    let Some(Access {
        dacl: Some(dacl),
        control,
    }) = access
    else {
        return Ok(());
    };
    let mut descriptor = SECURITY_DESCRIPTOR::default();
    let pointer = PSECURITY_DESCRIPTOR((&raw mut descriptor).cast::<c_void>());
    // SAFETY: `pointer` points at a live, writable `SECURITY_DESCRIPTOR`.
    unsafe { InitializeSecurityDescriptor(pointer, SECURITY_DESCRIPTOR_REVISION) }?;
    // SAFETY: the descriptor was initialised above; `dacl` holds a whole ACL, aligned to 4, and
    // outlives the descriptor, which only points at it.
    unsafe { SetSecurityDescriptorDacl(pointer, true, Some(dacl.as_ptr().cast::<ACL>()), false) }?;
    // The flag that says the list was inherited is kept only when its request bit is set too.
    let request = if control.contains(SE_DACL_AUTO_INHERITED) {
        SE_DACL_AUTO_INHERIT_REQ
    } else {
        SECURITY_DESCRIPTOR_CONTROL(0)
    };
    let kept = SE_DACL_PROTECTED | SE_DACL_AUTO_INHERITED | SE_DACL_AUTO_INHERIT_REQ;
    // SAFETY: the descriptor was initialised above.
    unsafe { SetSecurityDescriptorControl(pointer, kept, *control | request) }?;
    // SAFETY: the handle is borrowed from `file`, which stays open for the call and was opened
    // with WRITE_DAC; the descriptor and its ACL are live.
    unsafe {
        SetKernelObjectSecurity(
            HANDLE(file.as_raw_handle()),
            DACL_SECURITY_INFORMATION,
            pointer,
        )
    }?;
    Ok(())
}

/// The rename is written through, and a folder cannot be flushed on Windows.
#[allow(
    clippy::unnecessary_wraps,
    reason = "same signature as the Unix side, where the folder is flushed"
)]
pub(super) fn sync_folder(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// `Ok` when the file at `target` is below `root`: it is no link, the path Windows gives for
/// its handle is below the root's, and every folder from the root down passes [`check_folder`]
/// again. Else the answer is [`FsError::Escaped`], and what is at `target` is deleted, through a
/// handle of its own, only when it is the file nika wrote (`written`). A link, a folder, another
/// file or an identity that cannot be read stays.
///
/// The first handle asks for the attributes only, so that a scanner that holds a new file for a
/// moment does not fail a good write; `DELETE` is asked for only once the file is judged
/// outside.
pub(super) fn remove_unless_inside(
    root: &Path,
    target: &Path,
    owner: &Owner,
    written: Option<FileId>,
) -> Result<(), FsError> {
    // A target that cannot be opened is outside, and there is no handle to delete it by.
    let Ok(seen) = private_fs::open_handle(target, FILE_READ_ATTRIBUTES.0) else {
        return Err(FsError::Escaped);
    };
    if is_inside(&seen, root, target, owner) {
        return Ok(());
    }
    if let Some(written) = written {
        // Best effort: the refusal is what the caller must see.
        let _ = delete_same_file(target, written);
    }
    Err(FsError::Escaped)
}

/// Judges the open file `seen`, which was opened at `target`. Whatever cannot be read counts as
/// outside.
fn is_inside(seen: &File, root: &Path, target: &Path, owner: &Owner) -> bool {
    // A handle on a link gives the link's own path, which says nothing of where it leads.
    if private_fs::handle_info(seen).map_or(true, |info| private_fs::is_link(&info)) {
        return false;
    }
    let (Some(real), Some(root_text)) = (final_path(seen), root.to_str()) else {
        return false;
    };
    let Some(below) = target.strip_prefix(root).ok().and_then(Path::parent) else {
        return false;
    };
    let is_folder = |dir: &Path| check_folder(dir, owner, None, true).is_ok();
    let mut dir = root.to_path_buf();
    is_below(&real, root_text)
        && is_folder(&dir)
        && below.components().all(|part| {
            dir.push(part);
            is_folder(&dir)
        })
}

/// The path of the open `file` with its links resolved, `\\?\` prefix included. `None` when
/// Windows gives none or it is not Unicode.
#[allow(
    unsafe_code,
    reason = "GetFinalPathNameByHandleW fills a buffer the caller owns"
)]
fn final_path(file: &File) -> Option<String> {
    let mut buffer = vec![0_u16; 260];
    // A buffer that is too small is answered with the size needed. The path can be renamed to a
    // longer one before the next call, so the loop is bounded.
    for _ in 0..FINAL_PATH_TRIES {
        // SAFETY: the handle is borrowed from `file`, which stays open for the call, and the
        // binding passes `buffer`'s pointer with its own length.
        let length = unsafe {
            GetFinalPathNameByHandleW(
                HANDLE(file.as_raw_handle()),
                &mut buffer,
                FILE_NAME_NORMALIZED,
            )
        };
        let length = usize::try_from(length).ok()?;
        if length == 0 {
            return None;
        }
        if length < buffer.len() {
            return String::from_utf16(buffer.get(..length)?).ok();
        }
        if length > MAX_FINAL_PATH_UNITS {
            return None;
        }
        buffer.resize(length, 0);
    }
    None
}

/// Deletes the file at `target` through a handle with `DELETE` access, only when that handle
/// names the file `written` and is not a folder. A junction put there is another file and
/// stays.
#[allow(
    unsafe_code,
    reason = "SetFileInformationByHandle reads a struct the caller owns"
)]
fn delete_same_file(target: &Path, written: FileId) -> Result<(), FsError> {
    let file = private_fs::open_handle(target, (DELETE | FILE_READ_ATTRIBUTES).0)?;
    let info = private_fs::handle_info(&file)?;
    let folder = private_fs::is_dir(&info) && !private_fs::is_link(&info);
    if folder || private_fs::identity_of_file(&file)? != written {
        return Err(FsError::Escaped);
    }
    let disposition = FILE_DISPOSITION_INFO {
        DeleteFile: true.into(),
    };
    let size = u32::try_from(size_of::<FILE_DISPOSITION_INFO>())
        .map_err(|_| FsError::Io(io::ErrorKind::InvalidInput))?;
    // SAFETY: the handle is borrowed from `file`, which stays open for the call and was opened
    // with DELETE; `disposition` is a live struct of the class named and `size` is its size.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            (&raw const disposition).cast(),
            size,
        )
    }
    .map_err(io::Error::from)?;
    Ok(())
}
