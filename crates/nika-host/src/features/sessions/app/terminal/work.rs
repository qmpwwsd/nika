//! The work of a terminal's two threads and of whoever calls into the screen model.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::state::{Model, Screen, Shared, Turn, Typed, locked};
use super::{PARSE_QUEUE_MAX, Unavailable, Waits};
use crate::features::sessions::domain::reading::Reading;
use crate::features::sessions::domain::terminal::{ScreenModel, TermIoError};

/// The most bytes the parser gives the model at once, and the writer the program.
const CHUNK: usize = 16 * 1024;

/// Runs foreign code, whose panic stops here. The panic's payload can hold screen or typed text:
/// it is dropped unread.
pub(super) fn guarded(call: impl FnOnce()) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(call)) {
        // A payload whose drop panics is left alone.
        let _ = catch_unwind(AssertUnwindSafe(move || drop(payload)));
    }
}

/// Drops something foreign, whose drop may panic.
pub(super) fn discard<T>(spare: T) {
    guarded(move || drop(spare));
}

/// Takes the model out, calls it with no lock held and puts it back. `None` when it is not at
/// home or panicked. A model that stayed longer than the hang limit comes home all the same,
/// unless someone who looked in the meantime ended the screen.
pub(super) fn lend<'a, R>(
    shared: &'a Shared,
    mut screen: MutexGuard<'a, Screen>,
    call: impl FnOnce(&mut dyn ScreenModel) -> R,
) -> (MutexGuard<'a, Screen>, Option<R>) {
    let mut model = match std::mem::replace(&mut screen.model, Model::Out(Instant::now())) {
        Model::Home(model) => model,
        away => {
            screen.model = away;
            return (screen, None);
        }
    };
    drop(screen);
    let mut result = None;
    guarded(|| result = Some(call(model.as_mut())));
    let mut screen = shared.screen();
    let gone = matches!(screen.model, Model::Gone);
    let mut spare = None;
    if gone || result.is_none() {
        screen.lose();
        spare = Some((model, result.take()));
    } else {
        screen.model = Model::Home(model);
    }
    shared.screen_changed.notify_all();
    if let Some(spare) = spare {
        drop(screen);
        discard(spare);
        screen = shared.screen();
    }
    (screen, result)
}

/// Puts output into the parser's queue. When it is full it waits for room, for the hang limit at
/// most. A screen that is unavailable or ended drops the bytes: the program must not stall.
pub(super) fn queue_output(shared: &Shared, bytes: &[u8]) {
    let hang = shared.waits.hang;
    let mut rest = bytes;
    let mut full_since = None;
    let mut screen = shared.screen();
    while !rest.is_empty() {
        if shared.look(&mut screen) || screen.ended {
            return;
        }
        let room = PARSE_QUEUE_MAX.saturating_sub(screen.queue.len());
        let (now, later) = rest.split_at(room.min(rest.len()));
        if now.is_empty() {
            let since = *full_since.get_or_insert_with(Instant::now);
            let left = hang.saturating_sub(since.elapsed());
            if left.is_zero() {
                screen.lose();
                shared.screen_changed.notify_all();
                return;
            }
            screen = shared.screen_wait(screen, left);
        } else {
            screen.queue.extend(now);
            screen.fed_at = Instant::now();
            rest = later;
            full_since = None;
            shared.screen_changed.notify_all();
        }
    }
}

/// Reads the screen from the model and keeps the reading.
fn read_screen<'a>(
    shared: &'a Shared,
    screen: MutexGuard<'a, Screen>,
) -> (MutexGuard<'a, Screen>, Option<Arc<Reading>>) {
    let (mut screen, reading) = lend(shared, screen, |model| Arc::new(model.reading()));
    if let Some(reading) = &reading {
        screen.last = Some(Arc::clone(reading));
        screen.stale_since = None;
    }
    (screen, reading)
}

/// Gives the model the wanted size when it has another. Its facts do not show the new one until
/// they are read again, and every viewer repaints.
pub(super) fn resize_model<'a>(
    shared: &'a Shared,
    mut screen: MutexGuard<'a, Screen>,
) -> MutexGuard<'a, Screen> {
    screen.resize_due = false;
    let has = screen.model_size;
    let (mut screen, resized) = lend(shared, screen, |model| {
        let size = locked(&shared.program).wanted;
        (has != Some(size)).then(|| {
            model.resize(size);
            size
        })
    });
    if let Some(Some(size)) = resized {
        screen.model_size = Some(size);
        screen.views.repaint_all();
        screen.stale_since.get_or_insert_with(Instant::now);
    }
    screen
}

