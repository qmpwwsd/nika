// What General changes beyond the draft: the theme at once, the row height, and Start at login.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { general } from '../src/pages/settings/general.js';
import { SECTIONS } from '../src/pages/settings/sections.js';
import { El } from './fake-dom.js';
import { mountDom, part, parts, pressable, reset, settle, start, tab } from './settings-app.js';
import { clear, draw, hintOf, radio, rowOf } from './settings-section.js';

let restore;
before(() => {
  restore = mountDom();
  // The palette scrolls its marked entry into view; the fake DOM does not scroll.
  El.prototype.scrollIntoView = () => {};
});
after(() => {
  delete El.prototype.scrollIntoView;
  restore();
});
beforeEach(() => {
  clear();
  reset();
});

const theme = () => document.documentElement.getAttribute('data-theme');
const pick = (name) =>
  part('.set-panel')
    .querySelectorAll('[role="radio"]')
    .find((el) => el.querySelector('.segment-label').textContent === name)
    .click();

test('(+) the theme shows at once and Discard brings the old one back', async () => {
  const sent = [];
  const { app, ops } = await start({ hash: '#/settings/general', sections: SECTIONS });
  const before = theme();
  const set = app.theme.set;
  app.theme.set = (value) => sent.push(value) && set(value);
  pick('Dark');
  assert.equal(theme(), 'dark');
  pick('Light');
  assert.equal(theme(), 'light');
  assert.equal(ops.includes('settings.set'), false);
  assert.deepEqual(sent, []);
  pressable('Discard').click();
  assert.equal(theme(), before);
});

test('(+) the preview outlives other sections, a refused save and settings from elsewhere', async () => {
  const { app, host } = await start({ hash: '#/settings/general', sections: SECTIONS });
  pick('Dark');
  tab('Agents').click();
  assert.equal(theme(), 'dark');
  host.refuseNextSave({ code: 'internal' });
  pressable('Save').click();
  await settle();
  assert.equal(theme(), 'dark');
  const { settings } = app.store.get();
  app.store.set({ settings: { ...settings, ui: { ...settings.ui, theme: 'light' } } });
  assert.equal(theme(), 'dark');
  app.draft.discard();
  assert.equal(theme(), 'light');
});

/** Picks the palette entry that `query` finds first. */
function command(query) {
  part('.topbar-search').click();
  const field = part('.palette-input');
  field.value = query;
  field.dispatchEvent({ type: 'input', bubbles: true });
  field.dispatchEvent({ type: 'keydown', bubbles: true, key: 'Enter', getModifierState: () => false });
}

test('(+) a theme picked in the palette wins over the unsaved one', async () => {
  const { app, saves } = await start({ sections: SECTIONS });
  app.draft.set('ui.theme', 'dark');
  command('light theme');
  await settle();
  assert.deepEqual(saves, [{ ui: { theme: 'light' } }]);
  assert.equal(theme(), 'light');
  assert.deepEqual(app.draft.changed(), []);
});

test('(−) a refused palette theme stays as the unsaved one', async () => {
  const { app, host, saves } = await start({ sections: SECTIONS });
  app.draft.set('ui.theme', 'dark');
  host.refuseNextSave({ code: 'internal' });
  command('light theme');
  await settle();
  assert.deepEqual(saves, [{ ui: { theme: 'light' } }]);
  assert.equal(theme(), 'light');
  assert.deepEqual(app.draft.patch(), { ui: { theme: 'light' } });
});

test('(+) a palette theme leaves the other unsaved edits and does not send them', async () => {
  const { app, saves } = await start({ sections: SECTIONS });
  app.draft.set('ui.theme', 'dark');
  app.draft.set('limits.maxAgents', 3);
  command('light theme');
  await settle();
  assert.deepEqual(saves, [{ ui: { theme: 'light' } }]);
  assert.equal(theme(), 'light');
  assert.deepEqual(app.draft.patch(), { limits: { maxAgents: 3 } });
});

test('(−) without an unsaved theme the palette does not touch the draft', async () => {
  const { app, saves } = await start({ sections: SECTIONS });
  app.draft.set('limits.maxAgents', 3);
  const sets = [];
  const set = app.draft.set;
  app.draft.set = (...args) => sets.push(args) && set(...args);
  command('light theme');
  await settle();
  assert.deepEqual(saves, [{ ui: { theme: 'light' } }]);
  assert.deepEqual(sets, []);
});

