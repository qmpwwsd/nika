//! A shutdown meets a waiting call at every moment (Unix). macOS can lose the wakeup of a
//! `read` whose socket another thread shuts down, so these tests run many rounds with the other
//! end held open: only the shutdown may end the call.

use std::fmt;
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::{BOUND, Conn, Listener, Place};

/// Enough rounds for a lost wakeup of a read to show, within about 3 seconds.
const READ_ROUNDS: usize = 20_000;
/// A write round fills the socket's buffer first, so it costs more.
const WRITE_ROUNDS: usize = 2_000;

/// Runs `rounds` connections: a thread of its own makes `call` on a clone of one end, and this
/// thread shuts that end down a little later, longer or shorter from round to round. The other
/// end stays open until the call has ended. A call that does not end fails with its round.
fn race<T: fmt::Debug + Send + 'static>(
    rounds: usize,
    spread: usize,
    prepare: impl Fn(&Conn),
    call: fn(Conn) -> T,
    check: impl Fn(&T) -> bool,
) {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let started = Arc::new(AtomicUsize::new(0));
    let (give, take) = mpsc::channel::<Conn>();
    let (done, ended) = mpsc::channel();
    let caller = std::thread::spawn({
        let started = Arc::clone(&started);
        move || {
            for conn in take {
                started.fetch_add(1, Ordering::SeqCst);
                let _ = done.send(call(conn));
            }
        }
    });
    for round in 0..rounds {
        let client = Conn::connect(&place.endpoint).unwrap();
        let server = listener.accept().unwrap().conn;
        let (end, peer) = if round % 2 == 0 {
            (server, client)
        } else {
            (client, server)
        };
        prepare(&end);
        give.send(end.try_clone().unwrap()).unwrap();
        while started.load(Ordering::SeqCst) == round {
            std::hint::spin_loop();
        }
        for _ in 0..round % spread {
            std::hint::spin_loop();
        }
        end.shutdown().unwrap();
        let Ok(got) = ended.recv_timeout(BOUND) else {
            // Closing the other end wakes a call that lost its wakeup: no thread is left.
            drop(peer);
            drop(give);
            caller.join().unwrap();
            panic!("the call of round {round} did not end after the shutdown");
        };
        assert!(check(&got), "round {round}: {got:?}");
    }
    drop(give);
    caller.join().unwrap();
}

fn read_one(mut conn: Conn) -> io::Result<usize> {
    conn.read(&mut [0_u8; 1])
}

/// Writes until a write fails, which it must once the connection is shut down.
fn write_until_error(mut conn: Conn) -> io::ErrorKind {
    let chunk = [0_u8; 4096];
    loop {
        if let Err(e) = conn.write_all(&chunk) {
            return e.kind();
        }
    }
}

#[test]
fn pos_a_shutdown_at_any_moment_ends_a_waiting_read() {
    race(
        READ_ROUNDS,
        512,
        |_| {},
        read_one,
        |got| matches!(got, Ok(0) | Err(_)),
    );
}

#[test]
fn pos_a_shutdown_at_any_moment_ends_a_waiting_write() {
    // With no limit, and with one far longer than the test.
    for limit in [None, Some(Duration::from_secs(60))] {
        race(
            WRITE_ROUNDS,
            4096,
            |end| end.set_write_timeout(limit).unwrap(),
            write_until_error,
            |kind| *kind != io::ErrorKind::TimedOut,
        );
    }
}
