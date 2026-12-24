// General, Permissions and Agents of Settings, and the words and paths of all four sections of the first part.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { agents } from '../src/pages/settings/agents.js';
import { general } from '../src/pages/settings/general.js';
import { models } from '../src/pages/settings/models.js';
import { permissions } from '../src/pages/settings/permissions.js';
import { SECTIONS } from '../src/pages/settings/sections.js';
import { installDom } from './fake-dom.js';
import { choose, clear, draw, hintOf, optionsOf, radio, radios, rowOf, selectOf, titleOf } from './settings-section.js';

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());
beforeEach(clear);

const SECTION = { general, models, permissions, agents };

// Title, hint, path and the words of the choices: the table of the brief.
const TABLE = {
  general: [
    ['Theme', 'Follows the system by default', 'ui.theme', ['System', 'Light', 'Dark']],
    ['Page width', 'Full fills the window. Compact keeps a readable width.', 'ui.pageWidth', ['Full width', 'Compact']],
    ['Density', 'Row height in lists', 'ui.density', ['Comfortable', 'Compact']],
    ['Single-key shortcuts', '? opens the shortcuts window. Turn off for speech input.', 'ui.singleKeyShortcuts', null],
    ['Start at login', 'Opens nika when you sign in', null, null],
    [
      'After a restart',
      'What nika does with sessions that were running before the computer restarted',
      'host.afterRestart',
      ['Ask me', 'Resume all', 'Do nothing'],
    ],
  ],
  models: [
    ['Orchestrator', 'Splits work and decides', 'models.orchestrator', null],
    ['Reasoner', 'Design, planning and analysis', 'models.reasoner', null],
    ['Builder', 'Implementation and tests', 'models.builder', null],
    ['Scout', 'Finds files and facts', 'models.scout', null],
    ['Effort', "nika has no effort setting yet. Claude's own default is used.", null, null],
  ],
  permissions: [
    ['Default mode', 'The mode of every agent nika starts', 'permissionMode', null],
    ['Allow bypass', 'Needs the sandbox switch (after 1.0)', null, null],
  ],
  agents: [
    [
      'Agents per orchestrator',
      'A project runs at most three times this, never more than 24 (now 15).',
      'limits.maxAgents',
      null,
    ],
    ['Default session view', 'How a session opens', 'ui.sessionView', ['Chat', 'Split', 'Terminal']],
  ],
};

test('(+) each row of the table exists with its words and its path', () => {
  for (const [id, rows] of Object.entries(TABLE)) {
    const made = draw(SECTION[id]);
    const found = made.rows.map((row) => [
      titleOf(row),
      hintOf(row),
      row.path,
      radios(row).length > 0 ? radios(row).map((el) => el.querySelector('.segment-label').textContent) : null,
    ]);
    assert.deepEqual(found, rows, id);
    for (const row of made.rows) assert.ok(made.el.contains(row.el), `${id}: ${titleOf(row)} is drawn`);
  }
});

test('(+) the paths of the rows are the paths of their section, both ways', () => {
  for (const id of Object.keys(TABLE)) {
    const section = SECTIONS.find((one) => one.id === id);
    assert.equal(section.render, SECTION[id].render, id);
    const paths = draw(section).rows.flatMap((row) => (row.path === null ? [] : [row.path]));
    assert.deepEqual([...paths].sort(), [...section.paths].sort(), id);
  }
});

test('(+) each control writes the value of the table into the draft', () => {
  const cases = [
    [general, 'Theme', 'Dark', 'ui.theme', 'dark'],
    [general, 'Theme', 'Light', 'ui.theme', 'light'],
    [general, 'Page width', 'Full width', 'ui.pageWidth', 'full'],
    [general, 'Density', 'Compact', 'ui.density', 'compact'],
    [general, 'After a restart', 'Resume all', 'host.afterRestart', 'resume'],
    [general, 'After a restart', 'Do nothing', 'host.afterRestart', 'nothing'],
    [agents, 'Default session view', 'Chat', 'ui.sessionView', 'chat'],
    [agents, 'Default session view', 'Terminal', 'ui.sessionView', 'terminal'],
  ];
  for (const [section, title, words, path, value] of cases) {
    const made = draw(section);
    radio(rowOf(made, title), words).click();
    assert.equal(made.draft.get(path), value, `${title}: ${words}`);
    assert.deepEqual(made.draft.changed(), [path]);
  }

  const keys = draw(general);
  rowOf(keys, 'Single-key shortcuts').el.querySelector('[role="switch"]').click();
  assert.deepEqual(keys.draft.patch(), { ui: { singleKeyShortcuts: false } });

  const mode = draw(permissions);
  choose(rowOf(mode, 'Default mode'), 'plan');
  assert.deepEqual(mode.draft.patch(), { permissionMode: 'plan' });
});