test('(+) density changes the row height class', async () => {
  const { app } = await start({ sections: SECTIONS });
  const main = () => document.body.querySelector('main').className;
  const save = (ui) => app.store.set({ settings: { ...app.store.get().settings, ui } });
  assert.equal(main(), 'compact');
  save({ density: 'compact', pageWidth: 'full' });
  assert.equal(main(), 'full compact-rows');
  save({ density: 'compact' });
  assert.equal(main(), 'compact compact-rows');
  save({ density: 'comfortable', pageWidth: 'full' });
  assert.equal(main(), 'full');
  save({ density: 'other', pageWidth: 'full' });
  assert.equal(main(), 'full');
});

const WHY = 'Available in the installed app';
const login = (made) => rowOf(made, 'Start at login');
const knob = (made) => login(made).el.querySelector('[role="switch"]');
const reason = (made) => login(made).el.querySelector('.why')?.textContent ?? null;
const shell = (value) => ({ version: '1.0.0', fake: true, login_item: value });

/** General over a shell whose answers the test gives. */
function withShell(value) {
  const calls = [];
  let answer;
  const bridge = {
    window(action) {
      calls.push(action);
      return new Promise((resolve, reject) => {
        answer = { resolve, reject };
      });
    },
  };
  let next = value;
  let broken = false;
  const ctx = {
    bridge,
    readShell: async () => {
      calls.push('read');
      if (broken) throw new Error('unavailable');
      made.store.set({ shell: shell(next) });
    },
  };
  const made = draw(general, { state: { shell: shell(value) }, ctx });
  // The page was left and drawn again: a new row over the same store.
  const again = () => {
    const rows = general.render({ draft: made.draft, store: made.store, ...ctx }).rows;
    const row = rows.find((one) => one.el.querySelector('.set-title').textContent === 'Start at login');
    document.body.replaceChildren(row.el);
    return { rows: [row] };
  };
  return {
    made,
    calls,
    again,
    answer: () => answer,
    holds: (item) => (next = item),
    breaks: () => (broken = true),
  };
}

test('(−) Start at login without a shell answer is disabled and says why', () => {
  for (const state of [{ shell: null }, { shell: shell(null) }]) {
    const made = draw(general, { state });
    assert.equal(knob(made).getAttribute('aria-disabled'), 'true');
    assert.equal(knob(made).getAttribute('aria-checked'), 'false');
    assert.equal(reason(made), WHY);
    knob(made).click();
    assert.equal(knob(made).getAttribute('aria-checked'), 'false');
  }
});

test('(−) a login entry that could not be read is told as such', () => {
  const made = draw(general, { state: { shell: { ...shell(null), login_error: true } } });
  assert.equal(knob(made).getAttribute('aria-disabled'), 'true');
  assert.equal(reason(made), 'Could not read the login entry.');
  made.store.set({ shell: { ...shell(true), login_error: false } });
  assert.equal(reason(made), null);
});

test('(+) through boot, Start at login asks the shell, reads its state again and follows it', async () => {
  const actions = [];
  let on = false;
  const answers = async (action, real) => {
    actions.push(action);
    if (action !== 'state') {
      on = action === 'login-item-on';
      return null;
    }
    return { ...(await real()), login_item: on };
  };
  await start({ hash: '#/settings/general', sections: SECTIONS, shell: answers });
  const row = parts('.set-row').find((el) => el.querySelector('.set-title').textContent === 'Start at login');
  const toggle = row.querySelector('[role="switch"]');
  assert.equal(toggle.getAttribute('aria-checked'), 'false');
  toggle.click();
  await settle();
  assert.deepEqual(actions, ['state', 'login-item-on', 'state']);
  assert.equal(toggle.getAttribute('aria-checked'), 'true');
  assert.equal(toggle.getAttribute('aria-disabled'), null);
  assert.equal(row.querySelector('.set-problem'), null);
});

test('(+) a login row drawn before the shell answered follows the state that comes later', () => {
  const made = draw(general, { state: { shell: null } });
  made.store.set({ shell: shell(true) });
  assert.equal(knob(made).getAttribute('aria-disabled'), null);
  assert.equal(knob(made).getAttribute('aria-checked'), 'true');
  assert.equal(reason(made), null);
});

