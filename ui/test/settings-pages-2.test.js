// Auto-compact, Notifications, Integrations and Terminal of Settings: their words, paths and values.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { after, before, beforeEach, test } from 'node:test';
import { compact } from '../src/pages/settings/compact.js';
import { integrations } from '../src/pages/settings/integrations.js';
import { notifications } from '../src/pages/settings/notifications.js';
import { SECTIONS } from '../src/pages/settings/sections.js';
import { terminal } from '../src/pages/settings/terminal.js';
import { installDom } from './fake-dom.js';
import {
  choose,
  clear,
  document_,
  draw,
  hintOf,
  optionsOf,
  radio,
  radios,
  rowOf,
  selectOf,
  titleOf,
} from './settings-section.js';

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());
beforeEach(clear);

const SECTION = { compact, notifications, integrations, terminal };

const THEMES = [
  ['nika', 'nika default'],
  ['catppuccin-latte', 'Catppuccin Latte'],
  ['catppuccin-frappe', 'Catppuccin Frappé'],
  ['catppuccin-macchiato', 'Catppuccin Macchiato'],
  ['catppuccin-mocha', 'Catppuccin Mocha'],
  ['tokyo-night-night', 'Tokyo Night'],
  ['tokyo-night-storm', 'Tokyo Night Storm'],
  ['tokyo-night-moon', 'Tokyo Night Moon'],
  ['tokyo-night-day', 'Tokyo Night Day'],
];
const WINDOWS = ['200K', '400K', '1M', "The model's own"];
const DAYS = ['1 day', '7 days', '30 days'];

// Title, hint, path and the words of the choices: the table of the brief.
const TABLE = {
  compact: [
    ['Auto-compact', 'Claude compacts before the context is full', 'compaction.enabled', []],
    ['Compact at', 'Compacts at 320K of 400K.', 'compaction.pct', []],
    ['Context window', 'The size the percentage counts from', 'compaction.window', WINDOWS],
  ],
  notifications: [
    ['Needs you', 'An agent waits for your answer', 'notifications.needsYou', []],
    ['Workflow failed', 'A workflow stopped with an error', 'notifications.workflowFailed', []],
  ],
  integrations: [
    ['Remote Control', 'New agents can be steered from claude.ai', 'remoteControl.enabled', []],
    ['Name prefix', "Empty uses the project's name", 'remoteControl.prefix', []],
    ['Keep attachments', 'How long files you send stay on this computer', 'attachments.keepDays', DAYS],
  ],
  terminal: [
    ['Engine', 'Takes effect when sessions open here', 'terminal.engine', ['xterm', 'Ghostty']],
    ['Colours', '', 'terminal.theme', THEMES.map(([, name]) => name)],
  ],
};

const wordsOf = (row) =>
  radios(row).length > 0 ? radios(row).map((el) => el.querySelector('.segment-label').textContent) : optionsOf(row);
const input = (row) => row.el.querySelector('input');
const spin = (row) => row.el.querySelector('[role="spinbutton"]');
const step = (row, sign) => row.el.querySelectorAll('.step')[sign === '+' ? 1 : 0];
const problemOf = (row) => row.el.querySelector('.set-problem')?.textContent ?? null;
const type = (row, text) => {
  input(row).value = text;
  input(row).fire('input');
};

test('(+) each row of the table exists with its words and its path', () => {
  for (const [id, rows] of Object.entries(TABLE)) {
    const made = draw(SECTION[id]);
    const found = made.rows.map((row) => [titleOf(row), hintOf(row), row.path, wordsOf(row)]);
    assert.deepEqual(found, rows, id);
    for (const row of made.rows) assert.ok(made.el.contains(row.el), `${id}: ${titleOf(row)} is drawn`);
  }
});

test('(+) the paths of the rows are the paths of their section, both ways', () => {
  for (const id of Object.keys(TABLE)) {
    const section = SECTIONS.find((one) => one.id === id);
    assert.equal(section.render, SECTION[id].render, id);
    const paths = draw(section).rows.map((row) => row.path);
    assert.deepEqual([...paths].sort(), [...section.paths].sort(), id);
  }
});

