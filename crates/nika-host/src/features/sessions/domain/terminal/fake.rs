//! [`FakeScreen`], [`FakeInput`] and [`FakeResize`]: the terminal's ports as a test sees them.
//! Built for tests only. They live in `domain` because both the tests of `app` and the contract
//! suite of `infra` use them, and neither layer may name the other.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{Output, ScreenModel, Screens, TermInput, TermIoError, TermResize, TermSize, View};
use crate::features::sessions::domain::reading::{Ask, Reading, idle_reading};

/// What a fake screen was told.
#[derive(Debug, Default)]
pub(crate) struct ScreenRecord {
    /// Every byte fed to it, in order.
    pub(crate) fed: Vec<u8>,
    /// Every size it was given.
    pub(crate) sizes: Vec<TermSize>,
    /// The size it had at each reading of its facts.
    pub(crate) read_at: Vec<Option<TermSize>>,
    /// Whether it was dropped.
    pub(crate) dropped: bool,
}

/// What the fake ports of the program were told.
#[derive(Debug, Default)]
pub(crate) struct PortRecord {
    /// Every byte of every write, added when the write starts.
    pub(crate) written: Vec<u8>,
    /// Every size the program was given.
    pub(crate) sizes: Vec<TermSize>,
    /// Whether the input was dropped.
    pub(crate) input_dropped: bool,
    /// Whether the resize port was dropped.
    pub(crate) resize_dropped: bool,
}

/// The lock of a record. A test that panicked leaves it readable.
pub(crate) fn read<T>(record: &Mutex<T>) -> MutexGuard<'_, T> {
    record.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `bytes` holds `pattern`.
fn holds(bytes: &[u8], pattern: &[u8]) -> bool {
    bytes.windows(pattern.len()).any(|window| window == pattern)
}

/// What a test runs inside a call of a fake.
type Hook = Box<dyn FnMut(&[u8]) + Send>;

/// A screen that keeps what it is fed. `<` or `ESC [ ? 2026 h` opens a frame and `>` or
/// `ESC [ ? 2026 l` closes it; a `?` makes it need the user.
#[derive(Default)]
pub(crate) struct FakeScreen {
    record: Arc<Mutex<ScreenRecord>>,
    panic_on: Option<&'static [u8]>,
    block_on: Option<(&'static [u8], Receiver<()>)>,
    on_feed: Option<Hook>,
    on_repaint: Option<Mutex<Box<dyn FnMut() + Send>>>,
    on_resize: Option<Box<dyn FnMut(TermSize) + Send>>,
    app_suffix: &'static [u8],
    in_frame: bool,
    needs_you: bool,
    panic_on_reading: bool,
}

impl FakeScreen {
    /// The record the test reads.
    pub(crate) fn record(&self) -> Arc<Mutex<ScreenRecord>> {
        Arc::clone(&self.record)
    }

    /// Panics when fed `pattern`, with the fed text in the message.
    pub(crate) fn panic_on(mut self, pattern: &'static [u8]) -> Self {
        self.panic_on = Some(pattern);
        self
    }

    /// Panics in every reading of the screen.
    pub(crate) fn panic_on_reading(mut self) -> Self {
        self.panic_on_reading = true;
        self
    }

    /// Stays inside the call that is fed `pattern` until `gate` gets a value or is dropped.
    pub(crate) fn block_on(mut self, pattern: &'static [u8], gate: Receiver<()>) -> Self {
        self.block_on = Some((pattern, gate));
        self
    }

    /// Runs `hook` inside every call of `feed`.
    pub(crate) fn on_feed(mut self, hook: impl FnMut(&[u8]) + Send + 'static) -> Self {
        self.on_feed = Some(Box::new(hook));
        self
    }

    /// Runs `hook` inside every call of `repaint`.
    pub(crate) fn on_repaint(mut self, hook: impl FnMut() + Send + 'static) -> Self {
        self.on_repaint = Some(Mutex::new(Box::new(hook)));
        self
    }

    /// Runs `hook` inside every call of `resize`, with the size it gives.
    pub(crate) fn on_resize(mut self, hook: impl FnMut(TermSize) + Send + 'static) -> Self {
        self.on_resize = Some(Box::new(hook));
        self
    }

