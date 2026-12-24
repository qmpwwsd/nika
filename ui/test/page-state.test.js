// The page states and the banner: their words, their one action and how a pressed action waits.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { after, before, test } from 'node:test';
import { PAGES } from '../src/app/frame.js';
import { button, disable, ICONS, ROUTES } from '../src/shared/index.js';
import { banner, pageState, stateText } from '../src/widgets/page-state/index.js';
import { parseSheet } from './contrast.js';
import { installDom } from './fake-dom.js';

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());

const settle = () => new Promise((resolve) => setImmediate(resolve));
const nameOf = (button) => button.querySelector('.btn-label').textContent;

const LATER = 'This page comes with a later version of nika.';

// Kind, detail, title, text, action.
const STATES = [
  ['loading', {}, 'Loading', 'Reading your sessions.', null],
  ['empty', { text: 'No reports.', action: null }, 'Nothing here yet', 'No reports.', null],
  ['empty', { text: 'No reports.', action: 'Refresh' }, 'Nothing here yet', 'No reports.', 'Refresh'],
  ['error', { code: 'timeout' }, 'Could not load this page', 'The host answered with an error (timeout).', 'Try again'],
  [
    'unreadable',
    {},
    "Claude's session folder cannot be read",
    'nika shows no sessions until it can. Run nika doctor in a terminal to see why.',
    'Try again',
  ],
  [
    'offline',
    {},
    "nika's host is not running",
    'Your agents run inside the host. Start it to see them.',
    "Start nika's host",
  ],
  [
    'mismatch',
    { agents: 3 },
    'nika was updated',
    'Restart the host to use this version. This ends 3 agents.',
    'Restart the host…',
  ],
  [
    'no-projects',
    {},
    'Add your first project',
    'Pick a folder with a git repository. nika lists the Claude sessions in it.',
    'Add a project',
  ],
  ['no-claude', {}, 'Claude Code was not found', 'Install Claude Code, then try again.', 'Try again'],
  [
    'untrusted',
    {},
    'This folder is not trusted yet',
    'Open it once in Claude Code and accept the trust question.',
    null,
  ],
];

test('(+) each state has one heading, words and at most one action', () => {
  for (const [kind, detail, title, text, action] of STATES) {
    const el = pageState(kind, { detail });
    assert.deepEqual(
      el.querySelectorAll('h2').map((h2) => h2.textContent),
      [title],
      kind,
    );
    assert.equal(el.querySelector('h1'), null, kind);
    assert.equal(el.querySelector('p').textContent, text, kind);
    assert.deepEqual(el.querySelectorAll('button').map(nameOf), action === null ? [] : [action], kind);
  }
});

test('(+) loading is busy, with rows a screen reader does not hear', () => {
  const el = pageState('loading');
  assert.equal(el.getAttribute('aria-busy'), 'true');
  const rows = el.querySelector('.skeleton');
  assert.equal(rows.getAttribute('aria-hidden'), 'true');
  assert.equal(rows.querySelectorAll('.skeleton-row').length, 3);
  assert.equal(el.accName, 'LoadingReading your sessions.');
  assert.equal(pageState('untrusted').getAttribute('aria-busy'), null);
});

test('(+) the command of the unreadable state is code', () => {
  assert.equal(pageState('unreadable').querySelector('code').textContent, 'nika doctor');
});

test('(+) mismatch names the number of agents', () => {
  const ends = (agents) => stateText('mismatch', { agents }).words.join('');
  assert.equal(ends(1), 'Restart the host to use this version. This ends 1 agent.');
  assert.equal(ends(0), 'Restart the host to use this version. This ends 0 agents.');
  assert.equal(ends(12), 'Restart the host to use this version. This ends 12 agents.');
  for (const agents of [null, undefined, '3', -1, 1.5]) {
    assert.equal(ends(agents), 'Restart the host to use this version. This ends the agents that run now.', `${agents}`);
  }
});

test('(−) an error shows its code, never the detail', () => {
  const shown = (detail) => pageState('error', { detail }).textContent;
  const secret = { code: 'internal', detail: 'w/secret', reason: 'gone' };
  assert.equal(shown(secret), 'Could not load this pageThe host answered with an error (internal).Try again');
  for (const code of [undefined, null, 7, 'No such file', '<b>', 'x'.repeat(65)]) {
    assert.match(shown({ code }), /\(internal\)\./, `${code}`);
  }
});

test('(−) a given text is text', () => {
  const el = pageState('empty', { detail: { text: '<img src=x>', action: null } });
  assert.equal(el.querySelector('p').textContent, '<img src=x>');
  assert.equal(el.querySelector('img'), null);
});

test('(−) an unknown kind of state or banner throws', () => {
  for (const kind of ['ready', 'constructor', 'toString', undefined]) {
    assert.throws(() => pageState(kind), /state/, `${kind}`);
    assert.throws(() => banner({ kind, icon: 'info', text: 'x' }), /banner/, `${kind}`);
  }
});

