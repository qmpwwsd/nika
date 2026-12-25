// About of Settings: what the shell and the link say, the folders with Copy, and doctor.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { after, before, beforeEach, mock, test } from 'node:test';
import { about } from '../src/pages/settings/about.js';
import { SECTIONS } from '../src/pages/settings/sections.js';
import { linkWords } from '../src/widgets/sidebar/index.js';
import { mountDom, parts, reset, start } from './settings-app.js';
import { clear, draw, hintOf, rowOf, titleOf } from './settings-section.js';

let restore;
before(() => {
  restore = mountDom();
});
after(() => restore());
beforeEach(() => {
  clear();
  reset();
  mock.timers.reset();
  delete navigator.clipboard;
});
after(() => delete navigator.clipboard);

const SHELL = { version: '9.9.9-test', config_dir: '~/w/config', state_dir: '~/w/state' };
const STATE = { link: { state: 'online' }, shell: SHELL };
const UNKNOWN = 'Not known yet';
const FAILED = 'Could not copy this.';

const shownIn = (row) => row.el.querySelector('.set-value').textContent;
const copyOf = (row) => row.el.querySelector('button');
const saidOf = (row) => row.el.querySelector('[role="status"]').textContent;
const drawn = (state = STATE) => draw(about, { state });
/** A clipboard that keeps what it is given, or refuses it. */
function clipboard(write) {
  const written = [];
  const writeText = (text) => {
    written.push(text);
    return write ? write(text) : Promise.resolve();
  };
  Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
  return written;
}
const done = () => new Promise((resolve) => setImmediate(resolve));
async function press(row) {
  copyOf(row).click();
  await done();
}

test('(+) About has its rows, with no path and no Protocol', () => {
  const made = drawn();
  assert.deepEqual(made.rows.map(titleOf), ['Version', 'Host', 'Settings folder', 'State folder', 'Run doctor']);
  assert.deepEqual(
    made.rows.map((row) => row.path),
    [null, null, null, null, null],
  );
  assert.equal(SECTIONS.find((one) => one.id === 'about').render, about.render);
  for (const row of made.rows) assert.ok(made.el.contains(row.el));
});

test('(+) the version and the folders come from the shell and follow it', () => {
  const made = drawn();
  assert.equal(shownIn(rowOf(made, 'Version')), '9.9.9-test');
  assert.equal(shownIn(rowOf(made, 'Settings folder')), '~/w/config');
  assert.equal(shownIn(rowOf(made, 'State folder')), '~/w/state');
  made.store.set({ shell: { ...SHELL, version: '10.0.0', state_dir: null } });
  assert.equal(shownIn(rowOf(made, 'Version')), '10.0.0');
  assert.equal(shownIn(rowOf(made, 'State folder')), UNKNOWN);
  assert.equal(copyOf(rowOf(made, 'State folder')).hidden, true);
});

test('(−) before the shell answered a row says so and offers no copy', () => {
  const made = drawn({ link: { state: 'connecting' }, shell: null });
  for (const name of ['Version', 'Settings folder', 'State folder']) {
    assert.equal(shownIn(rowOf(made, name)), UNKNOWN, name);
  }
  assert.equal(copyOf(rowOf(made, 'Settings folder')).hidden, true);
  made.store.set({ shell: SHELL });
  assert.equal(copyOf(rowOf(made, 'Settings folder')).hidden, false);
});

test('(+) Host says the link in the words of the sidebar', () => {
  const made = drawn();
  for (const state of ['online', 'offline', 'mismatch', 'connecting']) {
    made.store.set({ link: { state } });
    assert.equal(shownIn(rowOf(made, 'Host')), linkWords(state), state);
  }
  assert.equal(linkWords('online'), 'Host running');
  assert.equal(linkWords('offline'), 'Host not reachable');
});

