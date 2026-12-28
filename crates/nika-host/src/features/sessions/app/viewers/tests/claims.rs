//! Whose size counts, and which typed bytes are a claim.

use super::*;
use crate::features::sessions::domain::terminal::fake::PortRecord;

/// A terminal whose program's ports write into the record.
fn connected(screen: FakeScreen) -> (Arc<Terminal>, Arc<Mutex<PortRecord>>) {
    let terminal = start(screen, Waits::default());
    let ports = record_of_ports();
    let (input, resize) = (FakeInput::new(&ports), FakeResize::new(&ports));
    let connector = Arc::clone(&terminal);
    in_time(move || connector.connect(Box::new(input), Box::new(resize)));
    (terminal, ports)
}

fn claim_app(terminal: &Arc<Terminal>, size: TermSize) -> Result<(), ClaimError> {
    let terminal = Arc::clone(terminal);
    in_time(move || terminal.claim_app(size))
}

fn typed(viewer: &Viewer, bytes: &[u8]) {
    viewer.type_from_view(bytes).unwrap();
}

#[test]
fn pos_the_newest_claim_sets_the_size() {
    let (terminal, ports) = connected(FakeScreen::default());
    let a = watch(&terminal, View::Attach, size(120, 40));
    let b = watch(&terminal, View::Attach, size(80, 24));
    assert_eq!(terminal.size(), size(80, 24));

    typed(&a, b"a");
    assert_eq!(terminal.size(), size(120, 40));
    typed(&b, b"b");
    typed(&a, b"\x1b[O");
    assert_eq!(terminal.size(), size(80, 24));
    typed(&a, b"\x1b[<35;3;4M");
    assert_eq!(terminal.size(), size(80, 24));
    typed(&a, b"\x1b[<35;3;4Mx");
    assert_eq!(terminal.size(), size(120, 40));
    b.resize(size(100, 30));

    assert_eq!(terminal.size(), size(100, 30));
    assert_eq!(read(&ports).sizes.last(), Some(&size(100, 30)));
    let written = b"ab\x1b[O\x1b[<35;3;4M\x1b[<35;3;4Mx";
    until("every byte is written", || read(&ports).written == written);
    terminal.end();
}

#[test]
fn neg_a_resize_with_no_app_view_is_refused() {
    let (terminal, _ports) = connected(FakeScreen::default());
    let _attach = watch(&terminal, View::Attach, size(100, 30));

    assert_eq!(claim_app(&terminal, size(80, 24)), Err(ClaimError::NoView));
    assert_eq!(terminal.size(), size(100, 30));

    let app = watch(&terminal, View::App, size(120, 40));
    assert_eq!(claim_app(&terminal, size(80, 24)), Ok(()));
    assert_eq!(terminal.size(), size(80, 24));
    drop(app);

    assert_eq!(terminal.size(), size(100, 30));
    assert_eq!(claim_app(&terminal, size(80, 24)), Err(ClaimError::NoView));
    terminal.end();
}

#[test]
fn pos_a_leaving_claimant_gives_the_size_back() {
    let (terminal, ports) = connected(FakeScreen::default());
    let a = watch(&terminal, View::Attach, size(120, 40));
    let b = watch(&terminal, View::Attach, size(80, 24));

    drop(b);
    assert_eq!(terminal.size(), size(120, 40));
    assert_eq!(read(&ports).sizes.last(), Some(&size(120, 40)));
    drop(a);

    assert_eq!(terminal.size(), size(120, 40));
    terminal.end();
}

#[test]
fn pos_the_app_views_share_one_claim_that_goes_with_the_last() {
    let (terminal, _ports) = connected(FakeScreen::default());
    let attach = watch(&terminal, View::Attach, size(80, 24));
    let first = watch(&terminal, View::App, size(100, 30));
    let second = watch(&terminal, View::App, size(90, 20));

    drop(first);
    assert_eq!(terminal.size(), size(90, 20));
    drop(second);

    assert_eq!(terminal.size(), size(80, 24));
    drop(attach);
    terminal.end();
}

#[test]
fn pos_typing_in_an_app_view_keeps_what_claim_app_set() {
    let (terminal, _ports) = connected(FakeScreen::default());
    let attach = watch(&terminal, View::Attach, size(100, 30));
    let app = watch(&terminal, View::App, size(120, 40));
    assert_eq!(claim_app(&terminal, size(80, 24)), Ok(()));

    typed(&attach, b"a");
    typed(&app, b"b");

    assert_eq!(terminal.size(), size(80, 24));
    terminal.end();
}

