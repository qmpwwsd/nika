//! The two threads of a view over a real connection: whichever ends or panics first ends the
//! other, also while that one waits in a read or a write.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use nika_platform::channel::{Conn, Endpoint, Listener};
#[cfg(unix)]
use nika_platform::private_fs::ensure_private_dir;
#[cfg(windows)]
use nika_platform::rand::random_bytes;
use nika_platform::testing::TempDir;
#[cfg(unix)]
use nika_platform::user::current_owner;
use serde_json::json;

use super::WAIT;
use crate::features::control::alongside;
use crate::shared::takeover::{Duplex, Streams, Takeover};

/// The two ends of a connection: the server's and the client's.
fn a_pair(temp: &TempDir) -> (Conn, Conn) {
    #[cfg(unix)]
    let endpoint = {
        let run = temp.path().join("run");
        ensure_private_dir(&run, &current_owner().unwrap()).unwrap();
        Endpoint::Unix(run.join("s.sock"))
    };
    #[cfg(windows)]
    let endpoint = Endpoint::Pipe(format!(
        r"\\.\pipe\nika-test-{:016x}",
        u64::from_be_bytes(random_bytes::<8>().unwrap())
    ));
    #[cfg(windows)]
    let _ = temp;
    let listener = Listener::bind(&endpoint).unwrap();
    let client = Conn::connect(&endpoint).unwrap();
    client.set_read_timeout(Some(WAIT)).unwrap();
    (listener.accept().unwrap().conn, client)
}

/// Runs `run` as a take-over on a thread of its own, over a client that reads nothing, and
/// whether it was over within [`WAIT`], a panic included.
fn ends_in_time(run: impl FnOnce(Duplex) + Send + 'static) -> bool {
    let temp = TempDir::new().unwrap();
    let (server, client) = a_pair(&temp);
    let place = Streams::default().claim().unwrap();
    let takeover = Takeover::new(place, run);
    let (done, ended) = mpsc::channel::<()>();
    let thread = thread::spawn(move || {
        // Dropped when this returns and when it unwinds.
        let _done = done;
        takeover.run(&server);
    });
    let over = ended.recv_timeout(WAIT) == Err(RecvTimeoutError::Disconnected);
    // Ends what still waits, so that the thread can be joined.
    drop(client);
    let _ = thread.join();
    over
}

#[test]
fn neg_a_panic_while_reading_ends_a_send_that_waits() {
    let over = ends_in_time(|duplex| {
        alongside(
            duplex,
            |_| {
                // Lets the other thread get into its write.
                thread::sleep(Duration::from_millis(200));
                panic!("the reading broke");
            },
            |output, _| while output.send(&json!("x".repeat(900_000))) {},
        );
    });

    assert!(over, "the send was not ended");
}

#[test]
fn neg_a_panic_while_sending_ends_a_read_that_waits() {
    let over = ends_in_time(|duplex| {
        alongside(
            duplex,
            |input| while input.next().is_some() {},
            |_, _| panic!("the sending broke"),
        );
    });

    assert!(over, "the read was not ended");
}

#[test]
fn neg_the_end_of_the_reading_ends_a_send_that_waits() {
    let over = ends_in_time(|duplex| {
        alongside(
            duplex,
            |_| thread::sleep(Duration::from_millis(200)),
            |output, _| while output.send(&json!("x".repeat(900_000))) {},
        );
    });

    assert!(over, "the send was not ended");
}
