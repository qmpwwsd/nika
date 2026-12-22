//! The Windows side of the trusted chain. Every entry of the real path is opened itself (a
//! reparse point is not followed, and is refused), its owner and its DACL are read from the open
//! handle, and [`entry_verdict`] judges them. Whatever cannot be read is refused.
//!
//! This module compiles on every CI run but its tests run only on Windows.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr;

use ::windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use ::windows::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use ::windows::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce, INHERIT_ONLY_ACE,
    OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
};
use ::windows::Win32::Storage::FileSystem::{FILE_READ_ATTRIBUTES, READ_CONTROL};
use ::windows::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};

use super::Untrusted;
use super::ace::{
    AceFact, AceKind, EntryFacts, FILE_SWAP, FOLDER_SWAP, TRUSTED_SIDS, entry_verdict,
};
use crate::fsrules::{NameRules, is_network_path};
use crate::paths::real_path;
use crate::private_fs;
use crate::user::{Owner, win};

/// The bytes of a SID before its sub-authorities.
const SID_HEADER_BYTES: usize = 8;

/// The security descriptor `GetSecurityInfo` allocated, freed on drop.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    #[allow(
        unsafe_code,
        reason = "the descriptor GetSecurityInfo allocated is freed with LocalFree"
    )]
    fn drop(&mut self) {
        // SAFETY: the descriptor was allocated by `GetSecurityInfo`, is owned by this value and
        // is freed only here. A failed free leaks one small block, so the result is dropped.
        let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// Checks each entry of the real path of `path`, from the drive's root down.
///
/// The program's folder (`path` itself when it is a folder, else the folder of the file) and the
/// program are judged with [`FILE_SWAP`], not the other files in that folder; every folder above
/// with [`FOLDER_SWAP`].
pub(super) fn chain(path: &Path, owner: &Owner) -> Result<(), Untrusted> {
    let refused = || Untrusted::Folder(path.to_path_buf());
    let real = real_path(path).map_err(|_| refused())?;
    let local = real
        .to_str()
        .is_some_and(|text| !is_network_path(text, NameRules::HOST));
    // A Unix user id is nobody's here.
    let Owner::Sid(user) = owner else {
        return Err(refused());
    };
    if !local {
        return Err(refused());
    }
    let mut trusted = TRUSTED_SIDS.to_vec();
    trusted.push(user);

    let mut entries: Vec<&Path> = real.ancestors().collect();
    entries.reverse();
    // A leaf that cannot be opened is judged as a file, and refused when its turn comes.
    let leaf_is_folder = open(&real)
        .and_then(|leaf| private_fs::handle_info(&leaf))
        .is_ok_and(|info| private_fs::is_dir(&info));
    let strict_from = entries
        .len()
        .saturating_sub(if leaf_is_folder { 1 } else { 2 });
    for (depth, entry) in entries.iter().enumerate() {
        let swap = if depth >= strict_from {
            FILE_SWAP
        } else {
            FOLDER_SWAP
        };
        if !entry_trusted(entry, &trusted, swap).unwrap_or(false) {
            return Err(Untrusted::Folder(entry.to_path_buf()));
        }
    }
    Ok(())
}

/// The entry at `path` itself, opened for what the checks read.
fn open(path: &Path) -> io::Result<File> {
    private_fs::open_handle(path, (FILE_READ_ATTRIBUTES | READ_CONTROL).0)
}

/// Reads the facts of the entry at `path` for [`entry_verdict`]. The real path holds no reparse
/// point, so one is a swap since.
fn entry_trusted(path: &Path, trusted: &[&str], swap: u32) -> io::Result<bool> {
    let entry = open(path)?;
    let is_link = private_fs::is_link(&private_fs::handle_info(&entry)?);
    let (owner, aces) = security_of(&entry)?;
    let facts = EntryFacts {
        is_link,
        owner,
        aces,
    };
    Ok(entry_verdict(&facts, trusted, swap))
}

/// The owner of the open `file` and the entries of its DACL; `None` when it has no DACL. A
/// descriptor with no owner is an error.
#[allow(
    unsafe_code,
    reason = "GetSecurityInfo allocates a descriptor that the owner SID and the DACL point into"
)]
fn security_of(file: &File) -> io::Result<(String, Option<Vec<AceFact>>)> {
    let mut owner = PSID::default();
    let mut dacl: *mut ACL = ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the handle is borrowed from `file`, which stays open for the call and was opened
    // with READ_CONTROL, and the three out pointers are live.
    unsafe {
        GetSecurityInfo(
            HANDLE(file.as_raw_handle()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&raw mut owner),
            None,
            Some(&raw mut dacl),
            None,
            Some(&raw mut descriptor),
        )
    }
    .ok()?;
    // Frees the descriptor on every path below; `owner` and `dacl` point into it.
    let _descriptor = Descriptor(descriptor);
    // `sid_to_string` reads a valid SID, so a missing one ends here.
    if owner.0.is_null() {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    let owner = win::sid_to_string(owner)?;
    if dacl.is_null() {
        return Ok((owner, None));
    }
    // SAFETY: `dacl` is not null and points to an ACL inside the descriptor, which lives until
    // the end of this function.
    let count = unsafe { (*dacl).AceCount };
    let aces = (0..u32::from(count))
        .map(|index| ace_fact(dacl, index).unwrap_or_else(unknown_ace))
        .collect();
    Ok((owner, Some(aces)))
}

/// What an entry that cannot be read counts as.
fn unknown_ace() -> AceFact {
    AceFact {
        kind: AceKind::Unknown,
        sid: String::new(),
        mask: 0,
        inherit_only: false,
    }
}

/// Entry `index` of `dacl`, a valid ACL; `None` when its type is neither allow nor deny, or it
/// cannot be read.
#[allow(
    unsafe_code,
    reason = "GetAce gives a pointer into the ACL that is read as the structures of an ACE"
)]
fn ace_fact(dacl: *const ACL, index: u32) -> Option<AceFact> {
    let mut ace: *mut c_void = ptr::null_mut();
    // SAFETY: the caller's `dacl` is a valid ACL that outlives this call, and `ace` is a live
    // out pointer.
    unsafe { GetAce(dacl, index, &raw mut ace) }.ok()?;
    if ace.is_null() {
        return None;
    }
    // SAFETY: every ACE starts with a header, and ACEs are aligned to 4 bytes inside the ACL.
    let header = unsafe { ace.cast::<ACE_HEADER>().read() };
    let kind = match u32::from(header.AceType) {
        ACCESS_ALLOWED_ACE_TYPE => AceKind::Allow,
        ACCESS_DENIED_ACE_TYPE => AceKind::Deny,
        _ => return None,
    };
    // Both types have the layout of `ACCESS_ALLOWED_ACE`: header, mask, then the SID.
    let size = usize::from(header.AceSize);
    let sid_at = offset_of!(ACCESS_ALLOWED_ACE, SidStart);
    if size < sid_at + SID_HEADER_BYTES || size < size_of::<ACCESS_ALLOWED_ACE>() {
        return None;
    }
    let allowed = ace.cast::<ACCESS_ALLOWED_ACE>();
    // SAFETY: the ACE is at least as large as the structure, so the mask lies inside it.
    let mask = unsafe { (*allowed).Mask };
    // SAFETY: the SID starts at `SidStart`, inside the ACE as checked above.
    let sid = unsafe { (&raw mut (*allowed).SidStart) }.cast::<u8>();
    // SAFETY: the SID header is inside the ACE as checked above; its second byte counts the
    // sub-authorities.
    let sub_authorities = usize::from(unsafe { sid.add(1).read() });
    if size < sid_at + SID_HEADER_BYTES + sub_authorities * size_of::<u32>() {
        return None;
    }
    Some(AceFact {
        kind,
        sid: win::sid_to_string(PSID(sid.cast())).ok()?,
        mask,
        inherit_only: u32::from(header.AceFlags) & INHERIT_ONLY_ACE.0 != 0,
    })
}