#[test]
fn pos_typing_claims_the_size_the_viewer_gave_last() {
    let (terminal, _ports) = connected(FakeScreen::default());
    let a = watch(&terminal, View::Attach, size(120, 40));
    let b = watch(&terminal, View::Attach, size(80, 24));
    a.resize(size(100, 30));
    b.resize(size(90, 20));

    typed(&a, b"x");

    assert_eq!(terminal.size(), size(100, 30));
    terminal.end();
}

#[test]
fn pos_an_equal_size_resizes_nothing() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let (terminal, ports) = connected(screen);
    let a = watching(&terminal, View::Attach);
    let b = watching(&terminal, View::App);

    typed(&a, b"x");
    b.resize(TermSize::DEFAULT);

    // No change of size: neither viewer repaints.
    assert_eq!(a.next(Duration::ZERO), Next::Idle);
    assert_eq!(b.next(Duration::ZERO), Next::Idle);
    assert!(fresh_facts_of(&terminal));
    assert_eq!(read(&ports).sizes, [TermSize::DEFAULT]);
    assert_eq!(read(&record).sizes, [TermSize::DEFAULT]);
    terminal.end();
}

fn fresh_facts_of(terminal: &Arc<Terminal>) -> bool {
    let terminal = Arc::clone(terminal);
    in_time(move || terminal.fresh().is_ok())
}

#[test]
fn neg_claims_that_meet_leave_the_size_of_the_one_that_stays() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let (terminal, ports) = connected(screen);
    let stays = size(111, 33);
    let older = watch(&terminal, View::Attach, stays);

    in_time({
        let terminal = Arc::clone(&terminal);
        move || {
            thread::scope(|scope| {
                for turn in 0..4_u16 {
                    let terminal = &terminal;
                    scope.spawn(move || {
                        for step in 0..100 {
                            let claimed = size(60 + turn * 10 + step % 2, 20);
                            let viewer = terminal.watch(View::Attach, claimed).unwrap();
                            viewer.resize(size(200, 50));
                        }
                    });
                }
            });
        }
    });

    assert_eq!(terminal.size(), stays);
    assert_eq!(terminal.attached(), 1);
    assert_eq!(read(&ports).sizes.last(), Some(&stays));
    until("the model has the size", || {
        read(&record).sizes.last() == Some(&stays)
    });
    drop(older);
    terminal.end();
}

#[test]
fn neg_typing_after_the_end_is_refused() {
    let (terminal, _ports) = connected(FakeScreen::default());
    let viewer = watching(&terminal, View::Attach);

    terminal.end();

    assert_eq!(viewer.type_from_view(b"x"), Err(TermIoError::Closed));
}

#[test]
fn pos_attached_counts_attach_viewers_only() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let first = watch(&terminal, View::Attach, TermSize::DEFAULT);
    let _second = watch(&terminal, View::Attach, TermSize::DEFAULT);
    let _app = watch(&terminal, View::App, TermSize::DEFAULT);

    assert_eq!(terminal.attached(), 2);
    drop(first);

    assert_eq!(terminal.attached(), 1);
    terminal.end();
}

#[test]
fn neg_mouse_reports_and_a_lost_focus_are_no_claim() {
    let none: [&[u8]; 7] = [
        b"",
        b"\x1b[O",
        b"\x1b[<35;3;4M",
        b"\x1b[<0;120;40m",
        b"\x1b[M !!",
        // Mode 1005 sends a coordinate past 95 as a character of two bytes.
        b"\x1b[M \xc2\x80!",
        b"\x1b[<35;3;4M\x1b[O\x1b[M !!\x1b[<35;3;5M",
    ];
    for input in none {
        assert!(!is_claim(input), "{input:?}");
    }
}

#[test]
fn pos_typed_text_and_cut_reports_are_claims() {
    let claims: [&[u8]; 15] = [
        // An Esc typed where a cut report's third character would be.
        b"\x1b[M !\x1b",
        b"x",
        b"\r",
        b"\x1b",
        b"\x1b[",
        b"\x1b[I",
        b"\x1b[A",
        b"\x1b[<35;3",
        b"\x1b[<35;3;4",
        b"\x1b[<M\x1b",
        b"\x1b[<35;x;4M",
        b"\x1b[M !",
        b"\x1b[M \xc2\x80",
        b"\x1b[<35;3;4Mx",
        b"x\x1b[O",
    ];
    for input in claims {
        assert!(is_claim(input), "{input:?}");
    }
}