/// Waits until everything typed is written, then for quiet output outside a frame, for
/// `quiet_max` at most, and reads the screen. A due resize comes first: no reading of the old
/// size is given.
pub(super) fn fresh(shared: &Shared) -> Result<Reading, Unavailable> {
    let asked = Instant::now();
    let written = last_write(shared)?;
    // A claim that comes while this waits moves neither instant.
    let from = written.map_or(asked, |at| at.max(asked));
    let reading = rested_reading(shared, from, written).ok_or(Unavailable)?;
    Ok((*reading).clone())
}

/// When the last write returned, once nothing typed waits any more; `None` when nothing was
/// written. A program that does not read for the hang limit gives no reading, and keeps its
/// screen.
fn last_write(shared: &Shared) -> Result<Option<Instant>, Unavailable> {
    let pending = |typed: &mut Typed| !typed.ended && !typed.queue.is_empty();
    let waited =
        shared
            .typed_changed
            .wait_timeout_while(shared.typed(), shared.waits.hang, pending);
    let (typed, limit) = waited.unwrap_or_else(PoisonError::into_inner);
    if limit.timed_out() {
        return Err(Unavailable);
    }
    Ok(typed.written_at)
}

/// How long to wait for a change of the screen before the next look.
fn next_look(waits: Waits, late: bool, from: Instant, quiet_left: Duration) -> Duration {
    let until_late = waits.quiet_max.saturating_sub(from.elapsed());
    let limit = match (late, quiet_left.is_zero()) {
        (true, _) => waits.hang,
        (false, true) => until_late,
        (false, false) => quiet_left.min(until_late),
    };
    limit.min(waits.hang)
}

/// The reading, at the latest `quiet_max` after `from`. `None` when the screen is unavailable.
fn rested_reading(
    shared: &Shared,
    from: Instant,
    written: Option<Instant>,
) -> Option<Arc<Reading>> {
    let waits = shared.waits;
    let mut screen = shared.screen();
    let mut next = false;
    // Its own resize once it is late has every size claimed before the call: a newer claim does
    // not hold the reading back.
    let mut resized_late = false;
    let reading = loop {
        if shared.look(&mut screen) {
            break None;
        }
        let late = from.elapsed() >= waits.quiet_max;
        let home = matches!(screen.model, Model::Home(_)) && !screen.parser_first();
        let last_byte = written.map_or(screen.fed_at, |at| at.max(screen.fed_at));
        let quiet_left = waits.quiet.saturating_sub(last_byte.elapsed());
        let rested = screen.queue.is_empty() && quiet_left.is_zero() && !screen.in_frame;
        // The parser may not have come to it yet, or may have ended: the reading resizes.
        if home && screen.resize_due && !resized_late {
            resized_late = late;
            screen = resize_model(shared, screen);
            // A reading that waited as a reader has had the model.
            if next {
                screen.turn = Turn::Parser;
            }
            continue;
        }
        if home && (late || rested) {
            let (back, reading) = read_screen(shared, screen);
            screen = back;
            if next {
                screen.turn = Turn::Parser;
            }
            break reading;
        }
        if late && !next {
            // The parser gives way, or output that never rests would keep the model from us.
            next = true;
            screen.readers += 1;
        }
        screen = shared.screen_wait(screen, next_look(waits, late, from, quiet_left));
    };
    if next {
        screen.readers -= 1;
        shared.screen_changed.notify_all();
    }
    reading
}

/// What the parser thread does next.
enum Step {
    Resize,
    Facts,
    Feed,
    End,
    /// Nothing until a change, or for this long at most.
    Wait(Duration),
}