test('(+) each control writes its value into the draft', () => {
  const summed = draw(compact);
  rowOf(summed, 'Auto-compact').el.querySelector('[role="switch"]').click();
  assert.equal(summed.draft.get('compaction.enabled'), false);
  rowOf(summed, 'Auto-compact').el.querySelector('[role="switch"]').click();
  step(rowOf(summed, 'Compact at'), '+').click();
  assert.equal(summed.draft.get('compaction.pct'), 85);
  choose(rowOf(summed, 'Context window'), 'model');
  assert.equal(summed.draft.get('compaction.window'), 'model');
  choose(rowOf(summed, 'Context window'), '1000000');
  assert.equal(summed.draft.get('compaction.window'), 1_000_000);
  const linked = draw(integrations);
  choose(rowOf(linked, 'Keep attachments'), '30');
  assert.equal(linked.draft.get('attachments.keepDays'), 30);
  const shown = draw(terminal);
  radio(rowOf(shown, 'Engine'), 'Ghostty').click();
  choose(rowOf(shown, 'Colours'), 'catppuccin-mocha');
  assert.deepEqual(shown.draft.patch(), { terminal: { engine: 'ghostty', theme: 'catppuccin-mocha' } });
});

test('(+) the result line follows the draft, both numbers in one form', () => {
  const made = draw(compact);
  const line = () => hintOf(rowOf(made, 'Compact at'));
  const cases = [
    [80, 400_000, 'Compacts at 320K of 400K.'],
    [95, 1_000_000, 'Compacts at 950K of 1M.'],
    [50, 200_000, 'Compacts at 100K of 200K.'],
    [80, 'model', "Compacts at 80 % of the model's window."],
  ];
  for (const [pct, window, words] of cases) {
    made.draft.set('compaction.pct', pct);
    made.draft.set('compaction.window', window);
    assert.equal(line(), words);
  }
});

test('(+) a saved 45 % stays, is marked as saved, and a step goes into the range', () => {
  const made = draw(compact, { patch: { compaction: { enabled: true, pct: 45, window: 400_000 } } });
  const row = rowOf(made, 'Compact at');
  assert.equal(spin(row).textContent, '45 % (saved)');
  assert.equal(spin(row).getAttribute('aria-valuetext'), '45 % (saved)');
  assert.equal(made.draft.get('compaction.pct'), 45);
  assert.deepEqual(made.draft.changed(), []);
  assert.equal(step(row, '-').disabled, true);
  step(row, '+').click();
  assert.equal(made.draft.get('compaction.pct'), 50);
  assert.equal(spin(row).textContent, '50 %');
});

test('(+) a saved value between two steps goes to the next one either way', () => {
  for (const [sign, next] of [
    ['-', 70],
    ['+', 75],
  ]) {
    const made = draw(compact, { patch: { compaction: { enabled: true, pct: 72, window: 400_000 } } });
    const row = rowOf(made, 'Compact at');
    assert.equal(spin(row).textContent, '72 % (saved)');
    step(row, sign).click();
    assert.equal(made.draft.get('compaction.pct'), next);
  }
});

test('(+) a saved window and saved days that are no choice are kept as an extra one', () => {
  const summed = draw(compact, { patch: { compaction: { enabled: true, pct: 80, window: 300_000 } } });
  const window = rowOf(summed, 'Context window');
  assert.deepEqual(optionsOf(window), ['300K (saved)', ...WINDOWS]);
  assert.equal(selectOf(window).value, '300000');
  assert.equal(hintOf(rowOf(summed, 'Compact at')), 'Compacts at 240K of 300K.');
  choose(window, '200000');
  assert.deepEqual(optionsOf(window), ['300K (saved)', ...WINDOWS]);
  const linked = draw(integrations, { patch: { attachments: { keepDays: 2 } } });
  const days = rowOf(linked, 'Keep attachments');
  assert.deepEqual(optionsOf(days), ['2 days (saved)', ...DAYS]);
  assert.equal(selectOf(days).value, '2');
  assert.deepEqual(linked.draft.changed(), []);
  choose(days, '7');
  choose(days, '2');
  assert.equal(linked.draft.get('attachments.keepDays'), 2);
});

test('(+) a newer document gives the saved choice its place', () => {
  const made = draw(integrations);
  const days = rowOf(made, 'Keep attachments');
  const settings = document_({ attachments: { keepDays: 3 } });
  made.draft.rebase(settings);
  made.store.set({ settings });
  assert.deepEqual(optionsOf(days), ['3 days (saved)', ...DAYS]);
  assert.equal(selectOf(days).value, '3');
});

test('(−) with auto-compact off the other rows are disabled and keep their values', () => {
  const made = draw(compact);
  made.draft.set('compaction.enabled', false);
  const pct = rowOf(made, 'Compact at');
  const window = rowOf(made, 'Context window');
  for (const [row, control] of [
    [pct, spin(pct)],
    [window, selectOf(window)],
  ]) {
    assert.equal(control.getAttribute('aria-disabled'), 'true', titleOf(row));
    assert.equal(row.el.querySelector('.why').textContent, 'Auto-compact is off');
  }
  step(pct, '+').click();
  assert.equal(made.draft.get('compaction.pct'), 80);
  assert.equal(spin(pct).textContent, '80 %');
  assert.equal(selectOf(window).value, '400000');
  made.draft.set('compaction.enabled', true);
  assert.equal(spin(pct).hasAttribute('aria-disabled'), false);
  assert.equal(window.el.querySelector('.why'), null);
});

