//! The two threads of a view over a real connection: whichever ends or panics first ends the
//! other, also while that one waits in a read or a write.

use std::io::Write;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::frame::{read_frame, write_frame};
use nika_kernel::ids::AgentId;
use nika_kernel::stream::Up;
use nika_platform::channel::{Conn, Endpoint, Listener};
#[cfg(unix)]
use nika_platform::private_fs::ensure_private_dir;
#[cfg(windows)]
use nika_platform::rand::random_bytes;
use nika_platform::testing::TempDir;
#[cfg(unix)]
use nika_platform::user::current_owner;
use serde_json::{Value, from_slice, json, to_vec};

use super::{WAIT, wait_for};
use crate::features::control::{alongside, pump, read_client};
use crate::features::sessions::{
    FakeInput, FakeResize, FakeScreen, PortRecord, TermSize, Terminal, TerminalSink, View, Waits,
    read,
};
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
                panic!("the reading broke")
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
            |input| {
                while input.next().is_some() {}
                None
            },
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
            |_| {
                thread::sleep(Duration::from_millis(200));
                None
            },
            |output, _| while output.send(&json!("x".repeat(900_000))) {},
        );
    });

    assert!(over, "the send was not ended");
}

#[test]
fn pos_a_reason_from_the_reading_side_reaches_the_sending_one() {
    let temp = TempDir::new().unwrap();
    let (server, mut client) = a_pair(&temp);
    let place = Streams::default().claim().unwrap();
    let takeover = Takeover::new(place, |duplex| {
        alongside(
            duplex,
            |_| Some("input-blocked"),
            |output, ended: &Receiver<&str>| {
                let reason = ended.recv_timeout(WAIT).ok();
                assert!(output.send(&json!(reason)));
                // A Windows pipe drops what the client has not read at the close, so wait until
                // the reading side is done, as the product's `say_end` does.
                while ended.recv_timeout(WAIT).is_ok() {}
            },
        );
    });
    let thread = thread::spawn(move || takeover.run(&server));

    let got: Value = from_slice(&read_frame(&mut client).unwrap()).unwrap();

    assert_eq!(got, json!("input-blocked"));
    drop(client);
    thread.join().unwrap();
}

#[test]
fn neg_a_reason_from_the_reading_side_ends_a_send_that_waits() {
    let over = ends_in_time(|duplex| {
        alongside(
            duplex,
            |_| Some("detached"),
            |output, _| while output.send(&json!("x".repeat(900_000))) {},
        );
    });

    assert!(over, "the send was not ended");
}

#[test]
fn neg_a_client_that_trickles_a_frame_does_not_hold_the_end_back() {
    let temp = TempDir::new().unwrap();
    let (server, mut client) = a_pair(&temp);
    let place = Streams::default().claim().unwrap();
    let takeover = Takeover::new(place, |duplex| {
        alongside(
            duplex,
            |input| input.next().map(|_| "detached"),
            |output, _| while output.send(&json!("x".repeat(900_000))) {},
        );
    });
    let (done, ended) = mpsc::channel::<()>();
    let serving = thread::spawn(move || {
        let _done = done;
        takeover.run(&server);
    });

    // The client reads nothing. After its `detach` it sends a frame that never comes whole: the
    // header of 4096 bytes, then one of them every 200 ms.
    send(&mut client, &Up::Detach);
    let (stop, stopped) = mpsc::channel::<()>();
    let mut trickling = client.try_clone().unwrap();
    let writer = thread::spawn(move || {
        let header = 4096_u32.to_be_bytes();
        let mut next: &[u8] = &header;
        while trickling.write_all(next).is_ok()
            && stopped.recv_timeout(Duration::from_millis(200)) == Err(RecvTimeoutError::Timeout)
        {
            next = b"x";
        }
    });
    let over = ended.recv_timeout(Duration::from_secs(3)) == Err(RecvTimeoutError::Disconnected);
    drop(stop);
    writer.join().unwrap();
    drop(client);
    let _ = serving.join();

    assert!(over, "the trickled frame held the end back");
}

/// One attach of `terminal` over a connection of its own, served by the two threads. Gives the
/// client and the thread of the server.
fn an_attach_of(terminal: &Arc<Terminal>, temp: &TempDir) -> (Conn, thread::JoinHandle<()>) {
    let viewer = terminal.watch(View::Attach, TermSize::DEFAULT).unwrap();
    let (server, client) = a_pair(temp);
    let place = Streams::default().claim().unwrap();
    let takeover = Takeover::new(place, move |duplex| {
        alongside(
            duplex,
            |input| read_client(input, &viewer, View::Attach),
            |output, ended| pump(&viewer, output, ended),
        );
    });
    (client, thread::spawn(move || takeover.run(&server)))
}