    /// Puts `suffix` behind the output for app views.
    pub(crate) fn app_suffix(mut self, suffix: &'static [u8]) -> Self {
        self.app_suffix = suffix;
        self
    }
}

impl ScreenModel for FakeScreen {
    fn feed(&mut self, bytes: &[u8]) -> Output {
        read(&self.record).fed.extend_from_slice(bytes);
        if let Some(hook) = self.on_feed.as_mut() {
            hook(bytes);
        }
        if let Some(pattern) = self.panic_on {
            assert!(
                !holds(bytes, pattern),
                "parser broke on {}",
                String::from_utf8_lossy(bytes)
            );
        }
        if let Some((pattern, gate)) = &self.block_on
            && holds(bytes, pattern)
        {
            // A dropped sender lets go too: a test that fails leaves no thread behind.
            let _ = gate.recv();
        }
        for byte in bytes {
            match byte {
                b'<' => self.in_frame = true,
                b'>' => self.in_frame = false,
                b'?' => self.needs_you = true,
                _ => {}
            }
        }
        if holds(bytes, b"\x1b[?2026h") {
            self.in_frame = true;
        }
        if holds(bytes, b"\x1b[?2026l") {
            self.in_frame = false;
        }
        Output {
            attach: bytes.to_vec(),
            app: [bytes, self.app_suffix].concat(),
        }
    }

    fn resize(&mut self, size: TermSize) {
        read(&self.record).sizes.push(size);
        if let Some(hook) = self.on_resize.as_mut() {
            hook(size);
        }
    }

    fn reading(&self) -> Reading {
        assert!(!self.panic_on_reading, "the reader broke");
        let mut record = read(&self.record);
        let size = record.sizes.last().copied();
        record.read_at.push(size);
        Reading {
            ask: self.needs_you.then_some(Ask::Confirm),
            ..idle_reading()
        }
    }

    fn repaint(&self, _: View) -> Vec<u8> {
        if let Some(hook) = self.on_repaint.as_ref() {
            (read(hook))();
        }
        read(&self.record).fed.clone()
    }

    fn in_frame(&self) -> bool {
        self.in_frame
    }
}

impl Drop for FakeScreen {
    fn drop(&mut self) {
        read(&self.record).dropped = true;
    }
}

/// Makes a plain [`FakeScreen`] for each new terminal.
pub(crate) struct FakeScreens;

impl Screens for FakeScreens {
    fn open(&self) -> Box<dyn ScreenModel> {
        Box::new(FakeScreen::default())
    }
}

/// An input that keeps what is written to it.
pub(crate) struct FakeInput {
    record: Arc<Mutex<PortRecord>>,
    on_write: Option<Hook>,
    refusal: Option<TermIoError>,
}

impl FakeInput {
    /// An input that writes into `record`.
    pub(crate) fn new(record: &Arc<Mutex<PortRecord>>) -> Self {
        Self {
            record: Arc::clone(record),
            on_write: None,
            refusal: None,
        }
    }

    /// Answers every write with `error`.
    pub(crate) fn refusing(mut self, error: TermIoError) -> Self {
        self.refusal = Some(error);
        self
    }

    /// Runs `hook` inside every write.
    pub(crate) fn on_write(mut self, hook: impl FnMut(&[u8]) + Send + 'static) -> Self {
        self.on_write = Some(Box::new(hook));
        self
    }
}

impl TermInput for FakeInput {
    fn write(&mut self, bytes: &[u8]) -> Result<(), TermIoError> {
        read(&self.record).written.extend_from_slice(bytes);
        if let Some(hook) = self.on_write.as_mut() {
            hook(bytes);
        }
        self.refusal.map_or(Ok(()), Err)
    }
}

impl Drop for FakeInput {
    fn drop(&mut self) {
        read(&self.record).input_dropped = true;
    }
}

/// A resize port that keeps the sizes it is given.
pub(crate) struct FakeResize {
    record: Arc<Mutex<PortRecord>>,
    on_resize: Option<Box<dyn FnMut() + Send>>,
    refusal: Option<TermIoError>,
}

impl FakeResize {
    /// A port that writes into `record`.
    pub(crate) fn new(record: &Arc<Mutex<PortRecord>>) -> Self {
        Self {
            record: Arc::clone(record),
            on_resize: None,
            refusal: None,
        }
    }

    /// Answers the first resize with `error`, and takes the later ones.
    pub(crate) fn refusing_once(mut self, error: TermIoError) -> Self {
        self.refusal = Some(error);
        self
    }

    /// Runs `hook` inside every resize, before it returns.
    pub(crate) fn on_resize(mut self, hook: impl FnMut() + Send + 'static) -> Self {
        self.on_resize = Some(Box::new(hook));
        self
    }
}

impl TermResize for FakeResize {
    fn resize(&mut self, size: TermSize) -> Result<(), TermIoError> {
        read(&self.record).sizes.push(size);
        if let Some(hook) = self.on_resize.as_mut() {
            hook();
        }
        self.refusal.take().map_or(Ok(()), Err)
    }
}

impl Drop for FakeResize {
    fn drop(&mut self) {
        read(&self.record).resize_dropped = true;
    }
}