test('(−) bypass is off, disabled, says why, and is no option of the mode select', () => {
  const made = draw(permissions, { state: { modes: [...['default', 'auto'], 'bypassPermissions', 'other'] } });
  const bypass = rowOf(made, 'Allow bypass').el.querySelector('[role="switch"]');
  assert.equal(bypass.getAttribute('aria-checked'), 'false');
  assert.equal(bypass.disabled, true);
  assert.equal(bypass.getAttribute('aria-describedby') !== null, true);
  bypass.click();
  assert.equal(bypass.getAttribute('aria-checked'), 'false');
  assert.deepEqual(made.draft.changed(), []);
  assert.deepEqual(optionsOf(rowOf(made, 'Default mode')), ['Default', 'Auto']);
});

test('(−) a saved bypass mode is shown nowhere, and nothing is chosen', () => {
  const made = draw(permissions, { patch: { permissionMode: 'bypassPermissions' } });
  const row = rowOf(made, 'Default mode');
  assert.deepEqual(optionsOf(row), ['Default', 'Manual', 'Accept edits', 'Plan', 'Auto', "Don't ask"]);
  assert.equal(selectOf(row).value, '');
});

test('(+) a saved mode that is not listed comes first and stays selected', () => {
  const made = draw(permissions, { patch: { permissionMode: 'plan' }, state: { modes: ['default', 'auto'] } });
  const row = rowOf(made, 'Default mode');
  assert.deepEqual(optionsOf(row), ['Plan (not in the list)', 'Default', 'Auto']);
  assert.equal(selectOf(row).value, 'plan');
});

test('(+) an edited mode keeps its option when a new list lacks it', () => {
  const made = draw(permissions);
  choose(rowOf(made, 'Default mode'), 'plan');
  made.store.set({ modes: ['default', 'auto'] });
  const row = rowOf(made, 'Default mode');
  assert.deepEqual(optionsOf(row), ['Plan (not in the list)', 'Default', 'Auto']);
  assert.equal(selectOf(row).value, 'plan');
  assert.deepEqual(made.draft.patch(), { permissionMode: 'plan' });
});

test('(+) the mode list arrives later: the saved mode shows alone until then, and the edit and element stay', () => {
  const made = draw(permissions, { patch: { permissionMode: 'manual' }, state: { modes: null } });
  const row = rowOf(made, 'Default mode');
  assert.deepEqual(optionsOf(row), ['Manual']);
  const el = selectOf(row);
  el.focus();
  made.store.set({ modes: ['default', 'manual'] });
  assert.equal(selectOf(row), el);
  assert.equal(document.activeElement, el);
  assert.deepEqual(optionsOf(row), ['Default', 'Manual']);
  assert.equal(el.value, 'manual');
});

test('(+) the chosen mode has its icon and its colour beside the select', () => {
  const made = draw(permissions);
  const mark = () => rowOf(made, 'Default mode').el.querySelector('.set-mode-mark');
  const drawn = new Set();
  for (const mode of ['default', 'manual', 'acceptEdits', 'plan', 'auto', 'dontAsk']) {
    choose(rowOf(made, 'Default mode'), mode);
    assert.equal(mark().className, `set-mode-mark set-mode-${mode}`);
    drawn.add(mark().querySelector('path').getAttribute('d'));
  }
  assert.equal(drawn.size, 6);
});

test('(+) auto says that a classifier approves', () => {
  const made = draw(permissions);
  const row = () => rowOf(made, 'Default mode');
  const line = 'A classifier approves actions without asking you.';
  assert.equal(hintOf(row()).includes(line), false);
  choose(row(), 'auto');
  assert.equal(hintOf(row()), `The mode of every agent nika starts. ${line}`);
  choose(row(), 'plan');
  assert.equal(hintOf(row()), 'The mode of every agent nika starts');
});

const spin = (made) => rowOf(made, 'Agents per orchestrator').el.querySelector('[role="spinbutton"]');
const press = (el, key) => el.fire('keydown', { key });

test('(−) the stepper stops at 1 and 8', () => {
  const made = draw(agents);
  press(spin(made), 'End');
  press(spin(made), 'ArrowUp');
  assert.equal(made.draft.get('limits.maxAgents'), 8);
  press(spin(made), 'Home');
  press(spin(made), 'ArrowDown');
  assert.equal(made.draft.get('limits.maxAgents'), 1);
});

test('(+) the hint counts: 5 → 15, 8 → 24', () => {
  const made = draw(agents);
  const hint = () => hintOf(rowOf(made, 'Agents per orchestrator'));
  const words = 'A project runs at most three times this, never more than 24';
  assert.equal(hint(), `${words} (now 15).`);
  press(spin(made), 'End');
  assert.equal(hint(), `${words} (now 24).`);
  press(spin(made), 'Home');
  assert.equal(hint(), `${words} (now 3).`);
  made.draft.rebase({ ...made.doc, limits: {} });
  assert.equal(hint(), words);
});
