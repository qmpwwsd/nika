// The rows of Settings: each shows a key of the one draft, writes into it and follows it.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { after, before, test } from 'node:test';
import { createDraft } from '../src/features/settings-draft/index.js';
import { createStore, h, ICONS } from '../src/shared/index.js';
import {
  followRow,
  optionKeeper,
  row,
  rowsOf,
  segmentedRow,
  selectRow,
  stepperRow,
  textRow,
  toggleRow,
} from '../src/widgets/settings-rows/index.js';
import { parseSheet } from './contrast.js';
import { focus, installDom } from './fake-dom.js';

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());

const NEEDS = 'Needs a newer nika host.';

const doc = () => ({
  ui: { theme: 'system', singleKeyShortcuts: true },
  permissionMode: 'default',
  limits: { maxAgents: 5 },
  remoteControl: { prefix: '' },
});

const THEMES = [
  { value: 'system', label: 'System' },
  { value: 'dark', label: 'Dark' },
];
const MODES = [
  { value: 'default', label: 'Default' },
  { value: 'plan', label: 'Plan' },
];

/** The five rows of one draft, each in the page. */
function rows(draft) {
  const made = {
    theme: segmentedRow({ title: 'Theme', hint: 'Follows the system', path: 'ui.theme', options: THEMES, draft }),
    keys: toggleRow({ title: 'Single keys', path: 'ui.singleKeyShortcuts', draft }),
    mode: selectRow({ title: 'Default mode', path: 'permissionMode', options: MODES, draft }),
    agents: stepperRow({ title: 'Agents', path: 'limits.maxAgents', min: 1, max: 8, step: 1, draft }),
    prefix: textRow({
      title: 'Prefix',
      path: 'remoteControl.prefix',
      maxLength: 8,
      check: (v) => (/^[a-z0-9-]*$/.test(v) ? null : 'Lower case only'),
      draft,
    }),
  };
  document.body.replaceChildren(...Object.values(made).map((one) => one.el));
  return made;
}

const radio = (made) => made.theme.el.querySelectorAll('[role="radio"]').map((n) => n.getAttribute('aria-checked'));
const switched = (made) => made.keys.el.querySelector('button').getAttribute('aria-checked');
const select = (made) => made.mode.el.querySelector('select');
const spin = (made) => made.agents.el.querySelector('[role="spinbutton"]');
const input = (made) => made.prefix.el.querySelector('input');

const shown = (made) => [radio(made), switched(made), select(made).value, spin(made).textContent, input(made).value];

const SAVED = [['true', 'false'], 'true', 'default', '5', ''];

const TARGET = {
  theme: (made) => made.theme.el.querySelector('[role="radiogroup"]'),
  keys: (made) => made.keys.el.querySelector('button'),
  mode: select,
  agents: spin,
  prefix: input,
};

const describedBy = (el) => (el.getAttribute('aria-describedby') ?? '').split(' ').filter(Boolean);
const byId = (id) => document.body.querySelector(`[id="${id}"]`);
const descriptions = (el) => describedBy(el).map((id) => byId(id)?.textContent);

/** A user's change on each row. */
function change(made) {
  made.theme.el.querySelectorAll('[role="radio"]')[1].click();
  made.keys.el.querySelector('button').click();
  select(made).value = 'plan';
  select(made).fire('change');
  spin(made).fire('keydown', { key: 'ArrowUp' });
  input(made).value = 'ab';
  input(made).fire('input');
}

test('(+) each row shows the draft, writes into it and follows a discard and a rebase', () => {
  const draft = createDraft(doc());
  const made = rows(draft);
  assert.deepEqual(shown(made), SAVED);
  change(made);
  assert.deepEqual(draft.patch(), {
    ui: { theme: 'dark', singleKeyShortcuts: false },
    permissionMode: 'plan',
    limits: { maxAgents: 6 },
    remoteControl: { prefix: 'ab' },
  });
  draft.discard();
  assert.deepEqual(shown(made), SAVED);
  const next = doc();
  next.limits.maxAgents = 7;
  next.remoteControl.prefix = 'x';
  draft.rebase(next);
  assert.deepEqual([spin(made).textContent, input(made).value], ['7', 'x']);
});

