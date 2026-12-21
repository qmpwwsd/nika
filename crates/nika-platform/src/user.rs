//! Who the current user is, as the OS names the owner of a file.

use std::io;

/// The owner of a file or the user behind a peer: a user id on Unix, a SID on Windows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Owner {
    /// A Unix user id.
    Uid(u32),
    /// A Windows security identifier in its string form, such as `S-1-5-21-…`.
    Sid(String),
}

/// The user this process runs as: the effective user id on Unix, the user SID of the process
/// token on Windows.
///
/// # Errors
///
/// Returns the OS error when the process token cannot be read (Windows). Never fails on Unix.
pub fn current_owner() -> Result<Owner, io::Error> {
    #[cfg(unix)]
    {
        Ok(Owner::Uid(effective_uid()))
    }
    #[cfg(windows)]
    {
        win::token_user_sid().map(Owner::Sid)
    }
}

/// The account name the passwd database gives the real user id of this process: what `USER` and
/// `LOGNAME` have to say to match this user.
///
/// `None` when the database has no entry for the id, the name is empty or is not UTF-8, or the
/// lookup fails: a name that cannot be read is a name that cannot vouch for anything.
#[cfg(unix)]
#[must_use]
pub fn account_name() -> Option<String> {
    name_of(real_uid(), PASSWD_BUF_START)
}

/// The size the buffer of a passwd lookup starts with.
#[cfg(unix)]
const PASSWD_BUF_START: usize = 1024;

/// The size the buffer of a passwd lookup may grow to: far more than any entry needs.
#[cfg(unix)]
const PASSWD_BUF_MAX: usize = 1 << 20;

/// The real user id: who started this process, as opposed to the effective id it acts as.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "std has no call for the real user id, which names the account in the passwd database"
)]
fn real_uid() -> libc::uid_t {
    // SAFETY: `getuid` takes no arguments, touches no memory of ours and cannot fail.
    unsafe { libc::getuid() }
}

/// The name of user `uid` in the passwd database, looked up with a buffer that starts at `start`
/// bytes and doubles while the system says it is too small, up to [`PASSWD_BUF_MAX`].
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "getpwuid_r fills a caller-owned passwd record and buffer, then read through the record"
)]
fn name_of(uid: libc::uid_t, start: usize) -> Option<String> {
    use std::ffi::CStr;
    use std::mem::MaybeUninit;

    let mut len = start.max(1);
    loop {
        let mut buf: Vec<libc::c_char> = vec![0; len];
        let mut record = MaybeUninit::<libc::passwd>::uninit();
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: `record` and `found` are live out pointers, and `buf` is writable for the
        // `len` bytes given; the call keeps none of them after it returns.
        let code = unsafe {
            libc::getpwuid_r(
                uid,
                record.as_mut_ptr(),
                buf.as_mut_ptr(),
                buf.len(),
                &raw mut found,
            )
        };
        if code == libc::ERANGE && len < PASSWD_BUF_MAX {
            len = len.saturating_mul(2).min(PASSWD_BUF_MAX);
            continue;
        }
        if code != 0 || found.is_null() {
            return None;
        }
        // SAFETY: the call succeeded and found an entry, so `record` is filled and its `pw_name`
        // points to a NUL-terminated string inside `buf`, which is alive and unchanged here.
        let name = unsafe { CStr::from_ptr((*record.as_ptr()).pw_name) };
        return name
            .to_str()
            .ok()
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
    }
}

/// The effective user id: the owner of every file this process creates.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "std has no call for the effective user id, and it is the owner of every file the process creates"
)]
fn effective_uid() -> u32 {
    // SAFETY: `geteuid` takes no arguments, touches no memory of ours and cannot fail.
    unsafe { libc::geteuid() }
}

/// Reads SIDs from the process token.
#[cfg(windows)]
pub(crate) mod win {
    use std::ffi::c_void;
    use std::io;

    use ::windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use ::windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use ::windows::Win32::Security::{
        GetTokenInformation, PSID, TOKEN_INFORMATION_CLASS, TOKEN_OWNER, TOKEN_QUERY, TOKEN_USER,
        TokenOwner, TokenUser,
    };
    use ::windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use ::windows::core::PWSTR;

    /// Which SID of the token to read.
    #[derive(Clone, Copy)]
    pub(crate) enum Which {
        /// The user the process runs as.
        User,
        /// The owner new objects get: the user, or the Administrators group for an elevated
        /// administrator.
        DefaultOwner,
    }

    /// The SID of the user the process runs as.
    pub(crate) fn token_user_sid() -> io::Result<String> {
        token_sid(Which::User)
    }

    /// The SID that owns the objects this process creates.
    pub(crate) fn token_default_owner_sid() -> io::Result<String> {
        token_sid(Which::DefaultOwner)
    }

