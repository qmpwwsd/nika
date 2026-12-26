//! How a read waits (Unix).
//!
//! macOS can lose the wakeup of a `read` that sleeps while another thread shuts the socket down,
//! and the read then never returns. So no read sleeps in the socket: it waits in `poll` for the
//! socket and for the wake end of its connection, which stays readable once it was woken, and
//! then takes what is there without waiting.

use std::io;
use std::os::fd::RawFd;
use std::time::Instant;

use crate::channel::wait_millis;

/// The most bytes one `recv` asks for: macOS refuses a length above `INT_MAX`.
const MAX_RECV: usize = 1 << 30;

/// Waits until `socket` has something to read (bytes, its end or an error) and returns `true`, or
/// until `woken` is readable and returns `false`. `TimedOut` when `deadline` passed first; `None`
/// waits for ever. A signal does not end the wait.
#[allow(
    unsafe_code,
    reason = "poll reads and writes two pollfds this function owns"
)]
pub(super) fn wait_readable(
    socket: RawFd,
    woken: RawFd,
    deadline: Option<Instant>,
) -> io::Result<bool> {
    let mut fds = [socket, woken].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        let millis = match deadline {
            None => -1,
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                i32::try_from(wait_millis(left)).unwrap_or(i32::MAX)
            }
        };
        // SAFETY: `fds` is two live `pollfd`s, as the count says, for the length of the call;
        // both descriptors belong to the connection, which outlives the call.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, millis) };
        if ready > 0 {
            return Ok(fds[1].revents == 0);
        }
        if ready < 0 {
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }
}

/// Reads what the socket `fd` holds now: `WouldBlock` when it holds nothing and has not ended.
#[allow(unsafe_code, reason = "recv writes into the buffer it is given")]
pub(super) fn recv_now(fd: RawFd, buf: &mut [u8]) -> io::Result<usize> {
    let len = buf.len().min(MAX_RECV);
    // SAFETY: `buf` is writable for `len` bytes for the length of the call; `fd` is a socket of
    // the connection, which outlives the call.
    let got = unsafe { libc::recv(fd, buf.as_mut_ptr().cast(), len, libc::MSG_DONTWAIT) };
    usize::try_from(got).map_err(|_| io::Error::last_os_error())
}