test('(+) the title names the control, and the visible words are read once', () => {
  const made = rows(createDraft(doc()));
  for (const [name, title] of Object.entries({
    theme: 'Theme',
    keys: 'Single keys',
    mode: 'Default mode',
    agents: 'Agents',
  })) {
    assert.equal(TARGET[name](made).getAttribute('aria-label'), title, name);
  }
  assert.equal(input(made).getAttribute('aria-label') ?? made.prefix.el.querySelector('label').textContent, 'Prefix');
  for (const one of Object.values(made)) {
    assert.equal(one.el.querySelector('.set-title').getAttribute('aria-hidden'), 'true');
  }
  for (const label of [made.keys.el.querySelector('.switch-label'), made.prefix.el.querySelector('label')]) {
    assert.ok(label.className.split(' ').includes('visually-hidden'));
  }
  assert.deepEqual(descriptions(TARGET.theme(made)), ['Follows the system']);
});

test('(+) focus goes to the control of the row, on a segmented row to the chosen one', () => {
  const made = rows(createDraft(doc()));
  made.theme.focus();
  assert.equal(focus.el, made.theme.el.querySelectorAll('[role="radio"]')[0]);
  for (const [name, one] of Object.entries(made)) {
    if (name === 'theme') continue;
    one.focus();
    assert.equal(focus.el, TARGET[name](made), name);
  }
  assert.equal(made.theme.path, 'ui.theme');
});

test('(+) a problem is a border, an icon, words and a description, and goes when fixed', () => {
  const draft = createDraft(doc());
  const made = rows(draft);
  for (const name of Object.keys(made)) {
    const path = made[name].path;
    draft.setProblem(path, `Bad ${name}`);
    const target = TARGET[name](made);
    assert.ok(made[name].el.className.includes('set-bad'), name);
    assert.equal(made[name].el.querySelector('.set-problem').querySelector('path').getAttribute('d'), ICONS.alert);
    assert.equal(target.getAttribute('aria-invalid'), 'true', name);
    assert.ok(descriptions(target).includes(`Bad ${name}`), name);
    draft.setProblem(path, null);
    assert.equal(made[name].el.querySelector('.set-problem'), null, name);
    assert.equal(made[name].el.className.includes('set-bad'), false, name);
    assert.equal(target.hasAttribute('aria-invalid'), false, name);
  }
});

const liveOf = (made) => made.el.querySelector('[aria-live="polite"]');

test('(+) a problem is said by a polite region that was in the page before its words', () => {
  const draft = createDraft(doc());
  const made = rows(draft);
  const live = liveOf(made.agents);
  assert.ok(live);
  assert.equal(live.textContent, '');
  draft.setProblem('limits.maxAgents', 'Too many');
  assert.equal(liveOf(made.agents), live);
  assert.equal(live.textContent, 'Too many');
  draft.setProblem('limits.maxAgents', null);
  assert.equal(live.textContent, '');
});

test('(−) a change to another path does not write the problem again', () => {
  const draft = createDraft(doc());
  const made = rows(draft);
  draft.setProblem('limits.maxAgents', 'Too many');
  const words = liveOf(made.agents).querySelector('.set-problem').querySelector('span');
  draft.set('permissionMode', 'plan');
  assert.equal(liveOf(made.agents).querySelector('.set-problem').querySelector('span'), words);
  draft.setProblem('limits.maxAgents', 'Still too many');
  assert.equal(liveOf(made.agents).textContent, 'Still too many');
});

test('(−) a text that fails its check has the problem, and the typing is kept', () => {
  const draft = createDraft(doc());
  const made = rows(draft);
  input(made).value = 'A b';
  input(made).fire('input');
  assert.equal(input(made).value, 'A b');
  assert.equal(draft.problemOf('remoteControl.prefix'), 'Lower case only');
  input(made).value = 'ab';
  input(made).fire('input');
  assert.equal(draft.problemOf('remoteControl.prefix'), null);
});

