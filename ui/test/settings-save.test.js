// The save bar of Settings: what it counts, what it sends, and what each refusal says.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { focus } from './fake-dom.js';
import { bar, mountDom, part, pressable, reset, sectionHeading, selected, settle, start, tab } from './settings-app.js';

let restore;
before(() => {
  restore = mountDom();
});
after(() => restore());
beforeEach(reset);

const save = () => pressable('Save', bar());
const discard = () => pressable('Discard', bar());
const off = (el) => el.getAttribute('aria-disabled') === 'true';
const count = () => part('.set-bar-count').textContent;
const names = () => part('.set-bar-names').textContent;
const alert = () => bar().querySelector('[role="alert"]');
const say = () => part('[id="say"]').textContent;
const savedLine = () => part('.set-bar-saved');

/** An `answer` that holds back every `settings.set` until the test lets it go. */
function held() {
  const waiting = [];
  const answer = (op, _args, real) =>
    op === 'settings.set'
      ? new Promise((resolve, reject) => waiting.push({ resolve: () => resolve(real()), reject }))
      : real();
  return { answer, waiting };
}

const theme = (app, value = 'dark') => app.draft.set('ui.theme', value);

test('(−) nothing to save shows no bar', async () => {
  await start();
  assert.equal(bar().hidden, true);
});

test('(+) the bar counts changes and names the pages', async () => {
  const { app } = await start();
  theme(app);
  assert.equal(bar().hidden, false);
  assert.equal(count(), '1 unsaved change');
  assert.equal(names(), 'General');
  app.draft.set('limits.maxAgents', 3);
  app.draft.set('terminal.engine', 'ghostty');
  assert.equal(count(), '3 unsaved changes');
  assert.equal(names(), 'General, Agents, Terminal');
  discard().click();
  assert.equal(bar().hidden, true);
  assert.deepEqual(app.draft.changed(), []);
});

test('(+) save sends one call of the changed leaves, even on a double press', async () => {
  const { answer, waiting } = held();
  const { app, saves } = await start({ answer });
  theme(app);
  save().click();
  save().click();
  assert.deepEqual(saves, [{ ui: { theme: 'dark' } }]);
  assert.equal(off(save()), true);
  assert.match(save().textContent, /Saving…/);
  waiting[0].resolve();
  await settle();
  assert.equal(app.store.get().settings.ui.theme, 'dark');
  assert.deepEqual(app.draft.changed(), []);
});

test('(+) after a save the bar says Saved for 4 s, once through the live region', async () => {
  const { app, win } = await start();
  theme(app);
  save().focus();
  save().click();
  await settle();
  assert.equal(bar().hidden, false);
  assert.equal(savedLine().hidden, false);
  assert.match(savedLine().textContent, /Saved/);
  assert.ok(savedLine().querySelector('svg'));
  assert.equal(say(), 'Saved');
  assert.equal(focus.el, sectionHeading());
  win.advance(3999);
  assert.equal(savedLine().hidden, false);
  win.advance(1);
  assert.equal(bar().hidden, true);
});

test('(−) an edit ends the word Saved', async () => {
  const { app, win } = await start();
  theme(app);
  save().click();
  await settle();
  theme(app, 'light');
  assert.equal(savedLine().hidden, true);
  assert.equal(count(), '1 unsaved change');
  win.advance(4000);
  assert.equal(bar().hidden, false);
});

test('(+) an edit made while the save is out stays unsaved, also one that goes back', async () => {
  const { answer, waiting } = held();
  const { app } = await start({ answer });
  theme(app);
  save().click();
  theme(app, 'system');
  app.draft.set('limits.maxAgents', 3);
  waiting[0].resolve();
  await settle();
  assert.equal(app.store.get().settings.ui.theme, 'dark');
  assert.equal(app.draft.get('ui.theme'), 'system');
  assert.deepEqual(app.draft.patch(), { ui: { theme: 'system' }, limits: { maxAgents: 3 } });
  assert.equal(count(), '2 unsaved changes');
  assert.match(savedLine().textContent, /Saved/);
});

test('(−) after a refusal an edit that went back to the saved value is gone', async () => {
  const { answer, waiting } = held();
  const { app } = await start({ answer });
  theme(app);
  save().click();
  theme(app, 'system');
  waiting[0].reject({ code: 'internal' });
  await settle();
  assert.deepEqual(app.draft.changed(), []);
});

