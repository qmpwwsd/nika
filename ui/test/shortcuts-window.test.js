// The shortcuts window and the shortcuts wired into the page, through boot over the fake host.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { createShortcuts, openShortcuts } from '../src/features/shortcuts/index.js';
import { createBridge, createStore, h } from '../src/shared/index.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const OPS = JSON.parse(FIXTURES['ops.json']);
const NARROW = '(max-width: 56.25rem)';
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

const settle = () => new Promise((resolve) => setImmediate(resolve));
const part = (selector) => document.body.querySelector(selector);
const parts = (selector) => document.body.querySelectorAll(selector);
const said = () => part('[id="say"]').textContent;
const button = (text) => parts('button').find((el) => el.textContent === text);
const footer = () => part('.side-shortcuts');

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

/** `createShortcuts` alone on the fake page. */
function wired({ actions }) {
  const win = Object.assign(fakeWindow(), { navigator: { platform: PLATFORMS.mac } });
  const store = createStore({ settings: null });
  const stop = createShortcuts({ doc: document, win, store, actions });
  running.push(stop);
  const plain = h('button', { type: 'button' }, 'Plain');
  document.body.append(plain);
  return { store, stop, plain };
}

/**
 * The whole page over the fake host. `actions` are more handlers than the page has, `window(args, real)` may replace
 * what a command of the shell answers; `commands` records them and `backs` counts the calls of history.back.
 */
async function start({ scenario = 'busy', platform = PLATFORMS.mac, hash = '', actions = {}, window = null } = {}) {
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario });
  const commands = [];
  const invoke = (command, args) => {
    const real = () => host.invoke(command, args);
    if (command !== 'window' || args.action === 'state') return real();
    commands.push(args.action);
    return window ? window(args, real) : real();
  };
  const win = Object.assign(fakeWindow(hash), { navigator: { platform } });
  const seen = { backs: 0 };
  win.history.back = () => seen.backs++;
  const bridge = createBridge({ invoke, listen: host.listen });
  const app = await boot({ bridge, doc: document, win, actions });
  let stopped = false;
  const stop = () => {
    if (!stopped) app.stop();
    stopped = true;
  };
  running.push(stop);
  await settle();
  return { app, host, win, commands, seen, stop };
}

/** A press on the focused element, or on the body. */
const hit = (key, ...mods) => press(document.activeElement ?? document.body, key, ...mods);

test('(+) the keys run the actions of the page', async () => {
  // Without the palette's handler, to show that a shortcut with none stays the browser's.
  const { app, win, commands, seen } = await start({ platform: PLATFORMS.linux, actions: { palette: undefined } });
  assert.equal(hit(',', CTRL).defaultPrevented, true);
  assert.equal(app.router.current().page, 'settings');
  hit('1', CTRL);
  assert.equal(win.location.hash, '#/dashboard');
  hit('ArrowLeft', ALT);
  assert.equal(seen.backs, 1);
  const rail = () => part('.side').className.includes('side-rail');
  assert.equal(rail(), false);
  hit('\\', CTRL);
  assert.equal(rail(), true);
  for (const key of ['=', '-', '0', 'w']) hit(key, CTRL);
  assert.deepEqual(commands, ['zoom-in', 'zoom-out', 'zoom-reset', 'close']);
  hit('?', SHIFT);
  assert.equal(part('.dialog-title').textContent, 'Keyboard shortcuts');
  // No handler yet: the key stays the browser's.
  part('dialog').close();
  await settle();
  assert.equal(hit('k', CTRL).defaultPrevented, false);
});

