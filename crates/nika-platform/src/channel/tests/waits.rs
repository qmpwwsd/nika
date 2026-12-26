//! What a waiting read of a Unix connection keeps to, besides ending at a shutdown.

use std::io::{self, Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::{BOUND, Place, WAITS, both_ends, bounded};

#[test]
fn pos_a_read_timeout_never_ends_early() {
    let place = Place::new();
    let (_listener, mut server, _client) = both_ends(&place);
    let limit = Duration::from_millis(200);
    server.set_read_timeout(Some(limit)).unwrap();
    for _ in 0..3 {
        let started = Instant::now();
        let e = server.read(&mut [0_u8; 1]).unwrap_err();
        let waited = started.elapsed();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
        assert!(waited >= limit, "{waited:?}");
    }
}

#[test]
fn pos_what_the_peer_sent_before_it_closed_is_read() {
    for limit in [None, Some(Duration::from_secs(20))] {
        let place = Place::new();
        let (_listener, mut server, mut client) = both_ends(&place);
        server.set_read_timeout(limit).unwrap();
        client.write_all(b"last").unwrap();
        drop(client);
        let got = bounded(move || {
            let mut got = Vec::new();
            server.read_to_end(&mut got).map(|_| got)
        });
        assert_eq!(got.unwrap(), b"last", "{limit:?}");
    }
}

#[test]
fn pos_an_empty_buffer_returns_at_once() {
    let place = Place::new();
    let (_listener, mut server, _client) = both_ends(&place);
    assert_eq!(bounded(move || server.read(&mut [])).unwrap(), 0);
}

#[test]
fn pos_one_byte_ends_the_read_of_one_clone_only() {
    let place = Place::new();
    let (_listener, server, mut client) = both_ends(&place);
    let (done, read) = mpsc::channel();
    for _ in 0..2 {
        let mut reader = server.try_clone().unwrap();
        let done = done.clone();
        std::thread::spawn(move || {
            let _ = done.send(reader.read(&mut [0_u8; 1]));
        });
    }
    assert!(read.recv_timeout(WAITS).is_err(), "a read did not wait");

    client.write_all(b"x").unwrap();

    assert_eq!(read.recv_timeout(BOUND).unwrap().unwrap(), 1);
    assert!(read.recv_timeout(WAITS).is_err(), "both reads ended");
    server.shutdown().unwrap();
    let got = read.recv_timeout(BOUND).expect("the read did not end");
    assert!(matches!(got, Ok(0) | Err(_)), "{got:?}");
}

/// Whether `fd` is closed in a program this process starts.
#[allow(unsafe_code, reason = "fcntl F_GETFD takes and returns plain numbers")]
fn closes_on_exec(fd: std::os::fd::RawFd) -> bool {
    // SAFETY: `F_GETFD` reads the flags of a descriptor and no memory of this process.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    assert!(flags >= 0, "{fd} is not open");
    flags & libc::FD_CLOEXEC != 0
}

#[test]
fn pos_a_connection_holds_three_descriptors_that_its_clones_share() {
    let place = Place::new();
    let (_listener, server, client) = both_ends(&place);
    for end in [server, client] {
        let held = end.0.descriptors();
        assert!(held.into_iter().all(closes_on_exec), "{held:?}");
        assert_eq!(end.try_clone().unwrap().0.descriptors(), held);
    }
}

extern "C" fn ignore_signal(_: libc::c_int) {}

/// Sets a handler for `SIGUSR2` without `SA_RESTART`, so that the signal interrupts a call.
#[allow(
    unsafe_code,
    reason = "sigaction reads one struct this function owns and installs a handler that does nothing"
)]
fn interrupt_on_sigusr2() {
    // SAFETY: all zero is a valid `sigaction`: no flags and an empty mask.
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    let handler: extern "C" fn(libc::c_int) = ignore_signal;
    action.sa_sigaction = handler as libc::sighandler_t;
    // SAFETY: `action` is live for the call, and its handler touches nothing.
    let rc = unsafe { libc::sigaction(libc::SIGUSR2, &raw const action, std::ptr::null_mut()) };
    assert_eq!(rc, 0);
}

/// Sends `SIGUSR2` to `thread`.
#[allow(unsafe_code, reason = "pthread_kill takes two plain values")]
fn signal(thread: libc::pthread_t) {
    // SAFETY: `thread` waits in a read that this test has not ended, so it still runs.
    let rc = unsafe { libc::pthread_kill(thread, libc::SIGUSR2) };
    assert_eq!(rc, 0);
}

/// The id of the calling thread.
#[allow(
    unsafe_code,
    reason = "pthread_self takes nothing and returns a plain value"
)]
fn this_thread() -> libc::pthread_t {
    // SAFETY: the call has no precondition.
    unsafe { libc::pthread_self() }
}

#[test]
fn pos_a_signal_does_not_end_a_waiting_read() {
    interrupt_on_sigusr2();
    for limit in [None, Some(Duration::from_secs(20))] {
        let place = Place::new();
        let (_listener, mut server, mut client) = both_ends(&place);
        server.set_read_timeout(limit).unwrap();
        let (tell, thread) = mpsc::channel();
        let (done, read) = mpsc::channel();
        std::thread::spawn(move || {
            tell.send(this_thread()).unwrap();
            let _ = done.send(server.read(&mut [0_u8; 1]));
        });
        let thread = thread.recv_timeout(BOUND).unwrap();
        assert!(read.recv_timeout(WAITS).is_err(), "the read did not wait");

        for _ in 0..3 {
            signal(thread);
            let got = read.recv_timeout(Duration::from_millis(50));
            assert!(got.is_err(), "{limit:?}: a signal ended the read: {got:?}");
        }

        client.write_all(b"x").unwrap();
        assert_eq!(read.recv_timeout(BOUND).unwrap().unwrap(), 1);
    }
}