test('(−) without settings there is no bar and nothing is sent', async () => {
  const { app, saves } = await start();
  theme(app);
  // The button is kept in hand, so it can still be pressed once the bar is gone.
  const button = save();
  app.store.set({ settings: null });
  assert.equal(bar(), null);
  button.click();
  await settle();
  assert.deepEqual(saves, []);
});

test('(−) offline Save is disabled and says why; Discard works', async () => {
  const { app, link, saves } = await start();
  theme(app);
  link('offline');
  assert.equal(off(save()), true);
  assert.match(save().textContent, /nika's host is not connected\./);
  save().click();
  assert.deepEqual(saves, []);
  link('online');
  await settle();
  assert.equal(off(save()), false);
  link('offline');
  discard().click();
  assert.equal(bar().hidden, true);
  assert.deepEqual(app.draft.changed(), []);
});

test('(−) Save with a problem sends nothing and opens the first row that has one', async () => {
  const { app, saves, win } = await start();
  theme(app);
  app.draft.set('limits.maxAgents', 0, 'Too few');
  save().click();
  assert.deepEqual(saves, []);
  assert.deepEqual(selected(), ['Agents']);
  assert.equal(win.location.hash, '#/settings/agents');
  assert.ok(part('.set-bad'));
  assert.ok(part('.set-row').contains(focus.el));
});

test('(−) a refused field opens its page', async () => {
  const { app, saves, win } = await start();
  app.draft.set('limits.maxAgents', 0);
  save().click();
  await settle();
  assert.equal(saves.length, 1);
  assert.deepEqual(selected(), ['Agents']);
  assert.equal(win.location.hash, '#/settings/agents');
  assert.equal(part('.set-problem').textContent, 'Must be an integer from 1 to 8');
  assert.ok(part('.set-row').contains(focus.el));
  assert.equal(alert(), null);
  assert.equal(app.draft.get('limits.maxAgents'), 0);
  // The problem holds the next Save; an edit clears it and Save sends again.
  save().click();
  assert.equal(saves.length, 1);
  app.draft.set('limits.maxAgents', 4);
  assert.equal(part('.set-problem'), null);
  save().click();
  await settle();
  assert.equal(saves.length, 2);
  assert.deepEqual(app.draft.changed(), []);
});

const REFUSED_MAX = { code: 'invalid', detail: { field: 'limits.maxAgents', why: 'must be an integer from 1 to 8' } };

/** Saves 0 as the limit, sets `after` while the save is out, then lets the host refuse the 0. */
async function refusedAfter(after) {
  const { answer, waiting } = held();
  const found = await start({ answer });
  found.app.draft.set('limits.maxAgents', 0);
  save().click();
  found.app.draft.set('limits.maxAgents', after);
  waiting[0].reject(REFUSED_MAX);
  await settle();
  return found;
}

test('(−) a refusal does not mark a value that was changed while the save was out', async () => {
  const { app, saves } = await refusedAfter(4);
  assert.deepEqual(app.draft.problems(), []);
  assert.equal(part('.set-problem'), null);
  assert.equal(alert().textContent, 'Could not save (invalid).');
  save().click();
  assert.deepEqual(saves[1], { limits: { maxAgents: 4 } });
});

test('(−) a refusal after the value went back leaves nothing unsaved and nothing blocked', async () => {
  const { app, saves } = await refusedAfter(5);
  assert.deepEqual(app.draft.changed(), []);
  assert.equal(alert().textContent, 'Could not save (invalid).');
  assert.equal(bar().hidden, false);
  theme(app);
  save().click();
  assert.deepEqual(saves[1], { ui: { theme: 'dark' } });
});

test('(−) a save that is out holds back the next one, also after leaving and coming back', async () => {
  const { answer, waiting } = held();
  const { app, win, saves } = await start({ answer });
  theme(app);
  save().click();
  win.open('#/reports');
  pressable('Discard and leave').click();
  win.open('#/settings');
  app.draft.set('limits.maxAgents', 3);
  assert.match(save().textContent, /Saving…/);
  save().click();
  assert.equal(saves.length, 1);
  waiting[0].resolve();
  await settle();
  assert.equal(off(save()), false);
  assert.equal(app.draft.get('limits.maxAgents'), 3);
  save().click();
  assert.deepEqual(saves[1], { limits: { maxAgents: 3 } });
});

const REFUSALS = [
  [{ code: 'conflict', reason: 'config-full' }, 'config.json is full. Remove something first.'],
  [{ code: 'conflict' }, 'Could not save (conflict).'],
  [{ code: 'unavailable' }, 'nika could not write config.json. Your changes are still here.'],
  [{ code: 'invalid' }, 'Could not save (invalid).'],
  [{ code: 'invalid', detail: { field: 'nope.nope', why: 'x' } }, 'Could not save (invalid).'],
  [{ code: 'invalid', detail: { field: 'ui.sidebar', why: 'x' } }, 'Could not save (invalid).'],
  [{ code: 'invalid', detail: { field: 'host.afterRestart', why: 'x' } }, 'Could not save (invalid).'],
  [{ code: 'invalid', detail: { field: 'limits.maxAgents', why: '' } }, 'Could not save (invalid).'],
  [{ code: 'invalid', detail: { field: 'limits.maxAgents', why: 4 } }, 'Could not save (invalid).'],
  [{ code: 'invalid', detail: { field: 'ui', why: 'must be an object' } }, 'Could not save (invalid).'],
  [{ code: 'invalid', detail: { field: 'patch', why: 'x' } }, 'Could not save (invalid).'],
  [{ code: 'invalid', detail: { field: 'compaction.pct', why: 'x' } }, 'Could not save (invalid).'],
  [{ code: 'internal' }, 'Could not save (internal).'],
  [{ code: 'busy' }, 'Could not save (busy).'],
  ['not an object', 'Could not save (internal).'],
];

test('(−) a refused save keeps every edit and says why in an alert', async () => {
  for (const [error, words] of REFUSALS) {
    reset();
    const answer = (op, _args, real) => (op === 'settings.set' ? Promise.reject(error) : real());
    const { app } = await start({ answer });
    theme(app);
    app.draft.set('limits.maxAgents', 3);
    save().click();
    await settle();
    const label = JSON.stringify(error);
    assert.equal(alert().textContent, words, label);
    assert.deepEqual(app.draft.patch(), { ui: { theme: 'dark' }, limits: { maxAgents: 3 } }, label);
    assert.equal(off(save()), false, label);
  }
});

const UNWRITTEN = 'nika could not write config.json.';

test('(−) after a Discard during the save the refusal does not say the changes are still here', async () => {
  for (const [code, words] of [
    ['unavailable', UNWRITTEN],
    ['invalid', 'Could not save (invalid).'],
  ]) {
    reset();
    const { answer, waiting } = held();
    const { app } = await start({ answer });
    theme(app);
    save().click();
    discard().click();
    waiting[0].reject({ code });
    await settle();
    assert.deepEqual(app.draft.changed(), [], code);
    assert.equal(bar().hidden, false, code);
    assert.equal(alert().textContent, words, code);
  }
});

test('(−) the refusal goes with the next edit, save or discard', async () => {
  let refused = true;
  const answer = (op, _args, real) =>
    op === 'settings.set' && refused ? Promise.reject({ code: 'internal' }) : real();
  const { app } = await start({ answer });
  theme(app);
  save().click();
  await settle();
  assert.ok(alert());
  theme(app, 'light');
  assert.equal(alert(), null);
  save().click();
  await settle();
  assert.ok(alert());
  refused = false;
  save().click();
  await settle();
  assert.equal(alert(), null);
  refused = true;
  theme(app, 'system');
  save().click();
  await settle();
  discard().click();
  assert.equal(bar().hidden, true);
});

test('(+) Discard moves the focus it held to the section heading', async () => {
  const { app } = await start();
  theme(app);
  tab('General').focus();
  discard().focus();
  discard().click();
  assert.equal(focus.el, sectionHeading());
});

test('(−) a save that answers after the page left touches nothing', async () => {
  const { answer, waiting } = held();
  const { app, win } = await start({ answer });
  theme(app);
  save().click();
  app.stop();
  win.open('#/reports');
  waiting[0].resolve();
  await settle();
  assert.equal(say(), '');
});