test('(+) Start at login follows the shell, acts at once and makes no draft', async () => {
  const { made, calls, answer, holds } = withShell(false);
  assert.equal(reason(made), null);
  knob(made).click();
  assert.deepEqual(calls, ['login-item-on']);
  assert.equal(knob(made).getAttribute('aria-disabled'), 'true');
  knob(made).click();
  assert.deepEqual(calls, ['login-item-on']);
  holds(true);
  answer().resolve(null);
  await settle();
  assert.deepEqual(calls, ['login-item-on', 'read']);
  assert.equal(knob(made).getAttribute('aria-disabled'), null);
  assert.equal(knob(made).getAttribute('aria-checked'), 'true');
  knob(made).click();
  assert.equal(calls.at(-1), 'login-item-off');
  assert.deepEqual(made.draft.changed(), []);
});

test('(−) a refused change puts the switch back and says so', async () => {
  const { made, answer } = withShell(true);
  knob(made).click();
  assert.equal(knob(made).getAttribute('aria-checked'), 'false');
  answer().reject(new Error('invalid'));
  await settle();
  assert.equal(knob(made).getAttribute('aria-checked'), 'true');
  assert.equal(knob(made).getAttribute('aria-disabled'), null);
  assert.equal(login(made).el.querySelector('.set-problem').textContent, 'Could not change this.');
  assert.equal(hintOf(login(made)), 'Opens nika when you sign in');
  knob(made).click();
  assert.equal(login(made).el.querySelector('.set-problem'), null);
});

test('(−) without the keys of a newer host the rows are off and say so', () => {
  const made = draw(general);
  made.draft.rebase({ ui: { theme: 'system' } });
  const row = rowOf(made, 'Density');
  assert.equal(radio(row, 'Compact').getAttribute('aria-disabled'), 'true');
  assert.equal(row.el.querySelector('.why').textContent, 'Needs a newer nika host.');
});

test('(+) the answer of a change that worked shows, also when reading the state again is refused', async () => {
  let failRead = false;
  const answers = async (action, real) => {
    if (action === 'state') {
      if (failRead) throw new Error('unavailable');
      return { ...(await real()), login_item: false };
    }
    failRead = true;
    return shell(true);
  };
  await start({ hash: '#/settings/general', sections: SECTIONS, shell: answers });
  const row = () => parts('.set-row').find((el) => el.querySelector('.set-title').textContent === 'Start at login');
  row().querySelector('[role="switch"]').click();
  await settle();
  assert.equal(row().querySelector('[role="switch"]').getAttribute('aria-checked'), 'true');
  assert.equal(row().querySelector('.set-problem'), null);
});

test('(−) a change with no state in its answer and a refused read says so', async () => {
  const { made, answer, breaks } = withShell(false);
  breaks();
  knob(made).click();
  answer().resolve(null);
  await settle();
  assert.equal(login(made).el.querySelector('.set-problem').textContent, 'Could not read the new state.');
  assert.equal(knob(made).getAttribute('aria-disabled'), null);
});

test('(−) leaving the page and coming back while a change is out makes no second call', async () => {
  const { made, calls, answer, holds, again } = withShell(false);
  knob(made).click();
  const back = again();
  assert.equal(knob(back).getAttribute('aria-disabled'), 'true');
  assert.equal(knob(back).getAttribute('aria-checked'), 'true');
  knob(back).click();
  assert.deepEqual(calls, ['login-item-on']);
  holds(true);
  answer().resolve(null);
  await settle();
  assert.equal(knob(back).getAttribute('aria-disabled'), null);
  assert.equal(knob(back).getAttribute('aria-checked'), 'true');
});

test('(+) a change made in the tray shows on the page', async () => {
  let on = false;
  const answers = async (_action, real) => ({ ...(await real()), login_item: on });
  const { host } = await start({ hash: '#/settings/general', sections: SECTIONS, shell: answers });
  const toggle = () =>
    parts('.set-row')
      .find((el) => el.querySelector('.set-title').textContent === 'Start at login')
      .querySelector('[role="switch"]');
  assert.equal(toggle().getAttribute('aria-checked'), 'false');
  on = true;
  host.push({ ev: 'shell.state', data: {} });
  await settle();
  assert.equal(toggle().getAttribute('aria-checked'), 'true');
});