test('(−) a refused or failed call of the window is said', async () => {
  for (const answer of [
    () => Promise.reject({ code: 'invalid' }),
    () => {
      throw new Error('no shell');
    },
  ]) {
    const { stop } = await start({ platform: PLATFORMS.linux, window: answer });
    assert.equal(hit('=', CTRL).defaultPrevented, true);
    await settle();
    assert.equal(said(), 'That did not work. Try again.');
    stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

test('(−) an action without a handler has no row and no hint', async () => {
  await start({ actions: { palette: undefined } });
  assert.equal(part('.topbar-search'), null);
  assert.equal(parts('[aria-keyshortcuts]').length, 0);
  footer().click();
  const labels = parts('tbody').flatMap((body) => body.children.map((row) => row.firstElementChild.textContent));
  assert.ok(labels.includes('Dashboard'));
  assert.ok(!labels.includes('Search or run a command'));
});

test('(−) a handler that is no function gives no search button', async () => {
  await start({ actions: { palette: 'not a function' } });
  assert.equal(part('.topbar-search'), null);
});

test('(−) without a handler at all the window has no table', () => {
  wired({ actions: { palette: 'not a function' } });
  openShortcuts({ doc: document, store: createStore({ settings: null }), router: null, opener: null });
  assert.equal(parts('table').length, 0);
  assert.equal(parts('kbd').length, 0);
});

/** The event of an `aria-keyshortcuts` value such as `Meta+K`. */
function eventOfAria(aria) {
  const mods = { Meta: META, Control: CTRL, Alt: ALT, Shift: SHIFT };
  const keys = aria.split('+');
  const key = keys.pop();
  return keyEvent(key.length === 1 ? key.toLowerCase() : key, ...keys.map((name) => mods[name]));
}

test('(+) every hint on the page has a handler', async () => {
  for (const platform of Object.values(PLATFORMS)) {
    let ran = 0;
    const { stop } = await start({ platform, actions: { palette: () => ran++ } });
    const hinted = parts('[aria-keyshortcuts]');
    assert.ok(hinted.length > 0, platform);
    for (const el of hinted) {
      const before = ran;
      const event = eventOfAria(el.getAttribute('aria-keyshortcuts'));
      el.dispatchEvent(event);
      assert.equal(event.defaultPrevented, true, platform);
      assert.equal(ran, before + 1, platform);
    }
    const search = part('.topbar-search');
    search.click();
    assert.equal(ran, hinted.length + 1);
    footer().click();
    assert.match(part('dialog').textContent, /Search or run a command/);
    stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

/** What the window lists: per group its name and, per row, the label and the keys as their `kbd`s. */
const listed = () =>
  parts('table').map((table) => [
    table.querySelector('caption').textContent,
    table
      .querySelector('tbody')
      .children.map((row) => [row.children[0].textContent, row.querySelectorAll('kbd').map((el) => el.textContent)]),
  ]);

test('(+) the window lists the groups, shows the setting and gives the focus back', async () => {
  const { app } = await start();
  // A click does not focus a button in every webview: the button is still where the focus goes back.
  footer().click();
  assert.equal(part('.dialog-title').textContent, 'Keyboard shortcuts');
  assert.deepEqual(listed(), [
    [
      'Go to',
      [
        ['Search or run a command', ['⌘', 'K']],
        ['Dashboard', ['⌘', '1']],
        ['Settings', ['⌘', ',']],
        ['Back', ['⌘', '[']],
      ],
    ],
    [
      'Window',
      [
        ['Show or hide the sidebar', ['⌘', '\\']],
        ['Zoom in, zoom out, normal size', ['⌘', '=', '⌘', '-', '⌘', '0']],
        ['Close the window', ['⌘', 'W']],
        ['Quit nika', ['⌘', 'Q']],
      ],
    ],
    ['Help', [['Keyboard shortcuts', ['?', '⌘', '/']]]],
  ]);
  for (const th of parts('th')) assert.equal(th.getAttribute('scope'), 'col');
  assert.equal(parts('th').length, 6);
  assert.match(part('dialog').textContent, /Single-key shortcuts are on\./);
  button('Close').click();
  assert.equal(part('dialog'), null);
  assert.equal(document.activeElement, footer());

  app.store.set({ settings: { ...app.store.get().settings, ui: { singleKeyShortcuts: false } } });
  footer().click();
  assert.match(part('dialog').textContent, /Single-key shortcuts are off\./);
  part('dialog').pressEscape();
  await settle();
  assert.equal(document.activeElement, footer());
});

test('(+) the keys of the other platforms stand in the window', async () => {
  await start({ platform: PLATFORMS.windows });
  footer().click();
  const rows = Object.fromEntries(listed().flatMap(([, list]) => list));
  assert.deepEqual(rows.Back, ['Alt', '←']);
  assert.deepEqual(rows['Close the window'], ['Ctrl', 'W']);
  assert.deepEqual(rows['Keyboard shortcuts'], ['?', 'Ctrl', '/']);
});

test('(+) "Change in Settings" closes the window and opens the general settings', async () => {
  const { app, win } = await start();
  footer().click();
  button('Change in Settings').click();
  assert.equal(part('dialog'), null);
  assert.equal(win.location.hash, '#/settings/general');
  assert.deepEqual([app.router.current().page, app.router.current().id], ['settings', 'general']);
  assert.equal(document.activeElement, part('main').querySelector('h1'));
});

test('(−) opening it twice shows one window', () => {
  const { plain, store } = wired({ actions: { dashboard: () => {} } });
  const open = () => openShortcuts({ doc: document, store, router: null, opener: plain });
  const first = open();
  assert.equal(open(), first);
  assert.equal(parts('dialog').length, 1);
  first.close();
  assert.equal(parts('dialog').length, 0);
  open();
  assert.equal(parts('dialog').length, 1);
  // Closed by itself, it can be opened again.
  part('dialog').pressEscape();
  open();
  assert.equal(parts('dialog').length, 1);
});

test('(+) the footer button is there in every state of the link and has a tooltip in the rail', async () => {
  const { host, win } = await start();
  const el = footer();
  assert.equal(el.getAttribute('aria-label'), 'Keyboard shortcuts');
  assert.ok(part('.side').contains(el));
  assert.equal(el.getAttribute('data-tip'), null);
  for (const state of ['connecting', 'offline', 'mismatch', 'online']) {
    host.push({ ev: 'shell.link', data: { state, reason: null, agents: null } });
    assert.equal(footer(), el, state);
  }
  win.media(NARROW, true);
  assert.equal(el.getAttribute('data-tip'), 'Keyboard shortcuts');
  assert.equal(el.getAttribute('data-tip-side'), 'right');
});

test('(−) after stop nothing listens', async () => {
  const before = document.count();
  const { commands, stop } = await start({ platform: PLATFORMS.linux });
  stop();
  assert.equal(document.count(), before);
  assert.equal(press(document.body, '=', CTRL).defaultPrevented, false);
  assert.deepEqual(commands, []);
  const alone = wired({ actions: { dashboard: () => assert.fail('stopped') } });
  alone.stop();
  press(alone.plain, '1', META);
  assert.equal(document.count(), before);
});

test('(−) with single-key shortcuts off the window leaves "?" out', async () => {
  const { app } = await start();
  app.store.set({ settings: { ...app.store.get().settings, ui: { singleKeyShortcuts: false } } });
  footer().click();
  assert.deepEqual(Object.fromEntries(listed().flatMap(([, list]) => list))['Keyboard shortcuts'], ['⌘', '/']);
  const cell = parts('tbody').at(-1).firstElementChild.children[1];
  assert.equal(cell.textContent, '⌘/');
});

test('(+) the first focus in the window is on Close', async () => {
  await start();
  footer().click();
  const texts = part('.dialog-actions').children.map((el) => el.textContent);
  assert.deepEqual(texts, ['Change in Settings', 'Close']);
  assert.equal(document.activeElement, button('Close'));
});

test('(+) after "?" the focus goes back to what had it', async () => {
  await start();
  const link = part('.side').querySelectorAll('a').at(-1);
  link.focus();
  hit('?', SHIFT);
  button('Close').click();
  assert.equal(document.activeElement, link);
});

test('(−) after stop the window has no row', () => {
  const { stop, store } = wired({ actions: { dashboard: () => {} } });
  stop();
  openShortcuts({ doc: document, store, router: null, opener: null });
  assert.equal(parts('table').length, 0);
});
