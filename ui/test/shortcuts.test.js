// The one list of shortcuts: which keys run what and the hints. The keys are tried on the matcher alone and on
// `createShortcuts`; the window and the wiring are in shortcuts-window.test.js.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { createShortcuts, hint, isMac, matchKey, SHORTCUTS } from '../src/features/shortcuts/index.js';
import { createStore, h, openDialog } from '../src/shared/index.js';
import { createMenu } from '../src/shared/ui/menu.js';
import { createPopover } from '../src/shared/ui/popover.js';
import { createTopbar } from '../src/widgets/topbar/index.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const PLATFORMS = { mac: 'MacIntel', windows: 'Win32', linux: 'Linux x86_64' };

let restore;
const running = [];
before(() => {
  restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
});
after(() => restore());
beforeEach(() => {
  for (const stop of running.splice(0)) stop();
  focus.el = null;
  document.body.replaceChildren(h('div', { id: 'app' }));
});

const META = { metaKey: true };
const CTRL = { ctrlKey: true };
const ALT = { altKey: true };
const SHIFT = { shiftKey: true };

/** A keydown as the browser sends it, with no modifier but those of `mods`. */
const keyEvent = (key, ...mods) => ({
  type: 'keydown',
  bubbles: true,
  defaultPrevented: false,
  isComposing: false,
  repeat: false,
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  getModifierState: () => false,
  ...Object.assign({}, ...mods),
  key,
});

/** Presses a key on `target`; the event tells afterwards whether it was taken. */
function press(target, key, ...mods) {
  const event = keyEvent(key, ...mods);
  target.dispatchEvent(event);
  return event;
}

const match = (event, { mac = true, inText = false, dialogOpen = false, single = true } = {}) =>
  matchKey(event, { mac, inText, dialogOpen, single });

// Each row of the table: the action and the events that run it.
const KEYS = {
  mac: [
    ['palette', 'k', META],
    ['palette', 'K', META],
    ['dashboard', '1', META],
    ['settings', ',', META],
    ['back', '[', META],
    ['sidebar', '\\', META],
    ['zoom-in', '=', META],
    ['zoom-in', '+', META, SHIFT],
    ['zoom-out', '-', META],
    ['zoom-reset', '0', META],
    ['shortcuts', '?', SHIFT],
    ['shortcuts', '/', META],
    // On a layout where the character needs Shift.
    ['shortcuts', '/', META, SHIFT],
    ['sidebar', '\\', META, SHIFT],
  ],
  other: [
    ['palette', 'k', CTRL],
    ['dashboard', '1', CTRL],
    ['settings', ',', CTRL],
    ['back', 'ArrowLeft', ALT],
    ['sidebar', '\\', CTRL],
    ['zoom-in', '=', CTRL],
    ['zoom-in', '+', CTRL, SHIFT],
    ['zoom-out', '-', CTRL],
    ['zoom-reset', '0', CTRL],
    ['close', 'w', CTRL],
    ['quit', 'q', CTRL],
    ['shortcuts', '?', SHIFT],
    ['shortcuts', '/', CTRL],
  ],
};

test('(+) each row matches its own keys on both platforms', () => {
  for (const [platform, rows] of Object.entries(KEYS)) {
    for (const [action, key, ...mods] of rows) {
      assert.equal(match(keyEvent(key, ...mods), { mac: platform === 'mac' }), action, `${platform} ${key}`);
    }
  }
});

