//! The terminal through termios: raw mode on stdin, the size of stdout.

use std::io;
use std::mem::MaybeUninit;

/// The terminal's size from stdout.
#[allow(unsafe_code, reason = "ioctl fills a winsize this function owns")]
pub(super) fn size() -> Option<(u16, u16)> {
    let mut size = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ writes one `winsize`, which is what the pointer points at.
    let result = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &raw mut size) };
    (result == 0).then_some((size.ws_col, size.ws_row))
}

/// The mode stdin had; dropping it sets it again.
pub(super) struct Saved(libc::termios);

impl Saved {
    #[allow(
        unsafe_code,
        reason = "the termios calls take a struct this function owns"
    )]
    pub(super) fn enter() -> io::Result<Self> {
        let mut before = MaybeUninit::<libc::termios>::uninit();
        // SAFETY: `tcgetattr` writes one `termios` to the pointer.
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, before.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call succeeded, so all of it is written.
        let before = unsafe { before.assume_init() };
        let mut raw = before;
        // SAFETY: `cfmakeraw` changes the `termios` the pointer points at.
        unsafe { libc::cfmakeraw(&raw mut raw) };
        set(libc::TCSANOW, &raw)?;
        Ok(Self(before))
    }
}

impl Drop for Saved {
    fn drop(&mut self) {
        // A terminal that is gone cannot be restored, and a drop has nobody to tell.
        let _ = set(libc::TCSAFLUSH, &self.0);
    }
}

/// Sets the mode of stdin, again after a signal.
#[allow(
    unsafe_code,
    reason = "tcsetattr reads a termios this function borrows"
)]
fn set(when: libc::c_int, mode: &libc::termios) -> io::Result<()> {
    loop {
        // SAFETY: `tcsetattr` reads one `termios` from the pointer.
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, when, mode) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Reads stdin as it is: a terminal's input already is bytes.
#[derive(Default)]
pub(super) struct Input;

impl Input {
    #[allow(
        clippy::unused_self,
        reason = "the Windows one keeps what a read left over"
    )]
    #[allow(unsafe_code, reason = "read fills the caller's buffer")]
    pub(super) fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            // SAFETY: `read` writes at most `buf.len()` bytes to the buffer.
            let read =
                unsafe { libc::read(libc::STDIN_FILENO, buf.as_mut_ptr().cast(), buf.len()) };
            if let Ok(read) = usize::try_from(read) {
                return Ok(read);
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
}
