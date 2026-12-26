//! [`type_command`]: nika types a slash command of its own into Claude's empty box and presses
//! Enter once it reads back.
//!
//! Every stroke rests on a reading of its own, with nothing asked: a letter can answer a
//! question. A stroke that is refused as `screen-changed` was not sent, so it is read and checked
//! again. Whatever stops the command, nika removes what it typed, through the interrupt slot: an
//! interrupt refuses all that the holder of the lock still sends.

use std::cell::Cell;
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::error::ConflictReason;

use super::{Editor, GuardedWriter, Hands, Held, Interrupt, Refused};
use crate::features::sessions::domain::press::{NamedKey, Stroke};
use crate::features::sessions::domain::reading::{BoxText, Reading, VimRead};

/// How often the screen is read for what a stroke should give, and how far apart.
const TRIES: u8 = 4;
const EVERY: Duration = Duration::from_millis(150);

/// How often one stroke is tried while the screen changes before the gate.
const ROUNDS: u8 = 5;

/// How many C-u the cleanup sends at most: each clears one row of the box.
const CLEAN_ROUNDS: u8 = 6;

/// How long the cleanup waits for the interrupt slot, and how often it asks for it.
const SLOT_WAIT: Duration = Duration::from_secs(1);
const SLOT_LOOK: Duration = Duration::from_millis(5);

/// Why the command did not go, and whether nika's own text may still be in the terminal.
/// `left == false`: nika had typed nothing, or the box read empty. It is no proof that Claude
/// draws nothing later.
#[cfg_attr(not(test), expect(dead_code, reason = "used by E5.1 T10b"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Untyped {
    pub(crate) why: Refused,
    pub(crate) left: bool,
}

/// Types `command`, which starts with `/`, into the empty box and presses Enter once it reads
/// back. `last` looks at the reading right before Enter; its refusal removes the text.
///
/// # Errors
///
/// [`Untyped`]: Enter did not go out.
#[cfg_attr(not(test), expect(dead_code, reason = "used by E5.1 T10b"))]
pub(crate) fn type_command(
    hands: &Held<'_>,
    command: &str,
    last: &dyn Fn(&Reading) -> Result<(), Refused>,
) -> Result<(), Untyped> {
    let mut typing = Typing { hands, own: None };
    typing.run(command, last).map_err(|why| {
        let left = typing.own.is_some_and(|own| remove(hands.writer, own));
        Untyped { why, left }
    })
}

/// One command on its way.
struct Typing<'a, 'w> {
    hands: &'a Held<'w>,
    /// What nika has typed and no reading has shown to be gone.
    own: Option<&'a str>,
}

impl<'a> Typing<'a, '_> {
    fn run(
        &mut self,
        command: &'a str,
        last: &dyn Fn(&Reading) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        let rest = command.strip_prefix('/').ok_or(Refused::Unavailable)?;
        let first = self.hands.read()?;
        may_start(&first)?;
        let vim = first.vim == Some(VimRead::Normal) || self.hands.writer.editor() == Editor::Vim;
        if in_insert(&first) {
            self.whole(command)?;
        } else if vim {
            self.enter_insert()?;
            self.whole(command)?;
        } else {
            self.probe(command, rest)?;
        }
        self.confirm(command, last)
    }

    /// Nothing shows vim: `/` alone first, which in vim's normal mode opens the history search.
    fn probe(&mut self, command: &'a str, rest: &'a str) -> Result<(), Refused> {
        self.press(Stroke::Text("/"), may_start)?;
        self.own = Some("/");
        let shown = self.wait(|on| on.history || on.box_reads("/"))?;
        if !shown.history {
            if shown.vim.is_none() {
                self.hands.writer.learned(Editor::Plain);
            }
            if !rest.is_empty() {
                self.press(Stroke::Text(rest), |on| {
                    must(on.box_reads("/") && !on.asks())
                })?;
                self.own = Some(command);
            }
            return Ok(());
        }
        self.hands.writer.learned(Editor::Vim);
        self.press(Stroke::Key(NamedKey::Escape), |on| {
            must(on.history && !on.asks())
        })?;
        self.wait(|on| empty(on) && !on.history)?;
        // The history search took the slash.
        self.own = None;
        self.enter_insert()?;
        self.whole(command)
    }

    /// `i`, unless INSERT shows already.
    fn enter_insert(&mut self) -> Result<(), Refused> {
        if in_insert(&*self.hands.read()?) {
            return Ok(());
        }
        self.press(Stroke::Text("i"), |on| must(empty(on) && !in_insert(on)))?;
        self.own = Some("i");
        // Whether the last reading showed the `i` as text of a box with no vim mark.
        let as_text = Cell::new(false);
        let shown = self.hands.read_until(TRIES, EVERY, |on| {
            as_text.set(on.vim.is_none() && on.box_reads("i"));
            in_insert(on)
        })?;
        let Some(shown) = shown else {
            if as_text.get() {
                self.hands.writer.learned(Editor::Plain);
            }
            return Err(Refused::Why(ConflictReason::ModeUnknown));
        };
        // Text in the box: the `i` may be part of it, so it stays nika's to remove.
        must(empty_box(&shown))?;
        self.own = None;
        Ok(())
    }

    /// The whole command in one write, into the empty box of vim's insert mode.
    fn whole(&mut self, command: &'a str) -> Result<(), Refused> {
        self.press(Stroke::Text(command), |on| must(empty(on) && in_insert(on)))?;
        self.own = Some(command);
        Ok(())
    }

    /// Enter, once the box reads the command and `last` agrees.
    fn confirm(
        &self,
        command: &str,
        last: &dyn Fn(&Reading) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        self.wait(|on| on.box_reads(command))?;
        self.press(Stroke::Key(NamedKey::Enter), |on| {
            must(on.box_reads(command) && !on.asks())?;
            last(on)
        })
    }

    /// The reading that shows `done`, or `not-at-prompt`.
    fn wait(&self, done: impl Fn(&Reading) -> bool) -> Result<Reading, Refused> {
        let found = self.hands.read_until(TRIES, EVERY, done)?;
        let found = found.ok_or(Refused::Why(ConflictReason::NotAtPrompt))?;
        Ok(found.reading)
    }

    /// Reads, asks `ready` and sends `stroke`; again while the screen changes before the gate.
    fn press(
        &self,
        stroke: Stroke<'_>,
        ready: impl Fn(&Reading) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        for _ in 0..ROUNDS {
            let on = self.hands.read()?;
            ready(&on)?;
            match self.hands.send(on, stroke) {
                Err(Refused::Why(ConflictReason::ScreenChanged)) => {}
                sent => return sent,
            }
        }
        Err(Refused::Why(ConflictReason::ScreenChanged))
    }
}