test('(+) the list holds the table', () => {
  assert.ok(Object.isFrozen(SHORTCUTS) && SHORTCUTS.every((one) => Object.isFrozen(one)));
  const rows = [...new Set(SHORTCUTS.map(({ group, label }) => `${group}: ${label}`))];
  assert.deepEqual(rows, [
    'Go to: Search or run a command',
    'Go to: Dashboard',
    'Go to: Settings',
    'Go to: Back',
    'Window: Show or hide the sidebar',
    'Window: Zoom in, zoom out, normal size',
    'Window: Close the window',
    'Window: Quit nika',
    'Help: Keyboard shortcuts',
  ]);
  const close = SHORTCUTS.find(({ action }) => action === 'close');
  assert.equal(close.keys.mac.native, true);
  assert.deepEqual([...close.keys.mac], [['Meta', 'W']]);
  const quit = SHORTCUTS.find(({ action }) => action === 'quit');
  assert.equal(quit.keys.mac.native, true);
  assert.deepEqual([...quit.keys.mac], [['Meta', 'Q']]);
  assert.deepEqual([...quit.keys.other], [['Control', 'Q']]);
});

test('(−) the other platform’s modifier, an extra modifier and other keys match nothing', () => {
  for (const [platform, rows] of Object.entries(KEYS)) {
    const mac = platform === 'mac';
    const foreign = mac ? CTRL : META;
    for (const [action, key, ...mods] of rows) {
      const where = `${platform} ${action} ${key}`;
      const own = Object.assign({}, ...mods);
      const extra = [foreign, ...[META, CTRL, ALT].filter((mod) => !(Object.keys(mod)[0] in own))];
      for (const mod of extra) assert.equal(match(keyEvent(key, own, mod), { mac }), null, where);
      // A letter or a named key with Shift is another key; a character may need Shift.
      if (/^(?:[a-z]|ArrowLeft)$/i.test(key)) assert.equal(match(keyEvent(key, own, SHIFT), { mac }), null, where);
      const altGraph = { getModifierState: (name) => name === 'AltGraph' };
      assert.equal(match(keyEvent(key, own, altGraph), { mac }), null, where);
    }
    const mod = mac ? META : CTRL;
    for (const key of ['j', '2', 'Enter', 'Escape', 'ArrowRight']) {
      assert.equal(match(keyEvent(key, mod), { mac }), null, key);
    }
    // No modifier: only "?" is a key of its own.
    for (const key of ['k', '1', '/', '-', '=', '[', 'ArrowLeft']) assert.equal(match(keyEvent(key), { mac }), null);
  }
  // The app menu closes the window on macOS.
  assert.equal(match(keyEvent('w', META)), null);
});

test('(−) composing and typing are left alone', () => {
  for (const [action, key, ...mods] of KEYS.mac) {
    assert.equal(match(keyEvent(key, ...mods, { isComposing: true })), null, action);
    assert.equal(match(keyEvent(key, ...mods, { defaultPrevented: true })), null, action);
  }
  assert.equal(match(keyEvent('?', SHIFT), { inText: true }), null);
  assert.equal(match(keyEvent('[', META), { inText: true }), null);
  assert.equal(match(keyEvent('ArrowLeft', ALT), { mac: false, inText: true }), null);
  assert.equal(match(keyEvent('/', META), { inText: true }), 'shortcuts');
  assert.equal(match(keyEvent('1', META), { inText: true }), 'dashboard');

  const ran = [];
  const { field } = wired({ actions: { shortcuts: () => ran.push('?') } });
  const editable = h('div', null, h('span', null, 'x'));
  editable.setAttribute('contenteditable', '');
  const fields = [h('input', null), h('textarea', null), h('select', null), editable, editable.firstElementChild];
  field.append(...fields.slice(0, 4));
  for (const el of fields) assert.equal(press(el, '?', SHIFT).defaultPrevented, false, el.tag);
  assert.deepEqual(ran, []);
  editable.setAttribute('contenteditable', 'false');
  assert.equal(press(editable, '?', SHIFT).defaultPrevented, true);
  assert.deepEqual(ran, ['?']);
});

/** `createShortcuts` alone on the fake page. `ui` is `settings.ui`, or null for settings that are not read. */
function wired({ actions, platform = PLATFORMS.mac, ui = null }) {
  const win = Object.assign(fakeWindow(), { navigator: { platform } });
  const store = createStore({ settings: ui && { ui } });
  const stop = createShortcuts({ doc: document, win, store, actions });
  running.push(stop);
  const field = h('div', null);
  const plain = h('button', { type: 'button' }, 'Plain');
  document.body.append(field, plain);
  return { win, store, stop, field, plain };
}

