//! A connection read and written by a deadline: the time is of the whole, not of one call.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use super::{Place, connected};
use crate::channel::Until;

const LONG: Duration = Duration::from_secs(5);

#[test]
fn pos_bytes_pass_both_ways_before_the_deadline() {
    let place = Place::new();
    let (_listener, mut client, mut accepted) = connected(&place);
    let deadline = Instant::now() + LONG;
    let mut near = Until {
        conn: &mut client,
        deadline,
    };
    near.write_all(b"ping").unwrap();
    near.flush().unwrap();
    let mut far = Until {
        conn: &mut accepted.conn,
        deadline,
    };
    let mut got = [0_u8; 4];
    far.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"ping");
    far.write_all(b"pong").unwrap();
    far.flush().unwrap();
    near.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"pong");
}

#[test]
fn neg_nothing_is_read_or_written_after_the_deadline() {
    let place = Place::new();
    let (_listener, mut client, mut accepted) = connected(&place);
    accepted.conn.write_all(b"x").unwrap();
    let mut late = Until {
        conn: &mut client,
        deadline: Instant::now(),
    };
    let read = late.read(&mut [0_u8; 1]).unwrap_err();
    let written = late.write(b"x").unwrap_err();
    assert_eq!(read.kind(), io::ErrorKind::TimedOut);
    assert_eq!(written.kind(), io::ErrorKind::TimedOut);
}

#[test]
fn neg_a_slow_reader_does_not_stretch_the_deadline_of_a_write() {
    let place = Place::new();
    let (_listener, mut client, accepted) = connected(&place);
    let mut far = accepted.conn;
    // It takes a little again and again, so no single write ever waits long.
    let reader = std::thread::spawn(move || {
        let mut piece = [0_u8; 1024];
        while far.read(&mut piece).is_ok_and(|read| read > 0) {
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let started = Instant::now();
    let mut limited = Until {
        conn: &mut client,
        deadline: started + Duration::from_millis(200),
    };
    let error = limited.write_all(&vec![0; 1 << 20]).unwrap_err();
    let waited = started.elapsed();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
    assert!(waited < Duration::from_secs(2), "{waited:?}");
    drop(client);
    reader.join().unwrap();
}
