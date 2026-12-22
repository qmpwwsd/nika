//! File-system objects the Windows tests need and std cannot make.

use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io;
use std::iter;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use ::windows::Win32::Foundation::{GENERIC_WRITE, HANDLE};
use ::windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
};
use ::windows::Win32::System::IO::DeviceIoControl;
use ::windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
use ::windows::Win32::System::SystemServices::IO_REPARSE_TAG_MOUNT_POINT;

/// Makes `link` a junction (a mount point) to the folder `target`, an absolute path. Unlike a
/// symbolic link it needs no right beyond writing the folder.
///
/// # Errors
///
/// The error of making or opening `link` or of the reparse call.
#[allow(
    unsafe_code,
    reason = "DeviceIoControl sets the reparse point from a buffer the caller owns"
)]
pub fn make_junction(link: &Path, target: &Path) -> io::Result<()> {
    let buffer = mount_point_buffer(target)?;
    let size = u32::try_from(buffer.len()).map_err(|_| too_long())?;
    fs::create_dir(link)?;
    let folder = OpenOptions::new()
        .access_mode(GENERIC_WRITE.0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(link)?;
    let mut returned = 0_u32;
    // SAFETY: the handle is borrowed from `folder`, which stays open for the call; `buffer` holds
    // `size` readable bytes and `returned` is a live out pointer; no output buffer and no
    // overlapped structure are given.
    unsafe {
        DeviceIoControl(
            HANDLE(folder.as_raw_handle()),
            FSCTL_SET_REPARSE_POINT,
            Some(buffer.as_ptr().cast::<c_void>()),
            size,
            None,
            0,
            Some(&raw mut returned),
            None,
        )
    }?;
    Ok(())
}

/// The `REPARSE_DATA_BUFFER` of a mount point: the tag, the data length, a reserved word, the
/// offset and length in bytes of the substitute name `\??\<target>` and of the print name
/// `<target>` (neither length counts its NUL), then both names, each NUL-terminated.
fn mount_point_buffer(target: &Path) -> io::Result<Vec<u8>> {
    let print: Vec<u16> = target.as_os_str().encode_wide().collect();
    let substitute: Vec<u16> = r"\??\"
        .encode_utf16()
        .chain(print.iter().copied())
        .collect();
    let bytes = |units: usize| u16::try_from(units * 2).map_err(|_| too_long());
    let (substitute_len, print_len) = (bytes(substitute.len())?, bytes(print.len())?);
    let names: Vec<u8> = substitute
        .into_iter()
        .chain(iter::once(0))
        .chain(print)
        .chain(iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    let data_len = u16::try_from(8 + names.len()).map_err(|_| too_long())?;

    let mut buffer = IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes().to_vec();
    for word in [
        data_len,
        0,
        0,
        substitute_len,
        substitute_len + 2,
        print_len,
    ] {
        buffer.extend(word.to_le_bytes());
    }
    buffer.extend(names);
    Ok(buffer)
}

fn too_long() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "junction target too long")
}