fn next_step(shared: &Shared, screen: &Screen) -> Step {
    let waits = shared.waits;
    let owed = screen.parser_first();
    if !matches!(screen.model, Model::Home(_)) || (screen.readers > 0 && !owed) {
        // Looking again after the hang limit finds a reader whose call never returns.
        return Step::Wait(waits.hang);
    }
    if owed {
        return Step::Feed;
    }
    let empty = screen.queue.is_empty();
    if screen.resize_due {
        // A feed resizes first: claims without a pause do not keep the parser from the queue.
        return if empty { Step::Resize } else { Step::Feed };
    }
    let quiet_left = waits.quiet.saturating_sub(screen.fed_at.elapsed());
    let rested = empty && (screen.ended || quiet_left.is_zero());
    // How long until stale facts are read even though output goes on.
    let stale_left = screen
        .stale_since
        .map(|since| waits.quiet_max.saturating_sub(since.elapsed()));
    if stale_left.is_some_and(|left| rested || left.is_zero()) {
        Step::Facts
    } else if !empty {
        Step::Feed
    } else if screen.ended {
        Step::End
    } else {
        Step::Wait(stale_left.map_or(Duration::MAX, |left| quiet_left.min(left)))
    }
}

/// Gives the model the next bytes of the queue.
fn feed_model<'a>(
    shared: &'a Shared,
    mut screen: MutexGuard<'a, Screen>,
) -> MutexGuard<'a, Screen> {
    // A due resize first: these bytes were written for the new size. No more is taken than was
    // queued before it: a later byte may be for a size claimed during it.
    let queued = screen.queue.len();
    if screen.resize_due {
        screen = resize_model(shared, screen);
    }
    screen.turn = Turn::Anyone;
    let take = screen.queue.len().min(queued).min(CHUNK);
    let chunk: Vec<u8> = screen.queue.drain(..take).collect();
    shared.screen_changed.notify_all();
    let (mut screen, fed) = lend(shared, screen, |model| {
        let output = model.feed(&chunk);
        (output, model.in_frame())
    });
    if let Some((output, in_frame)) = fed {
        // In the hold that has the model back: a repaint cannot come between.
        screen.views.give(&output);
        screen.in_frame = in_frame;
        screen.stale_since.get_or_insert_with(Instant::now);
    }
    screen
}

/// The thread `term-parse-<id>`: it ends when the terminal has ended and the queue is empty, or
/// when the screen is unavailable.
pub(super) fn parse(shared: &Shared) {
    let mut screen = shared.screen();
    while !shared.look(&mut screen) {
        screen = match next_step(shared, &screen) {
            Step::Resize => resize_model(shared, screen),
            Step::Facts => read_screen(shared, screen).0,
            Step::Feed => feed_model(shared, screen),
            Step::End => return,
            Step::Wait(limit) => shared.screen_wait(screen, limit),
        };
    }
}

/// The thread `term-write-<id>`: it writes what is typed, and ends with the terminal. Bytes stay
/// in the queue until they are written, so the queue's bound holds them too.
pub(super) fn write(shared: &Shared) {
    let mut input = None;
    loop {
        let typed = shared.typed();
        let idle = |typed: &mut Typed| {
            !typed.ended && (typed.queue.is_empty() || (input.is_none() && typed.input.is_none()))
        };
        let waited = shared.typed_changed.wait_while(typed, idle);
        let mut typed = waited.unwrap_or_else(PoisonError::into_inner);
        if let Some(connected) = typed.input.take() {
            input = Some(connected);
        }
        if typed.ended {
            typed.queue = std::collections::VecDeque::new();
            break;
        }
        let chunk: Vec<u8> = typed.queue.iter().take(CHUNK).copied().collect();
        drop(typed);
        let Some(port) = input.as_mut() else {
            continue;
        };
        let mut written = Err(TermIoError::Closed);
        guarded(|| written = port.write(&chunk));
        let mut typed = shared.typed();
        typed.written_at = Some(Instant::now());
        match written {
            Ok(()) => {
                let done = chunk.len().min(typed.queue.len());
                drop(typed.queue.drain(..done));
                typed.left(done);
            }
            // A program that does not read loses the rest of the queue; what was already written
            // of an input stays with the program. What comes next is tried again.
            Err(TermIoError::Full) => {
                typed.queue = std::collections::VecDeque::new();
                // A part may have reached the program: the gap begins now.
                typed.left(usize::MAX);
            }
            Err(TermIoError::Closed) => {
                typed.ended = true;
                typed.queue = std::collections::VecDeque::new();
            }
        }
        shared.typed_changed.notify_all();
    }
    discard(input);
}
