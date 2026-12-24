// The page's theme. The stored copy is applied before the first render, so a reopened window does not flash; the host's
// setting wins when it comes.

const THEMES = ['light', 'dark', 'system'];
const KEY = 'nika.theme';

/** Marks `doc` with the chosen theme. Anything but light and dark leaves the choice to the system. */
export function applyTheme(doc, theme) {
  const root = doc.documentElement;
  if (theme === 'light' || theme === 'dark') root.setAttribute('data-theme', theme);
  else root.removeAttribute('data-theme');
}

/** The theme of `doc`. `storage` is the browser's store, or null; one that refuses is as if empty. */
export function createTheme({ doc, storage, bridge }) {
  // What the shell was told last: the stored copy is applied without telling it.
  let told = null;
  let stopped = false;

  function stored() {
    try {
      return storage?.getItem(KEY) ?? null;
    } catch {
      return null;
    }
  }

  function keep(theme) {
    try {
      storage?.setItem(KEY, theme);
    } catch {
      // Without a copy the next window starts in the system's theme until the settings arrive.
    }
  }

  return {
    start() {
      const theme = stored();
      if (!stopped && THEMES.includes(theme)) applyTheme(doc, theme);
    },
    /** Applies, stores and tells the shell. A value that is no theme changes nothing. */
    set(theme) {
      if (stopped || theme === told || !THEMES.includes(theme)) return;
      told = theme;
      applyTheme(doc, theme);
      keep(theme);
      // The page keeps its theme when the shell refuses the one of its window.
      new Promise((resolve) => resolve(bridge.theme(theme))).catch(() => {});
    },
    stop() {
      stopped = true;
    },
  };
}
