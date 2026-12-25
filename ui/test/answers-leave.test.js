// A save that is out while the page is left, or while the link goes.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { bar, mountDom, part, parts, pressable, reset, settle, start } from './settings-app.js';

let restore;
before(() => {
  restore = mountDom();
});
after(() => restore());
beforeEach(reset);

const save = () => pressable('Save', bar());
const dialog = () => part('dialog');
const question = () => dialog().querySelector('h2').textContent;
const count = () => part('.set-bar-count');

/** The page on Settings with the theme changed and its save out; `land()` and `refuse()` answer it. */
async function saving(asked = {}) {
  let held = null;
  const answer = (op, args, real) => {
    if (op !== 'settings.set') return asked.answer ? asked.answer(op, args, real) : real();
    return new Promise((resolve, reject) => {
      held = { land: () => resolve(real()), refuse: () => reject({ code: 'internal' }) };
    });
  };
  const found = await start({ ...asked, answer });
  found.app.draft.set('ui.theme', 'dark');
  save().click();
  const then = (how) => async () => {
    held[how]();
    await settle();
  };
  return { ...found, land: then('land'), refuse: then('refuse') };
}

test('(+) leaving during a save asks in words that are true then, and Leave keeps the changes', async () => {
  const { app } = await saving();
  app.router.go('#/agents');
  assert.equal(question(), 'Leave while nika is saving?');
  assert.equal(pressable('Discard and leave'), undefined);
  pressable('Leave').click();
  assert.equal(part('h1').textContent, 'Agents');
  assert.deepEqual(app.draft.changed(), ['ui.theme']);
});

test('(+) when the save lands while the question is open, the page leaves', async () => {
  const { app, land } = await saving();
  app.router.go('#/agents');
  await land();
  assert.equal(dialog(), null);
  assert.equal(part('h1').textContent, 'Agents');
});

test('(−) a refused save while the question is open asks the usual question', async () => {
  const { app, refuse } = await saving();
  app.router.go('#/agents');
  await refuse();
  assert.equal(parts('dialog').length, 1);
  assert.equal(question(), 'Leave without saving?');
  pressable('Stay').click();
  assert.equal(part('h1').textContent, 'Settings');
});

test('(−) after Stay a save that lands moves nothing', async () => {
  const { app, land } = await saving();
  app.router.go('#/agents');
  pressable('Stay').click();
  await land();
  assert.equal(part('h1').textContent, 'Settings');
});

test('(+) a lost link does not take away a page that needs no sessions, so a refusal is still shown', async () => {
  const answer = (op, _args, real) => (op === 'snapshot.get' ? Promise.reject({ code: 'internal' }) : real());
  const { link, refuse } = await saving({ answer });
  link('offline');
  assert.ok(part('.banner'));
  await refuse();
  assert.match(bar().querySelector('[role="alert"]').textContent, /Could not save/);
});

test('(−) a lost link before any settings still shows the offline state', async () => {
  const answer = (op, _args, real) => (op === 'snapshot.get' || op === 'settings.get' ? new Promise(() => {}) : real());
  const { link } = await start({ answer });
  link('offline');
  assert.equal(part('.banner'), null);
  assert.ok(part('.page-state-offline'));
});

test('(+) with nothing left to count, the bar says no number beside Saving…', async () => {
  const { app } = await saving();
  app.router.go('#/agents');
  pressable('Leave').click();
  app.router.go('#/settings');
  app.draft.discard();
  assert.equal(count().hidden, true);
  assert.equal(count().textContent, '');
  assert.match(save().textContent, /Saving…/);
});
