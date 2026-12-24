// The page's theme: applied from the browser's store before the host answers, and from the host's setting after.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { applyTheme, createTheme } from '../src/shared/index.js';
import { El, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';
import { filesOf } from './scan.js';

const settle = () => new Promise((resolve) => setImmediate(resolve));
const fakeDoc = () => ({ documentElement: new El('html') });
const shown = (doc) => doc.documentElement.getAttribute('data-theme');

/** A store in memory that records each write. */
function store(value) {
  const kept = new Map(value === undefined ? [] : [['nika.theme', value]]);
  const writes = [];
  return {
    writes,
    getItem: (key) => kept.get(key) ?? null,
    setItem(key, next) {
      writes.push([key, next]);
      kept.set(key, next);
    },
  };
}

function setup({ stored, storage = store(stored), tell = () => Promise.resolve(null) } = {}) {
  const doc = fakeDoc();
  const told = [];
  const bridge = {
    theme(name) {
      told.push(name);
      return tell(name);
    },
  };
  return { doc, storage, told, theme: createTheme({ doc, storage, bridge }) };
}

test('(+) light and dark mark the root element, system and anything else leave it to the system', () => {
  const doc = fakeDoc();
  for (const theme of ['light', 'dark']) {
    applyTheme(doc, theme);
    assert.equal(shown(doc), theme);
  }
  for (const theme of ['system', 'blue', 'DARK', '', null, undefined, {}]) {
    applyTheme(doc, 'dark');
    applyTheme(doc, theme);
    assert.equal(shown(doc), null, String(theme));
  }
});

test('(+) the theme is applied from storage before the first render', () => {
  for (const stored of ['light', 'dark']) {
    const { doc, theme, told, storage } = setup({ stored });
    theme.start();
    assert.equal(shown(doc), stored);
    assert.deepEqual([told, storage.writes], [[], []]);
  }
});

test('(−) a stored value that is no theme is ignored', () => {
  for (const stored of ['blue', 'DARK', '', 'dark ', undefined]) {
    const { doc, theme } = setup({ stored });
    doc.documentElement.setAttribute('data-theme', 'light');
    theme.start();
    assert.equal(shown(doc), 'light', String(stored));
  }
});

test('(−) a storage that throws changes nothing', async () => {
  const refuse = () => {
    throw new Error('storage');
  };
  for (const storage of [{ getItem: refuse, setItem: refuse }, null]) {
    const { doc, theme, told } = setup({ storage });
    theme.start();
    assert.equal(shown(doc), null);
    theme.set('dark');
    await settle();
    assert.equal(shown(doc), 'dark');
    assert.deepEqual(told, ['dark']);
  }
});

test('(+) set applies, stores and tells the shell', () => {
  const { doc, theme, told, storage } = setup();
  theme.set('dark');
  theme.set('dark');
  assert.equal(shown(doc), 'dark');
  assert.deepEqual(storage.writes, [['nika.theme', 'dark']]);
  assert.deepEqual(told, ['dark']);
  theme.set('system');
  assert.equal(shown(doc), null);
  assert.deepEqual(storage.writes.at(-1), ['nika.theme', 'system']);
  theme.set('dark');
  assert.deepEqual(told, ['dark', 'system', 'dark']);
});

test('(+) a stored theme is still told to the shell once', () => {
  const { theme, told } = setup({ stored: 'dark' });
  theme.start();
  theme.set('dark');
  theme.set('dark');
  assert.deepEqual(told, ['dark']);
});

test('(−) set with a value that is no theme changes, stores and sends nothing', () => {
  const { doc, theme, told, storage } = setup();
  theme.set('light');
  for (const value of ['blue', 'DARK', '', null, undefined, 5, {}, ['dark']]) theme.set(value);
  assert.equal(shown(doc), 'light');
  assert.deepEqual([told, storage.writes], [['light'], [['nika.theme', 'light']]]);
});

test('(−) a shell that refuses or fails is no unhandled rejection', async () => {
  const unhandled = [];
  const listen = (reason) => unhandled.push(reason);
  process.on('unhandledRejection', listen);
  try {
    const refusing = setup({ tell: () => Promise.reject(new Error('refused')) });
    refusing.theme.set('dark');
    const failing = setup({
      tell: () => {
        throw new Error('failed');
      },
    });
    failing.theme.set('dark');
    await settle();
    assert.deepEqual(unhandled, []);
    assert.deepEqual([shown(refusing.doc), shown(failing.doc)], ['dark', 'dark']);
  } finally {
    process.off('unhandledRejection', listen);
  }
});

test('(−) after stop nothing changes', () => {
  const { doc, theme, told, storage } = setup({ stored: 'light' });
  theme.stop();
  theme.start();
  theme.set('dark');
  assert.equal(shown(doc), null);
  assert.deepEqual([told, storage.writes], [[], []]);
});

// app/index.js runs when it is imported, so each case imports its own copy.
let restore;
let copies = 0;
before(() => {
  restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
});
after(() => restore());

/** Runs app/index.js in a window of the shell whose `localStorage` property is read by `read`. */
async function startIndex(read) {
  const app = new El('div');
  app.setAttribute('id', 'app');
  document.body.replaceChildren(app);
  document.documentElement.removeAttribute('data-theme');
  const host = createFakeHost({ fixtures: FIXTURES, ops: JSON.parse(FIXTURES['ops.json']), scenario: 'loading' });
  const win = fakeWindow();
  win.__TAURI__ = { core: { invoke: host.invoke }, event: { listen: host.listen } };
  Object.defineProperty(win, 'localStorage', { get: read });
  globalThis.window = win;
  try {
    copies += 1;
    await import(`../src/app/index.js?copy=${copies}`);
    await settle();
  } finally {
    delete globalThis.window;
  }
}

test("(+) the page gets the browser's store", async () => {
  await startIndex(() => store('dark'));
  assert.equal(document.documentElement.getAttribute('data-theme'), 'dark');
});

test('(−) a browser that refuses its store still gets the page', async () => {
  await startIndex(() => {
    throw new Error('SecurityError');
  });
  assert.equal(document.body.querySelector('h1').textContent, 'Dashboard');
  assert.equal(document.documentElement.getAttribute('data-theme'), null);
});

test("(+) the preview keeps its theme in memory, never in the browser's store", () => {
  const dev = new URL('../dev/', import.meta.url);
  const sources = filesOf(fileURLToPath(dev), '.js').map((file) => fs.readFileSync(file, 'utf8'));
  assert.ok(sources.length > 1);
  assert.ok(sources.every((text) => !/localStorage|sessionStorage|indexedDB/.test(text)));
  assert.match(fs.readFileSync(new URL('main.js', dev), 'utf8'), /boot\(\{[^}]*\bstorage\b/);
});