test('(−) switching auto-compact off keeps the unsaved edits of its rows', () => {
  const made = draw(compact);
  const pct = rowOf(made, 'Compact at');
  const window = rowOf(made, 'Context window');
  step(pct, '+').click();
  choose(window, 'model');
  rowOf(made, 'Auto-compact').el.querySelector('[role="switch"]').click();
  assert.equal(spin(pct).textContent, '85 %');
  assert.equal(selectOf(window).value, 'model');
  assert.deepEqual(made.draft.patch(), { compaction: { enabled: false, pct: 85, window: 'model' } });
});

test('(+) an unsaved choice stays when a newer document brings another saved one', () => {
  const made = draw(integrations, { patch: { attachments: { keepDays: 2 } } });
  const days = rowOf(made, 'Keep attachments');
  choose(days, '30');
  const settings = document_({ attachments: { keepDays: 3 } });
  made.draft.rebase(settings);
  made.store.set({ settings });
  assert.deepEqual(optionsOf(days), ['3 days (saved)', ...DAYS]);
  assert.equal(selectOf(days).value, '30');
  assert.deepEqual(made.draft.patch(), { attachments: { keepDays: 30 } });
});

test('(−) a host without the notifications says so on both rows', () => {
  const made = draw(notifications, { patch: { notifications: undefined } });
  assert.equal(made.rows.length, 2);
  for (const row of made.rows) {
    assert.equal(row.el.querySelector('[role="switch"]').getAttribute('aria-disabled'), 'true');
    assert.equal(row.el.querySelector('.why').textContent, 'Needs a newer nika host.');
  }
});

const PREFIX_WORDS = 'Lower-case letters, digits and hyphens only, 20 at most. It cannot start with a hyphen.';

test('(−) a prefix the host would refuse has an error, and none is cut', () => {
  const made = draw(integrations);
  const row = rowOf(made, 'Name prefix');
  assert.equal(input(row).hasAttribute('maxlength'), false);
  for (const bad of ['Ab', 'a b', 'a_b', '-a', 'a.b', 'é', 'a'.repeat(21)]) {
    type(row, bad);
    assert.equal(problemOf(row), PREFIX_WORDS, bad);
    assert.equal(input(row).getAttribute('aria-invalid'), 'true', bad);
    assert.equal(made.draft.get('remoteControl.prefix'), bad);
  }
});

test('(+) a prefix at the edge of the rule has no error', () => {
  const made = draw(integrations);
  const row = rowOf(made, 'Name prefix');
  for (const good of ['a', '7', 'a-', 'my-app-1', 'a'.repeat(20), '']) {
    type(row, good);
    assert.equal(problemOf(row), null, good);
    assert.equal(input(row).hasAttribute('aria-invalid'), false, good);
  }
});

test('(+) nine terminal themes, with the ids of the host and their names', () => {
  const row = rowOf(draw(terminal), 'Colours');
  const found = row.el.querySelectorAll('option').map((el) => [el.getAttribute('value'), el.textContent]);
  assert.deepEqual(found, THEMES);
  const rust = fs.readFileSync(
    new URL('../../crates/nika-host/src/features/settings/domain/choices.rs', import.meta.url),
    'utf8',
  );
  const [, block] = /TerminalTheme \{([^}]*)\}/.exec(rust);
  assert.deepEqual(
    [...block.matchAll(/=> "([^"]+)"/g)].map((match) => match[1]),
    THEMES.map(([id]) => id),
  );
});

test('(+) the terminal section says when it is seen', () => {
  const words = 'You see this once sessions open in nika (a later version).';
  assert.ok(draw(terminal).el.textContent.includes(words));
});

/** Every `group.key` of the document, a key outside a group as itself. */
const leavesOf = (doc) =>
  Object.entries(doc).flatMap(([key, value]) =>
    typeof value === 'object' && value !== null ? Object.keys(value).map((sub) => `${key}.${sub}`) : [key],
  );

// The defaults of plugins and skills, the rules template (E9) and the sidebar, which has its own button.
const NO_ROW = ['defaults.plugins', 'defaults.skills', 'rules.localTemplate', 'ui.sidebar'];

test('(+) every key of the settings document has a row, or is on the list of keys without one', () => {
  const rowed = SECTIONS.flatMap((section) => section.paths);
  assert.deepEqual(leavesOf(document_()).sort(), [...rowed, ...NO_ROW].sort());
});
