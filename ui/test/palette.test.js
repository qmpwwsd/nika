// The command palette's parts that need no page: the list of places, the entries, their order and the moves of the
// mark. The dialog and its wiring are in palette-window.test.js.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { PAGES, SETTINGS_PAGES } from '../src/entities/site/index.js';
import { entries, moveActive, rank } from '../src/features/palette/index.js';
import { ICONS, parseRoute, ROUTES } from '../src/shared/index.js';

const KEY = 'a'.repeat(16);
const THEMES = ['Use the dark theme', 'Use the light theme', 'Follow the system theme'];

const entry = (label, kind = 'page', detail = '') => ({ id: `${kind}:${label}`, kind, label, detail });
const project = (name, key = KEY, dir = `~/w/${name}`) => ({ key, kind: 'project', name, dir, sessions: [] });
const snapshotOf = (...groups) => ({ groups });
const settingsOf = (theme) => ({ ui: { theme } });
const labels = (list) => list.map((one) => one.label);
const shown = (list, query, cap) => labels(rank(list, query, cap).shown);

/** Every action the frame gives, each recording its call in `calls`. */
function recorded(calls = []) {
  const one =
    (name) =>
    (...args) =>
      calls.push([name, ...args]);
  return { go: one('go'), theme: one('theme'), sidebar: one('sidebar'), shortcuts: one('shortcuts') };
}

test('(+) the eight pages and the nine Settings pages, each with an icon that is there', () => {
  assert.deepEqual(
    PAGES.map((page) => page.id),
    ROUTES,
  );
  assert.deepEqual(
    SETTINGS_PAGES.map((page) => [page.id, page.title]),
    [
      ['general', 'General'],
      ['models', 'Models & effort'],
      ['permissions', 'Permissions'],
      ['agents', 'Agents'],
      ['compact', 'Auto-compact'],
      ['notifications', 'Notifications'],
      ['integrations', 'Integrations'],
      ['terminal', 'Terminal'],
      ['about', 'About'],
    ],
  );
  for (const page of [...PAGES, ...SETTINGS_PAGES]) assert.ok(Object.hasOwn(ICONS, page.icon), page.icon);
});

test('(+) the entries: pages, Settings pages, actions, then projects with their folder', () => {
  const list = entries({
    snapshot: snapshotOf(project('web'), { ...project('loose'), kind: 'folder' }),
    settings: settingsOf('dark'),
    actions: recorded(),
  });
  assert.deepEqual(labels(list), [
    ...PAGES.map((page) => page.title),
    ...SETTINGS_PAGES.map((page) => `Settings: ${page.title}`),
    'Use the light theme',
    'Follow the system theme',
    'Show or hide the sidebar',
    'Keyboard shortcuts',
    'web',
  ]);
  assert.equal(list.at(-1).detail, '~/w/web');
  assert.equal(list.at(-1).kind, 'project');
  assert.equal(new Set(list.map((one) => one.id)).size, list.length);
  for (const one of list) assert.ok(Object.hasOwn(ICONS, one.icon), one.icon);
});

test('(+) each entry runs what it names', () => {
  const calls = [];
  const list = entries({
    snapshot: snapshotOf(project('web')),
    settings: settingsOf('light'),
    actions: recorded(calls),
  });
  const run = (label, ...args) => list.find((one) => one.label === label).run(...args);
  run('Agents');
  run('Settings: Auto-compact');
  run('web');
  run('Use the dark theme');
  run('Follow the system theme');
  run('Show or hide the sidebar');
  run('Keyboard shortcuts', 'the opener');
  assert.deepEqual(calls, [
    ['go', '#/agents'],
    ['go', '#/settings/compact'],
    ['go', `#/projects/${KEY}`],
    ['theme', 'dark'],
    ['theme', 'system'],
    ['sidebar'],
    ['shortcuts', 'the opener'],
  ]);
});

test('(−) without settings there is no theme entry, without a function no action', () => {
  const none = entries({ snapshot: null, settings: null, actions: recorded() });
  for (const label of THEMES) assert.ok(!labels(none).includes(label), label);
  assert.ok(labels(none).includes('Show or hide the sidebar'));
  const bare = entries({ snapshot: null, settings: settingsOf('dark'), actions: { go() {}, sidebar: 'no function' } });
  assert.equal(bare.length, PAGES.length + SETTINGS_PAGES.length);
});

test('(+) a theme that is not known leaves all three', () => {
  const list = labels(entries({ snapshot: null, settings: { ui: {} }, actions: recorded() }));
  for (const label of THEMES) assert.ok(list.includes(label), label);
});