test('(−) "?" is off with the setting off, Mod+/ is not', () => {
  assert.equal(match(keyEvent('?', SHIFT), { single: false }), null);
  assert.equal(match(keyEvent('/', META), { single: false }), 'shortcuts');
  let ran = 0;
  const { store, plain } = wired({ actions: { shortcuts: () => ran++ }, ui: { singleKeyShortcuts: false } });
  press(plain, '?', SHIFT);
  assert.equal(ran, 0);
  press(plain, '/', META);
  assert.equal(ran, 1);
  // Unknown settings count as on; the setting is read at each press.
  store.set({ settings: null });
  press(plain, '?', SHIFT);
  assert.equal(ran, 2);
});

test('(−) copy, cut, paste, undo and select all are never taken', () => {
  for (const mac of [true, false]) {
    for (const key of ['c', 'x', 'v', 'z', 'a', 'Z', 'y']) {
      const mod = mac ? META : CTRL;
      for (const inText of [true, false]) {
        assert.equal(match(keyEvent(key, mod), { mac, inText }), null, key);
        assert.equal(match(keyEvent(key, mod, SHIFT), { mac, inText }), null, key);
      }
    }
  }
});

const ALLOWED_IN_DIALOG = ['zoom-in', 'zoom-out', 'zoom-reset', 'close', 'quit'];

test('(−) with a dialog open only zoom, close and quit work', () => {
  for (const [platform, rows] of Object.entries(KEYS)) {
    for (const [action, key, ...mods] of rows) {
      const wanted = ALLOWED_IN_DIALOG.includes(action) ? action : null;
      assert.equal(match(keyEvent(key, ...mods), { mac: platform === 'mac', dialogOpen: true }), wanted, key);
    }
  }
});

test('(−) an open dialog, menu or popover holds the keyboard', () => {
  const ran = [];
  const actions = Object.fromEntries(['dashboard', 'zoom-in'].map((name) => [name, () => ran.push(name)]));
  const { win, plain } = wired({ actions });
  const menuButton = h('button', { type: 'button' }, 'Menu');
  const popoverButton = h('button', { type: 'button' }, 'Popover');
  document.body.append(menuButton, popoverButton);
  const menu = createMenu({
    doc: document,
    win,
    button: menuButton,
    label: 'Menu',
    items: [{ id: 'a', label: 'A' }],
    onPick: () => {},
  });
  const popover = createPopover({ doc: document, win, button: popoverButton, label: 'Box', render: () => 'Text' });
  const layers = [
    () => openDialog({ doc: document, title: 'A dialog', opener: plain }),
    () => openDialog({ doc: document, title: 'A dialog with no opener' }),
    () => {
      menu.open();
      return menu;
    },
    () => {
      popover.open();
      return popover;
    },
  ];
  for (const open of layers) {
    ran.length = 0;
    const layer = open();
    const inside = document.activeElement;
    assert.equal(press(inside, '1', META).defaultPrevented, false);
    assert.equal(press(inside, '=', META).defaultPrevented, true);
    assert.deepEqual(ran, ['zoom-in']);
    layer.close();
  }
  ran.length = 0;
  press(plain, '1', META);
  assert.deepEqual(ran, ['dashboard']);
});

test('(+) a held key repeats zoom and nothing else', () => {
  for (const [platform, rows] of Object.entries(KEYS)) {
    for (const [action, key, ...mods] of rows) {
      const wanted = action.startsWith('zoom-') ? action : null;
      assert.equal(match(keyEvent(key, ...mods, { repeat: true }), { mac: platform === 'mac' }), wanted, key);
    }
  }
});