test('(+) a banner has its icon, words and action; only an error is an alert', () => {
  let presses = 0;
  const action = { label: 'Retry', onClick: () => presses++, busy: false };
  for (const [kind, role] of [
    ['info', 'status'],
    ['warn', 'status'],
    ['error', 'alert'],
  ]) {
    const el = banner({ kind, icon: 'info', text: 'Words.', action });
    assert.equal(el.getAttribute('role'), role, kind);
    assert.equal(el.matches(`.banner.banner-${kind}`), true);
    assert.equal(el.querySelector('.icon').getAttribute('aria-hidden'), 'true');
    assert.equal(el.querySelector('p').textContent, 'Words.');
    el.querySelector('button').click();
  }
  assert.equal(presses, 3);
  assert.equal(banner({ kind: 'info', icon: 'info', text: 'x', action: null }).querySelector('button'), null);
});

test('(+) a banner whose action runs already is busy', () => {
  let presses = 0;
  const action = { label: 'Retry', onClick: () => presses++, busy: true };
  const button = banner({ kind: 'warn', icon: 'info', text: 'x', action }).querySelector('button');
  assert.equal(button.getAttribute('aria-disabled'), 'true');
  assert.equal(button.querySelector('.why').textContent, 'Working…');
  button.click();
  assert.equal(presses, 0);
});

test('(+) an action shows busy and is not sent twice', async () => {
  const waiting = [];
  let calls = 0;
  const onAction = () => {
    calls++;
    return new Promise((resolve, reject) => waiting.push({ resolve, reject }));
  };
  const button = pageState('offline', { onAction }).querySelector('button');
  for (const end of ['resolve', 'reject']) {
    button.click();
    button.click();
    assert.equal(button.getAttribute('aria-disabled'), 'true');
    assert.equal(button.querySelector('.why').textContent, 'Working…');
    assert.equal(button.getAttribute('aria-label'), "Start nika's host");
    await settle();
    waiting.at(-1)[end]();
    await settle();
    assert.equal(button.getAttribute('aria-disabled'), null, end);
    assert.equal(button.getAttribute('aria-label'), null, end);
    assert.equal(button.getAttribute('aria-describedby'), null, end);
    assert.equal(button.querySelector('.why'), null, end);
  }
  assert.equal(calls, 2);
});

test('(+) undoing a reason gives back the name an icon button had', () => {
  const el = button({ label: 'Close', icon: 'x', iconOnly: true });
  disable(el, { label: 'Close', why: 'Working…' })();
  assert.equal(el.getAttribute('aria-label'), 'Close');
  assert.equal(el.getAttribute('aria-describedby'), null);
});

test('(−) an action that throws, or a button taken away, breaks nothing', async () => {
  const thrown = pageState('offline', {
    onAction: () => {
      throw new Error('no');
    },
  }).querySelector('button');
  thrown.click();
  await settle();
  assert.equal(thrown.getAttribute('aria-disabled'), null);
  const waiting = [];
  const el = pageState('offline', { onAction: () => new Promise((resolve) => waiting.push(resolve)) });
  document.body.replaceChildren(el);
  el.querySelector('button').click();
  await settle();
  el.remove();
  waiting[0]();
  await settle();
  assert.equal(el.querySelector('button').getAttribute('aria-disabled'), null);
});

test('(+) every route has a page with a title and an icon', () => {
  const icons = ['dashboard', 'folder', 'bot', 'workflow', 'activity', 'reports', 'bell', 'settings'];
  assert.deepEqual(Object.keys(PAGES), ROUTES);
  assert.deepEqual(
    ROUTES.map((name) => PAGES[name].icon),
    icons,
  );
  assert.ok(icons.every((name) => Object.hasOwn(ICONS, name)));
  assert.deepEqual(
    ROUTES.map((name) => PAGES[name].title),
    ['Dashboard', 'Projects', 'Agents', 'Workflows', 'Activity', 'Reports', 'Notifications', 'Settings'],
  );
  assert.deepEqual(
    ROUTES.filter((name) => PAGES[name].sessions),
    ['dashboard', 'projects', 'agents'],
  );
});

test('(+) each page says it comes later; Notifications names the bell, Settings is empty', () => {
  for (const name of ROUTES) {
    const el = PAGES[name].render({});
    if (name === 'settings') {
      assert.equal(el.textContent, '', name);
      continue;
    }
    const text = name === 'notifications' ? 'Open the bell for what needs you.' : LATER;
    assert.equal(el.querySelector('h2').textContent, 'Nothing here yet', name);
    assert.equal(el.querySelector('p').textContent, text, name);
    assert.equal(el.querySelector('button'), null, name);
  }
});

const rulesOf = (file) => parseSheet(fs.readFileSync(new URL(`../src/styles/${file}`, import.meta.url), 'utf8')).rules;
const declared = (selector) =>
  Object.fromEntries(
    rulesOf('base.css')
      .filter((rule) => rule.selector === selector)
      .flatMap((rule) => rule.decls),
  );

test('(+) the skip link is out of sight until it has focus, then on top at the top left', () => {
  assert.equal(declared('.skip:not(:focus)')['clip-path'], 'inset(50%)');
  assert.equal(declared('.skip:not(:focus)').width, '1px');
  const shown = declared('.skip');
  assert.deepEqual([shown.position, shown.top, shown.left], ['absolute', 'var(--sp-2)', 'var(--sp-2)']);
  assert.ok(Number(shown['z-index']) > 0);
  assert.deepEqual(declared('.skip:focus'), {});
});