/** Every file of `dir` below the source of the page that ends in `.js`. */
const scripts = (dir) =>
  fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const at = new URL(`${entry.name}${entry.isDirectory() ? '/' : ''}`, dir);
    if (entry.isDirectory()) return scripts(at);
    return entry.name.endsWith('.js') ? [at] : [];
  });

/** A script without its comment lines: one may name a numbered rule, such as WCAG 1.4.13. */
const codeOf = (file) => fs.readFileSync(file, 'utf8').replace(/^\s*(\/\/|\/\*|\*).*$/gm, '');

test('(−) no version number is written in a script of the page', () => {
  const files = scripts(new URL('../src/', import.meta.url));
  assert.ok(files.length > 20);
  const found = files.filter((file) => /\d+\.\d+\.\d+/.test(codeOf(file)));
  assert.deepEqual(found.map(String), []);
});

test('(−) folders show ~, never a home path', async () => {
  await start({ hash: '#/settings/about', sections: SECTIONS });
  const values = parts('.set-value').map((el) => el.textContent);
  assert.equal(values[0], '1.0.0');
  assert.equal(values.length, 4);
  for (const folder of values.slice(2)) assert.match(folder, /^~\//);
});

test('(+) Copy writes exactly the text shown and says so for 4 s', async () => {
  mock.timers.enable({ apis: ['setTimeout'] });
  const written = clipboard();
  const made = drawn();
  const row = rowOf(made, 'Settings folder');
  assert.equal(copyOf(row).getAttribute('aria-label'), 'Copy Settings folder');
  assert.equal(saidOf(row), '');
  await press(row);
  assert.deepEqual(written, ['~/w/config']);
  assert.equal(saidOf(row), 'Copied');
  mock.timers.tick(3999);
  assert.equal(saidOf(row), 'Copied');
  await press(row);
  mock.timers.tick(3999);
  assert.equal(saidOf(row), 'Copied');
  mock.timers.tick(1);
  assert.equal(saidOf(row), '');
  await press(rowOf(made, 'State folder'));
  assert.deepEqual(written.at(-1), '~/w/state');
});

test('(−) Copy gives the path as the shell said it, the row shows it cleaned', async () => {
  const written = clipboard();
  const raw = '~/w\u202e/config';
  const made = drawn({ link: { state: 'online' }, shell: { ...SHELL, config_dir: raw } });
  const row = rowOf(made, 'Settings folder');
  assert.equal(shownIn(row).includes('\u202e'), false);
  await press(row);
  assert.deepEqual(written, [raw]);
});

test('(−) a refused copy, or no clipboard, says so', async () => {
  clipboard(() => Promise.reject(new Error('denied')));
  const made = drawn();
  const row = rowOf(made, 'Settings folder');
  await press(row);
  assert.equal(saidOf(row), FAILED);
  delete navigator.clipboard;
  const bare = rowOf(drawn(), 'State folder');
  await press(bare);
  assert.equal(saidOf(bare), FAILED);
});

test('(−) a row that stopped says nothing and keeps no timer', async () => {
  mock.timers.enable({ apis: ['setTimeout'] });
  let answer;
  clipboard(
    () =>
      new Promise((resolve) => {
        answer = resolve;
      }),
  );
  const made = drawn();
  const row = rowOf(made, 'Settings folder');
  await press(row);
  row.stop();
  answer();
  await done();
  assert.equal(saidOf(row), '');
  clipboard();
  const other = rowOf(made, 'State folder');
  await press(other);
  other.stop();
  mock.timers.tick(4000);
  assert.equal(saidOf(other), 'Copied');
});

test('(−) doctor is disabled and says why', () => {
  const row = rowOf(drawn(), 'Run doctor');
  assert.equal(hintOf(row), 'Checks nika, Claude and your folders');
  const run = row.el.querySelector('button');
  assert.equal(run.getAttribute('aria-disabled'), 'true');
  assert.equal(run.querySelector('.why').textContent, 'Comes in a later version.');
});