fn send(client: &mut Conn, up: &Up) {
    write_frame(client, &to_vec(up).unwrap()).unwrap();
}

/// Reads what the server sends on a thread of its own, until it closes the connection.
fn drained(client: &Conn) -> thread::JoinHandle<()> {
    let mut reading = client.try_clone().unwrap();
    thread::spawn(move || while read_frame(&mut reading).is_ok() {})
}

#[test]
fn neg_two_views_that_fight_over_the_size_resize_at_the_pace() {
    let id = AgentId::from_bytes([0x11; 8]);
    let screen = Box::<FakeScreen>::default();
    let terminal = Terminal::start(&id, screen, Waits::default()).unwrap();
    let record = Arc::<Mutex<PortRecord>>::default();
    let input = Box::new(FakeInput::new(&record));
    terminal.connect(input, Box::new(FakeResize::new(&record)));
    let temps = [TempDir::new().unwrap(), TempDir::new().unwrap()];
    let (mut first, first_server) = an_attach_of(&terminal, &temps[0]);
    let (mut second, second_server) = an_attach_of(&terminal, &temps[1]);
    let readers = [drained(&first), drained(&second)];
    let asked = Instant::now();

    // Each at full speed for a second.
    thread::scope(|scope| {
        for (client, cols) in [(&mut first, 80), (&mut second, 100)] {
            scope.spawn(move || {
                while asked.elapsed() < Duration::from_secs(1) {
                    for rows in [24, 30] {
                        send(client, &Up::Size { cols, rows });
                    }
                }
            });
        }
    });
    // The second leaves, so every size it sent has been claimed: the first one's claim is last.
    send(&mut second, &Up::Detach);
    second_server.join().unwrap();
    send(&mut first, &Up::Size { cols: 90, rows: 33 });
    let last = TermSize::new(90, 33).unwrap();
    assert!(
        wait_for(WAIT, || read(&record).sizes.last() == Some(&last)),
        "the last claim did not win"
    );
    let took = asked.elapsed();

    // The size at the start, one at once and one for each 50 ms after it.
    let resizes = read(&record).sizes.len();
    assert!(
        u128::try_from(resizes).unwrap() <= took.as_millis() / 50 + 2,
        "{resizes} resizes in {took:?}"
    );
    send(&mut first, &Up::Detach);
    first_server.join().unwrap();
    for reader in readers {
        reader.join().unwrap();
    }
    assert_eq!(terminal.size(), last);
    terminal.end();
}

/// Which side of an attach breaks.
#[derive(Clone, Copy)]
enum Broken {
    Reading,
    Sending,
}

/// Runs an attach of a terminal whose `broken` side panics, and looks at what it left.
fn an_attach_that_panics(broken: Broken) {
    let id = AgentId::from_bytes([0x11; 8]);
    let screen = Box::<FakeScreen>::default();
    let terminal = Terminal::start(&id, screen, Waits::default()).unwrap();
    let viewer = terminal.watch(View::Attach, TermSize::DEFAULT).unwrap();
    assert_eq!(terminal.attached(), 1);
    let streams = Streams::default();
    let temp = TempDir::new().unwrap();
    let (server, client) = a_pair(&temp);
    let takeover = Takeover::new(streams.claim().unwrap(), move |duplex| {
        let viewer = Arc::new(viewer);
        alongside(
            duplex,
            |input| match broken {
                Broken::Reading => panic!("the reading broke"),
                Broken::Sending => read_client(input, &viewer, View::Attach),
            },
            |output, ended| match broken {
                Broken::Reading => pump(&viewer, output, ended),
                Broken::Sending => panic!("the sending broke"),
            },
        );
    });
    // It joins both its threads before it unwinds, so their end is the end of this one.
    let (done, ended) = mpsc::channel::<()>();
    let thread = thread::spawn(move || {
        let _done = done;
        takeover.run(&server);
    });

    let over = ended.recv_timeout(WAIT) == Err(RecvTimeoutError::Disconnected);

    drop(client);
    assert!(over, "a thread was left");
    assert!(thread.join().is_err(), "it did not panic");
    assert_eq!(terminal.attached(), 0, "the viewer and its claim stayed");
    let places: Vec<_> = (0..16).filter_map(|_| streams.claim()).collect();
    assert_eq!(places.len(), 16, "the stream place stayed");
    terminal.end();
}

#[test]
fn neg_a_panic_in_an_attach_leaves_nothing_behind() {
    an_attach_that_panics(Broken::Reading);
    an_attach_that_panics(Broken::Sending);
}