fn in_insert(on: &Reading) -> bool {
    on.vim == Some(VimRead::Insert)
}

fn must(holds: bool) -> Result<(), Refused> {
    let not = Refused::Why(ConflictReason::NotAtPrompt);
    holds.then_some(()).ok_or(not)
}

/// The box of a message with no text of the user's; dim text of Claude is none.
fn empty_box(on: &Reading) -> bool {
    let input = on.input.as_ref();
    input.is_some_and(|input| !input.shell && input.text == BoxText::Empty)
}

/// An empty box with nothing asked.
fn empty(on: &Reading) -> bool {
    empty_box(on) && !on.asks()
}

/// Whether nika may type a command of its own.
fn may_start(on: &Reading) -> Result<(), Refused> {
    let text = on.input.as_ref().filter(|input| !input.shell);
    let why = match text.map(|input| &input.text) {
        None | Some(BoxText::Unreadable) => ConflictReason::InputUnreadable,
        Some(BoxText::Text(_)) => ConflictReason::InputNotEmpty,
        Some(BoxText::Empty) if on.asks() => ConflictReason::PromptOpen,
        Some(BoxText::Empty) => return Ok(()),
    };
    Err(Refused::Why(why))
}

/// Whether the box holds only the start of `own`. Spaces do not count: a wrap may drop one.
#[cfg_attr(not(test), expect(dead_code, reason = "used by E5.1 T10b"))]
fn own_start(on: &Reading, own: &str) -> bool {
    let squash = |text: &str| text.replace([' ', '\u{a0}'], "");
    let held = on.input.as_ref().filter(|input| !input.shell);
    let Some(BoxText::Text(held)) = held.map(|input| &input.text) else {
        return false;
    };
    let held = squash(held);
    !held.is_empty() && squash(own).starts_with(&held)
}

/// Removes nika's own text, row by row; whether some of it may be left.
fn remove(writer: &GuardedWriter, own: &str) -> bool {
    let Some(hands) = slot(writer) else {
        return true;
    };
    clear(&hands, own).unwrap_or(true)
}

/// The interrupt slot, once it is free; `None` when it stays taken.
fn slot(writer: &GuardedWriter) -> Option<Interrupt<'_>> {
    let since: Instant = writer.clock.now();
    loop {
        match writer.interrupt() {
            Ok(hands) => return Some(hands),
            Err(Refused::Why(ConflictReason::Stopping)) => {}
            Err(_) => return None,
        }
        if writer.clock.now().saturating_duration_since(since) >= SLOT_WAIT {
            return None;
        }
        thread::sleep(SLOT_LOOK);
    }
}

/// A C-u for each reading that shows a start of `own` and nothing asked. `Ok(false)`: the box
/// reads empty.
fn clear(hands: &Interrupt<'_>, own: &str) -> Result<bool, Refused> {
    for round in 0..=CLEAN_ROUNDS {
        if round > 0 {
            thread::sleep(EVERY);
        }
        let mut on = hands.read()?;
        if empty(&on) {
            // Claude may not have drawn the text yet.
            thread::sleep(EVERY);
            on = hands.read()?;
        }
        if empty(&on) {
            return Ok(false);
        }
        if on.asks() || !own_start(&on, own) || round == CLEAN_ROUNDS {
            break;
        }
        match hands.send(on, Stroke::Key(NamedKey::CtrlU)) {
            Ok(()) | Err(Refused::Why(ConflictReason::ScreenChanged)) => {}
            Err(refused) => return Err(refused),
        }
    }
    Ok(true)
}

// Two attributes: clippy knows test code by `cfg(test)` alone.
#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod tests;
