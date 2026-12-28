//! Rigs over the real screen model with one thing changed: it breaks, or it reads at no cost.

use std::cell::OnceCell;

use super::*;

/// The real screen model, changed as its fields say.
struct Changed {
    inner: Box<dyn ScreenModel>,
    /// It panics when fed this.
    breaks_on: Option<&'static [u8]>,
    /// The first reading of a running turn, which stands for every later one.
    kept: Option<OnceCell<Reading>>,
}

impl ScreenModel for Changed {
    fn feed(&mut self, bytes: &[u8]) -> Output {
        if let Some(pattern) = self.breaks_on {
            let mut parts = bytes.windows(pattern.len());
            assert!(!parts.any(|part| part == pattern), "the parser broke");
        }
        self.inner.feed(bytes)
    }

    fn resize(&mut self, size: TermSize) {
        self.inner.resize(size);
    }

    fn reading(&self) -> Reading {
        let Some(kept) = &self.kept else {
            return self.inner.reading();
        };
        if let Some(reading) = kept.get() {
            return reading.clone();
        }
        let reading = self.inner.reading();
        if reading.busy {
            let _ = kept.set(reading.clone());
        }
        reading
    }

    fn repaint(&self, view: View) -> Vec<u8> {
        self.inner.repaint(view)
    }

    fn in_frame(&self) -> bool {
        self.inner.in_frame()
    }
}

impl Rig {
    /// A rig whose screen is lost once the program writes `pattern`.
    pub(crate) fn breaks_on(setup: Setup, pattern: &'static [u8]) -> Self {
        Self::changed(setup, Some(pattern), None)
    }

    /// A rig that reads a running turn at no cost, and goes on showing it when it is over.
    pub(crate) fn reads_fast(setup: Setup) -> Self {
        Self::changed(setup, None, Some(OnceCell::new()))
    }

    fn changed(
        setup: Setup,
        breaks_on: Option<&'static [u8]>,
        kept: Option<OnceCell<Reading>>,
    ) -> Self {
        let screen = Changed {
            inner: vt_screen(),
            breaks_on,
            kept,
        };
        let screen = Box::new(screen);
        Self::over(screen, setup, Vec::new(), Waits::default(), None)
    }
}