test('(−) no entry leads to a page that is not there', () => {
  const calls = [];
  const snapshot = snapshotOf(project('web'), project('odd', 'No Route/..'), project('bare', 'b'.repeat(16), 7));
  const list = entries({ snapshot, settings: null, actions: recorded(calls) });
  assert.ok(!labels(list).includes('odd'));
  // A folder that is no text is left out, not shown as one.
  assert.equal(list.find((one) => one.label === 'bare').detail, '');
  for (const one of list.filter((e) => e.kind !== 'action')) one.run();
  assert.equal(calls.length, PAGES.length + SETTINGS_PAGES.length + 2);
  for (const [, href] of calls) assert.equal(parseRoute(href).known, true, href);
});

test('(−) a hostile project name loses its controls and marks of direction', () => {
  const snapshot = snapshotOf(project('<b>x\u202Ey\n</b>', KEY, '~/w/\u200Bz'));
  const last = entries({ snapshot, settings: null, actions: recorded() }).at(-1);
  assert.deepEqual([last.label, last.detail], ['<b>xy</b>', '~/w/z']);
});

test('(−) a project name with nothing left to show gives way to the folder, shown once', () => {
  const snapshot = snapshotOf(project('\u200B\u202E\n', KEY, '~/w/x'));
  const last = entries({ snapshot, settings: null, actions: recorded() }).at(-1);
  assert.deepEqual([last.label, last.detail], ['~/w/x', '']);
});

test('(+) ranking: the four tiers, then the kind, then the given order', () => {
  const list = [
    entry('Other', 'page', '~/w/logs'),
    entry('Catalog', 'page'),
    entry('See the log', 'project'),
    entry('Logbook', 'project'),
    entry('Log in', 'action'),
    entry('Old-log', 'setting'),
    entry('Login', 'page'),
    entry('Logs', 'page'),
  ];
  assert.deepEqual(shown(list, 'LOG'), [
    'Login',
    'Logs',
    'Log in',
    'Logbook',
    'Old-log',
    'See the log',
    'Catalog',
    'Other',
  ]);
});

test('(+) a query of several words matches from the start of a word', () => {
  const list = [entry('Misuse the dark'), entry('Use the dark theme', 'action')];
  assert.deepEqual(shown(list, 'the dark'), ['Misuse the dark', 'Use the dark theme']);
  assert.deepEqual(shown(list, 'use the'), ['Use the dark theme', 'Misuse the dark']);
});

test('(+) an empty query lists everything by kind', () => {
  const list = [entry('p', 'project'), entry('a', 'action'), entry('s', 'setting'), entry('g', 'page')];
  for (const query of ['', '   ']) assert.deepEqual(shown(list, query), ['g', 's', 'a', 'p']);
});

test('(+) a page wins over a project of the same name', () => {
  const list = entries({ snapshot: snapshotOf(project('settings')), settings: null, actions: recorded() });
  const found = rank(list, 'settings').shown;
  assert.deepEqual([found[0].kind, found[0].label], ['page', 'Settings']);
  assert.deepEqual([found.at(-1).kind, found.at(-1).label], ['project', 'settings']);
});

test('(−) regex characters are text; an unknown query matches nothing', () => {
  const list = [entry('a.b (c) [d]*', 'project'), entry('axb', 'project')];
  assert.deepEqual(shown(list, '.b (c) [d]*'), ['a.b (c) [d]*']);
  for (const query of ['.*', '(', '\\', 'zzz']) {
    const found = rank([entry('abc')], query);
    assert.deepEqual([found.shown, found.total], [[], 0], query);
  }
});

test('(+) the cap keeps 50 and tells the whole number', () => {
  const list = Array.from({ length: 73 }, (_, i) => entry(`p${i}`, 'project'));
  const found = rank(list, '');
  assert.deepEqual([found.shown.length, found.total, found.shown.at(-1).label], [50, 73, 'p49']);
  assert.equal(rank(list, '', 2).shown.length, 2);
  assert.equal(rank(list.slice(0, 50), '').total, 50);
});

test('(+) down and up stop at the ends; an empty list has no active option', () => {
  assert.equal(moveActive(0, 3, 'ArrowDown'), 1);
  assert.equal(moveActive(2, 3, 'ArrowDown'), 2);
  assert.equal(moveActive(2, 3, 'ArrowUp'), 1);
  assert.equal(moveActive(0, 3, 'ArrowUp'), 0);
  for (const key of ['ArrowDown', 'ArrowUp', 'Home']) assert.equal(moveActive(-1, 0, key), -1, key);
});

test('(−) Home, End and letters leave the mark where it is', () => {
  for (const key of ['Home', 'End', 'a', 'Tab']) assert.equal(moveActive(1, 3, key), 1, key);
});