    #[allow(
        unsafe_code,
        reason = "the process token is opened and closed through Win32 calls"
    )]
    fn token_sid(which: Which) -> io::Result<String> {
        let mut token = HANDLE::default();
        // SAFETY: `GetCurrentProcess` returns a pseudo handle that needs no closing, and
        // `token` is a live out pointer.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }?;
        let sid = sid_of_token(token, which);
        // SAFETY: `token` was opened above and is closed only here. A failed close leaks one
        // handle and changes nothing else, so the result is dropped.
        let _ = unsafe { CloseHandle(token) };
        sid
    }

    #[allow(
        unsafe_code,
        reason = "GetTokenInformation fills a caller-owned buffer that is then read through a cast"
    )]
    pub(crate) fn sid_of_token(token: HANDLE, which: Which) -> io::Result<String> {
        let class: TOKEN_INFORMATION_CLASS = match which {
            Which::User => TokenUser,
            Which::DefaultOwner => TokenOwner,
        };
        let mut needed = 0_u32;
        // SAFETY: with no buffer and a length of 0 the call only reports the size it needs into
        // `needed`, a live out pointer.
        let probe = unsafe { GetTokenInformation(token, class, None, 0, &raw mut needed) };
        match probe {
            Err(e) if needed == 0 => return Err(e.into()),
            Err(_) => {}
            Ok(()) => return Err(io::Error::other("token information has no size")),
        }
        let bytes = usize::try_from(needed).map_err(|_| io::Error::other("token too large"))?;
        // `u64` units give the buffer the alignment of the structures read back from it.
        let mut buf = vec![0_u64; bytes.div_ceil(8)];
        // SAFETY: `buf` is writable for at least `needed` bytes, and `needed` is a live out
        // pointer.
        unsafe {
            GetTokenInformation(
                token,
                class,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                needed,
                &raw mut needed,
            )
        }?;
        // SAFETY: the call filled the start of `buf`, which is 8-aligned, with a structure of the
        // class asked for; the SID it names lies inside `buf`, which outlives this read.
        let sid = unsafe {
            match which {
                Which::User => (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                Which::DefaultOwner => (*buf.as_ptr().cast::<TOKEN_OWNER>()).Owner,
            }
        };
        sid_to_string(sid)
    }

    /// The string form of `sid`, such as `S-1-5-21-…`.
    #[allow(
        unsafe_code,
        reason = "ConvertSidToStringSidW returns a LocalAlloc string that is read and freed here"
    )]
    pub(crate) fn sid_to_string(sid: PSID) -> io::Result<String> {
        let mut text = PWSTR::null();
        // SAFETY: `sid` points to a valid SID that outlives the call, and `text` is a live out
        // pointer.
        unsafe { ConvertSidToStringSidW(sid, &raw mut text) }?;
        // SAFETY: on success `text` holds a NUL-terminated UTF-16 string made with `LocalAlloc`;
        // it is read once here.
        let string = unsafe { text.to_string() };
        // SAFETY: the string was allocated by the call above and is freed only here. A failed
        // free leaks one small block, so the result is dropped.
        let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
        string.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

#[cfg(test)]
mod tests {
    use super::{Owner, current_owner};

    #[test]
    fn pos_current_owner_is_stable_and_of_this_os() {
        let first = current_owner().unwrap();
        assert_eq!(first, current_owner().unwrap());
        #[cfg(unix)]
        assert!(matches!(first, Owner::Uid(_)));
        #[cfg(windows)]
        assert!(matches!(&first, Owner::Sid(s) if s.starts_with("S-1-")));
    }

    #[cfg(unix)]
    #[test]
    fn pos_current_owner_owns_what_this_process_creates() {
        use std::os::unix::fs::MetadataExt;

        let tmp = crate::testing::TempDir::new().unwrap();
        let file = tmp.path().join("f");
        std::fs::write(&file, b"x").unwrap();
        let uid = std::fs::metadata(&file).unwrap().uid();
        assert_eq!(current_owner().unwrap(), Owner::Uid(uid));
    }

    #[cfg(unix)]
    #[test]
    fn pos_account_name_is_the_name_of_the_user_id_of_this_process() {
        let name = super::account_name().expect("the account has a passwd entry");
        assert!(!name.is_empty() && !name.contains('\0'), "{name:?}");
        assert_eq!(super::account_name().as_deref(), Some(name.as_str()));
    }

    #[cfg(unix)]
    #[test]
    fn pos_account_name_is_found_with_a_buffer_that_starts_too_small() {
        let name = super::account_name().expect("the account has a passwd entry");
        // One byte is far too small for any entry: the lookup grows its buffer until it fits.
        assert_eq!(super::name_of(super::real_uid(), 1), Some(name));
    }

    #[cfg(unix)]
    #[test]
    fn neg_user_id_without_an_entry_has_no_name() {
        // `(uid_t)-1` is the "no user" value; no database holds an entry for it.
        assert_eq!(super::name_of(u32::MAX, super::PASSWD_BUF_START), None);
    }

    #[cfg(windows)]
    #[test]
    fn pos_the_default_owner_is_a_sid() {
        let sid = super::win::token_default_owner_sid().unwrap();
        assert!(sid.starts_with("S-1-"));
    }

    #[test]
    fn neg_owners_of_the_two_kinds_never_match() {
        let sid = Owner::Sid("S-1-5-21-1111111111-1111111111-1111111111-1001".to_owned());
        assert_ne!(Owner::Uid(1001), sid);
        assert_ne!(current_owner().unwrap(), sid);
    }
}
