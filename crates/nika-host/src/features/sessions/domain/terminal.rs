//! An agent's terminal as plain values and ports: the size, what the screen model is asked, and
//! the input and size of the program. `app::terminal` guards and drives them.

use std::fmt;

#[cfg(test)]
pub(crate) mod fake;

/// The columns a terminal may have.
const COLS: std::ops::RangeInclusive<u16> = 40..=400;

/// The rows a terminal may have.
const ROWS: std::ops::RangeInclusive<u16> = 10..=200;

/// The size of a terminal, inside the bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TermSize {
    cols: u16,
    rows: u16,
}

impl TermSize {
    /// What a terminal has before anyone claims a size.
    pub(crate) const DEFAULT: Self = Self {
        cols: 120,
        rows: 40,
    };

    /// A size of `cols` by `rows`; `None` outside 40 to 400 by 10 to 200.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.2 T8 and T10 make sizes from claims")
    )]
    pub(crate) fn new(cols: u16, rows: u16) -> Option<Self> {
        (COLS.contains(&cols) && ROWS.contains(&rows)).then_some(Self { cols, rows })
    }

    /// The columns.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.2 T8 gives the size to the model")
    )]
    pub(crate) const fn cols(self) -> u16 {
        self.cols
    }

    /// The rows.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.2 T8 gives the size to the model")
    )]
    pub(crate) const fn rows(self) -> u16 {
        self.rows
    }
}

/// Which viewer the output is for: the two filter profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(dead_code, reason = "E4.2 T7 makes repaints")]
pub(crate) enum View {
    /// A terminal of the user's, through the CLI.
    Attach,
    /// The app's view.
    App,
}

/// What one read of output gives the viewers. It holds screen text: `Debug` gives its lengths.
pub(crate) struct Output {
    /// For attach viewers.
    pub(crate) attach: Vec<u8>,
    /// For app views.
    pub(crate) app: Vec<u8>,
}

impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Output")
            .field("attach", &self.attach.len())
            .field("app", &self.app.len())
            .finish()
    }
}

/// What the host reads of a screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ScreenFacts {
    /// The program asks the user something.
    pub(crate) needs_you: bool,
}

/// The picture of a terminal's screen. A call may panic or never return: `app::terminal` guards
/// each one.
pub(crate) trait ScreenModel: Send {
    /// Takes `bytes` of output and gives what the viewers get.
    fn feed(&mut self, bytes: &[u8]) -> Output;
    /// Takes the new size.
    fn resize(&mut self, size: TermSize);
    /// What the screen says now.
    fn facts(&self) -> ScreenFacts;
    /// The bytes that draw the screen anew for `view`.
    #[expect(dead_code, reason = "E4.2 T7 repaints viewers")]
    fn repaint(&self, view: View) -> Vec<u8>;
    /// Whether the program is in the middle of drawing a frame.
    fn in_frame(&self) -> bool;
}

/// Why typed input or a size did not reach the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TermIoError {
    /// The terminal or the program has ended.
    #[cfg_attr(not(test), expect(dead_code, reason = "E4.2 T8 adapters give it"))]
    Closed,
    /// The program does not read its input.
    #[cfg_attr(not(test), expect(dead_code, reason = "E4.2 T8 adapters give it"))]
    Full,
}

/// The input of the program.
pub(crate) trait TermInput: Send {
    /// Writes all of `bytes`; it may wait for the program to read.
    fn write(&mut self, bytes: &[u8]) -> Result<(), TermIoError>;
}

/// The size of the program's terminal.
pub(crate) trait TermResize: Send {
    /// Gives the terminal `size`; it may wait.
    fn resize(&mut self, size: TermSize) -> Result<(), TermIoError>;
}

/// What the PTY adapter sees of a terminal.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "E4.2 T8 the PTY adapter uses it")
)]
pub(crate) trait TerminalSink: Send + Sync {
    /// The program has started: its input and size.
    fn connect(&self, input: Box<dyn TermInput>, resize: Box<dyn TermResize>);
    /// Output of the program, in order. It may wait for room.
    fn feed(&self, bytes: &[u8]);
    /// The terminal has ended. It never waits.
    fn end(&self);
}

#[cfg(test)]
mod tests {
    use super::TermSize;

    #[test]
    fn pos_a_size_inside_the_bounds_is_taken() {
        for (cols, rows) in [(40, 10), (400, 200), (120, 40)] {
            let size = TermSize::new(cols, rows).unwrap();
            assert_eq!((size.cols(), size.rows()), (cols, rows));
        }
        assert_eq!(Some(TermSize::DEFAULT), TermSize::new(120, 40));
    }

    #[test]
    fn neg_a_size_outside_the_bounds_is_none() {
        for (cols, rows) in [(39, 10), (401, 10), (40, 9), (40, 201), (0, 0)] {
            assert_eq!(TermSize::new(cols, rows), None, "{cols}x{rows}");
        }
    }
}