test('(+) the hint of a row, for each platform', () => {
  assert.deepEqual(hint('palette', { mac: true }), { text: '⌘K', aria: 'Meta+K' });
  assert.deepEqual(hint('palette', { mac: false }), { text: 'Ctrl K', aria: 'Control+K' });
  assert.deepEqual(hint('back', { mac: false }), { text: 'Alt ←', aria: 'Alt+ArrowLeft' });
  assert.equal(isMac({ platform: PLATFORMS.mac }), true);
  for (const navigator of [{ platform: PLATFORMS.windows }, { platform: PLATFORMS.linux }, {}, undefined]) {
    assert.equal(isMac(navigator), false);
  }
});

test('(+) the search button takes its hint from the list', () => {
  for (const platform of Object.values(PLATFORMS)) {
    const mac = isMac({ platform });
    const store = createStore({ snapshot: null, link: { state: 'online' } });
    const bar = createTopbar({ store, onSearch: () => {}, searchHint: hint('palette', { mac }) });
    const search = bar.el.querySelector('button');
    assert.equal(search.getAttribute('aria-keyshortcuts'), mac ? 'Meta+K' : 'Control+K', platform);
    assert.equal(search.querySelector('.topbar-hint').textContent, mac ? '⌘K' : 'Ctrl K', platform);
    bar.stop();
  }
});

test('(−) a press without a key name matches nothing', () => {
  for (const key of [undefined, null, 229]) assert.equal(match(keyEvent(key, META)), null);
});

const at = (code) => ({ code });

test('(+) on a non-Latin keyboard the physical key counts', () => {
  for (const mac of [true, false]) {
    const mod = mac ? META : CTRL;
    for (const [key, code, action] of [
      ['л', 'KeyK', 'palette'],
      ['Л', 'KeyK', 'palette'],
      ['б', 'Comma', 'settings'],
      ['ё', 'Backslash', 'sidebar'],
    ]) {
      assert.equal(match(keyEvent(key, mod, at(code)), { mac }), action, `${key} ${code} mac ${mac}`);
    }
  }
  assert.equal(match(keyEvent('х', META, at('BracketLeft'))), 'back');
  assert.equal(match(keyEvent('ц', CTRL, at('KeyW')), { mac: false }), 'close');
});

test('(−) the physical key counts for nothing else', () => {
  for (const [name, event] of [
    ['no modifier', keyEvent('ц', at('KeyW'))],
    ['another code', keyEvent('л', CTRL, at('KeyJ'))],
    ['no code', keyEvent('л', CTRL)],
    ['Shift with a letter', keyEvent('Л', CTRL, SHIFT, at('KeyK'))],
    // As Ctrl Shift with "," or "\" on a Latin keyboard, which runs nothing.
    ['Shift on the comma key', keyEvent('Б', CTRL, SHIFT, at('Comma'))],
    ['Shift on the backslash key', keyEvent('Ё', CTRL, SHIFT, at('Backslash'))],
    ['ASCII, the code of another shortcut', keyEvent('a', CTRL, at('KeyK'))],
    // Digits and "/" never go by code.
    ['digit code', keyEvent('л', CTRL, at('Digit1'))],
    ['slash code', keyEvent('л', CTRL, at('Slash'))],
    ['more than one character', keyEvent('лл', CTRL, at('KeyK'))],
  ]) {
    assert.equal(match(event, { mac: false }), null, name);
  }
  // The character decides, not where its key is.
  assert.equal(match(keyEvent(',', CTRL, at('KeyW')), { mac: false }), 'settings');
});

test('(+) each shortcut of the table that works in a text field', () => {
  for (const [platform, rows] of Object.entries(KEYS)) {
    for (const [action, key, ...mods] of rows) {
      const wanted = action === 'back' || key === '?' ? null : action;
      const found = match(keyEvent(key, ...mods), { mac: platform === 'mac', inText: true });
      assert.equal(found, wanted, `${platform} ${action} ${key}`);
    }
  }
});
