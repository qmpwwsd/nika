// The one list of shortcuts: it drives the keys, the hints and the shortcuts window. A combo is its modifiers and then
// the key as `event.key` names it; a combo of one key is a single-key shortcut. Entries with one label are one row.

/** `native` combos stand in the window, but the app menu handles them. */
const native = (combos) => Object.assign(combos, { native: true });

const same = (combos) => ({ mac: combos.map((key) => ['Meta', key]), other: combos.map((key) => ['Control', key]) });

function entry(group, label, action, keys, { inText = true, inDialog = false } = {}) {
  return Object.freeze({ id: action, group, label, keys: Object.freeze(keys), action, inText, inDialog });
}

const ZOOM = 'Zoom in, zoom out, normal size';
const ANYWHERE = { inDialog: true };

export const SHORTCUTS = Object.freeze([
  entry('Go to', 'Search or run a command', 'palette', same(['K'])),
  entry('Go to', 'Dashboard', 'dashboard', same(['1'])),
  entry('Go to', 'Settings', 'settings', same([','])),
  entry('Go to', 'Back', 'back', { mac: [['Meta', '[']], other: [['Alt', 'ArrowLeft']] }, { inText: false }),
  entry('Window', 'Show or hide the sidebar', 'sidebar', same(['\\'])),
  entry('Window', ZOOM, 'zoom-in', same(['=']), ANYWHERE),
  entry('Window', ZOOM, 'zoom-out', same(['-']), ANYWHERE),
  entry('Window', ZOOM, 'zoom-reset', same(['0']), ANYWHERE),
  entry('Window', 'Close the window', 'close', { mac: native([['Meta', 'W']]), other: [['Control', 'W']] }, ANYWHERE),
  entry('Window', 'Quit nika', 'quit', { mac: native([['Meta', 'Q']]), other: [['Control', 'Q']] }, ANYWHERE),
  entry('Help', 'Keyboard shortcuts', 'shortcuts', {
    mac: [['?'], ['Meta', '/']],
    other: [['?'], ['Control', '/']],
  }),
]);