test('(+) a hint and a reason may follow the draft', () => {
  const draft = createDraft(doc());
  const made = stepperRow({
    title: 'Agents',
    path: 'limits.maxAgents',
    min: 1,
    max: 8,
    draft,
    hint: (d) => `${d.get('limits.maxAgents')} → ${d.get('limits.maxAgents') * 3}`,
    why: (d) => (d.get('ui.singleKeyShortcuts') === false ? 'Auto-compact is off' : null),
  });
  document.body.replaceChildren(made.el);
  const target = made.el.querySelector('[role="spinbutton"]');
  assert.equal(made.el.querySelector('.set-hint').textContent, '5 → 15');
  draft.set('limits.maxAgents', 6);
  assert.equal(made.el.querySelector('.set-hint').textContent, '6 → 18');
  assert.equal(target.hasAttribute('aria-disabled'), false);
  draft.set('ui.singleKeyShortcuts', false);
  assert.equal(target.getAttribute('aria-disabled'), 'true');
  assert.equal(made.el.querySelector('.why').textContent, 'Auto-compact is off');
  assert.deepEqual(descriptions(target), ['6 → 18', 'Auto-compact is off']);
  draft.set('ui.singleKeyShortcuts', true);
  assert.equal(target.hasAttribute('aria-disabled'), false);
  assert.equal(made.el.querySelector('.why'), null);
});

test('(+) the descriptions stay in one order after every notice: hint, reason, problem', () => {
  const draft = createDraft(doc());
  const made = stepperRow({
    title: 'Agents',
    path: 'limits.maxAgents',
    min: 1,
    max: 8,
    draft,
    hint: 'How many',
    why: (d) => (d.get('ui.singleKeyShortcuts') === false ? 'Auto-compact is off' : null),
  });
  document.body.replaceChildren(made.el);
  const target = made.el.querySelector('[role="spinbutton"]');
  draft.setProblem('limits.maxAgents', 'Too many');
  draft.set('permissionMode', 'plan');
  assert.deepEqual(descriptions(target), ['How many', 'Too many']);
  draft.set('ui.singleKeyShortcuts', false);
  assert.deepEqual(descriptions(target), ['How many', 'Auto-compact is off', 'Too many']);
  draft.set('permissionMode', 'default');
  assert.deepEqual(descriptions(target), ['How many', 'Auto-compact is off', 'Too many']);
});

test('(−) a key the host lacks is disabled and says why', () => {
  const draft = createDraft({ ...doc(), ui: {}, remoteControl: undefined, limits: 3, permissionMode: undefined });
  const lacking = { ui: {}, remoteControl: 3 };
  for (const settings of [lacking, {}, null]) {
    draft.rebase(settings);
    const made = rows(draft);
    for (const name of Object.keys(made)) {
      const target = TARGET[name](made);
      assert.equal(target.getAttribute('aria-disabled'), 'true', name);
      assert.equal(made[name].el.querySelector('.why').textContent, NEEDS, name);
      assert.ok(descriptions(target).includes(NEEDS), name);
    }
    assert.deepEqual(shown(made), [['false', 'false'], 'false', '', '', '']);
    change(made);
    assert.deepEqual([draft.changed(), draft.patch()], [[], {}]);
    for (const one of Object.values(made)) one.stop();
  }
});

test('(−) a value of the wrong type shows nothing chosen, Off or an empty text', () => {
  const draft = createDraft({
    ui: { theme: 5, singleKeyShortcuts: 'yes' },
    permissionMode: 7,
    limits: { maxAgents: '5' },
    remoteControl: { prefix: 9 },
  });
  const made = rows(draft);
  assert.deepEqual(shown(made), [['false', 'false'], 'false', '', '', '']);
  assert.equal(input(made).hasAttribute('aria-disabled'), false);
});

test('(−) a stopped row no longer follows the draft', () => {
  const draft = createDraft(doc());
  const made = rows(draft);
  for (const one of Object.values(made)) one.stop();
  draft.set('limits.maxAgents', 8);
  draft.setProblem('ui.theme', 'x');
  assert.equal(spin(made).textContent, '5');
  assert.equal(made.theme.el.querySelector('.set-problem'), null);
});

test('(+) a row without a path holds text, a button or a control of its own', () => {
  const info = row({ title: 'Version', control: h('span', null, '1.0.0') });
  assert.equal(info.el.querySelector('.set-title').hasAttribute('aria-hidden'), false);
  assert.equal(info.el.querySelector('.set-control').textContent, '1.0.0');
  info.focus();
  info.stop();
  const bare = row({ title: 'Effort', hint: 'nika has no effort setting yet.' });
  assert.equal(bare.el.querySelector('.set-hint').textContent, 'nika has no effort setting yet.');
  const off = [];
  const own = h('button', { type: 'button' }, 'Run');
  const made = row({
    title: 'Run doctor',
    control: { el: own, target: own, setOff: (w) => off.push(w) },
    why: 'Not yet',
  });
  assert.deepEqual(off, ['Not yet']);
  assert.equal(made.path, null);
});

