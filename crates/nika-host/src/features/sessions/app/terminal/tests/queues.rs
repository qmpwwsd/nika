//! What a viewer's queue keeps, and the guards of a claim that only a model that lags behind
//! shows.

use super::super::state::locked;
use super::super::views::Views;
use super::*;
use crate::features::sessions::app::viewers::{CHUNK_MAX, Next, QUEUE_MAX};
use crate::features::sessions::domain::terminal::View;

/// The most items a queue can hold: two neighbours together pass `CHUNK_MAX`.
const ITEMS_MAX: usize = 15;

fn attach(bytes: Vec<u8>) -> Output {
    Output {
        attach: bytes,
        app: Vec::new(),
    }
}

/// A queue that has had its repaint, so that it holds output.
fn caught_up() -> Views {
    let mut views = Views::default();
    views.add(View::Attach);
    views.caught_up();
    views
}

fn watching(terminal: &Arc<Terminal>) -> u64 {
    let id = terminal.join(View::Attach, TermSize::DEFAULT).unwrap();
    let first = terminal.next_for(id, WAIT);
    assert!(matches!(first, Next::Repaint { .. }), "{first:?}");
    id
}

/// What a claim of `claimed` finds when another has set the wanted size to it and has not come
/// to the screen yet.
fn want_first(terminal: &Arc<Terminal>, id: u64, claimed: TermSize) {
    locked(&terminal.shared.program).wanted = claimed;
    terminal.claim_for(id, Some(claimed));
}

#[test]
fn neg_one_byte_outputs_do_not_make_one_item_each() {
    let mut views = caught_up();

    for _ in 0..QUEUE_MAX {
        views.give(&attach(vec![b'.']));
    }

    assert_eq!(views.items(), [QUEUE_MAX / CHUNK_MAX]);
}

#[test]
fn neg_the_worst_outputs_stay_within_the_bound_of_items() {
    let mut views = caught_up();
    let mut held = 0;

    for turn in 0.. {
        let bytes = if turn % 2 == 0 { 1 } else { CHUNK_MAX };
        if held + bytes > QUEUE_MAX {
            break;
        }
        held += bytes;
        views.give(&attach(vec![b'.'; bytes]));
    }

    assert_eq!(views.items(), [ITEMS_MAX]);
}

#[test]
fn neg_an_empty_output_queues_nothing() {
    let mut views = caught_up();

    views.give(&attach(Vec::new()));

    assert_eq!(views.items(), [0]);
}

#[test]
fn neg_a_claim_repaints_when_the_model_lags_behind() {
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let waits = Waits {
        hang: Duration::from_secs(60),
        ..Waits::default()
    };
    let terminal = start(screen, waits);
    let id = watching(&terminal);
    terminal.feed(b"old");
    until("the old output is queued", || terminal.held() == [3]);
    terminal.feed(b"stop");
    until("the model is in the call", || {
        read(&record).fed.ends_with(b"stop")
    });

    want_first(&terminal, id, TermSize::new(80, 24).unwrap());

    assert_eq!(terminal.next_for(id, Duration::ZERO), Next::Idle);
    release.send(()).unwrap();
    terminal.end();
}

#[test]
fn neg_a_claim_of_a_size_that_is_wanted_already_still_resizes_first() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let id = watching(&terminal);
    let claimed = TermSize::new(80, 24).unwrap();

    want_first(&terminal, id, claimed);

    let repaint = Next::Repaint {
        size: claimed,
        bytes: Vec::new(),
    };
    assert_eq!(terminal.next_for(id, WAIT), repaint);
    terminal.end();
}

#[test]
fn neg_a_claimant_that_claims_again_keeps_one_claim() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let id = watching(&terminal);

    for _ in 0..3 {
        terminal.claim_for(id, None);
    }

    assert_eq!(terminal.kept_claims(), 1);
    terminal.end();
}