test('(−) a problem or a reason from outside is text', () => {
  const draft = createDraft(doc());
  const made = rows(draft);
  draft.setProblem('ui.theme', '<b>\u202ex');
  assert.equal(made.theme.el.querySelector('.set-problem').textContent, '<b>x');
  assert.equal(made.theme.el.querySelector('b'), null);
});

/** A row whose hint counts its drawings, following the `a` of a store. */
function followed() {
  let drawn = 0;
  const store = createStore({ a: 1, b: 1 });
  const hint = () => `drawn ${++drawn}`;
  const made = followRow(row({ title: 'T', hint }), store, (state) => [state.a]);
  const text = () => made.el.querySelector('.set-hint').textContent;
  return { made, store, text };
}

test('(+) a followed row draws itself again when what it picks changes', () => {
  const { made, store, text } = followed();
  assert.equal(text(), 'drawn 1');
  store.set({ a: 2 });
  assert.equal(text(), 'drawn 2');
  made.redraw();
  assert.equal(text(), 'drawn 3');
  made.stop();
});

test('(−) a followed row ignores other changes, and draws nothing once stopped', () => {
  const { made, store, text } = followed();
  store.set({ b: 2 });
  assert.equal(text(), 'drawn 1');
  made.stop();
  store.set({ a: 2 });
  assert.equal(text(), 'drawn 1');
});

test('(+) input() holds the focus and the problem in place of the target', () => {
  const target = h('button', { type: 'button' }, 'target');
  const field_ = h('input', { type: 'text' });
  let open = true;
  const control = { el: h('div', null, target, field_), target, input: () => (open ? field_ : null) };
  const made = row({ title: 'T', control, error: 'bad' });
  document.body.replaceChildren(made.el);
  assert.equal(field_.getAttribute('aria-invalid'), 'true');
  assert.equal(target.getAttribute('aria-invalid'), null);
  made.focus();
  assert.equal(focus.el, field_);
  open = false;
  made.redraw();
  assert.equal(target.getAttribute('aria-invalid'), 'true');
  made.focus();
  assert.equal(focus.el, target);
});

test('(+) a kept select gets options that differ', () => {
  const given = [];
  const keep = optionKeeper({ setOptions: (options) => given.push(options) });
  keep([{ value: 'a', label: 'A' }]);
  keep([{ value: 'a', label: 'B' }]);
  assert.equal(given.length, 2);
});

test('(−) a kept select is left alone by the same options', () => {
  const given = [];
  const keep = optionKeeper({ setOptions: (options) => given.push(options) });
  keep([{ value: 'a', label: 'A' }]);
  keep([{ value: 'a', label: 'A' }]);
  assert.equal(given.length, 1);
});

test('(+) the rows of a section go under one element, and the section gets them back', () => {
  const rows = [row({ title: 'A' }), row({ title: 'B' })];
  const made = rowsOf(rows);
  assert.equal(made.rows, rows);
  assert.equal(made.el.className, 'set-rows');
  assert.deepEqual(
    [...made.el.children],
    rows.map((one) => one.el),
  );
});

test('(+) a row is at least 44 px high and puts the control under the words below 45 rem', () => {
  const file = new URL('../src/widgets/settings-rows/settings-rows.css', import.meta.url);
  const { rules } = parseSheet(fs.readFileSync(file, 'utf8'));
  const declarations = (selector, at = '') =>
    Object.fromEntries(rules.filter((r) => r.selector === selector && r.at.join(' ') === at).flatMap((r) => r.decls));
  assert.equal(declarations('.set-row')['min-height'], '44px');
  assert.equal(declarations('#app > main.compact-rows .set-row')['min-height'], '34px');
  assert.equal(declarations('.set-row', '@media (max-width: 45rem)')['flex-direction'], 'column');
  assert.equal(declarations('.set-bad')['border-color'], 'var(--status-failed)');
});
