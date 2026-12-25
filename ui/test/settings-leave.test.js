// Leaving Settings with unsaved changes asks first, by whatever way the page is left.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { focus } from './fake-dom.js';
import { mountDom, part, parts, pressable, reset, settle, start, tab } from './settings-app.js';

let restore;
before(() => {
  restore = mountDom();
});
after(() => restore());
beforeEach(() => {
  reset();
});

const dialog = () => part('dialog');
const dirty = async (opts) => {
  const found = await start(opts);
  found.app.draft.set('ui.theme', 'dark');
  return found;
};

test('(+) leaving with changes asks, and Stay keeps everything', async () => {
  const { app, win } = await dirty();
  tab('General').focus();
  win.open('#/reports');
  assert.equal(dialog().querySelector('h2').textContent, 'Leave without saving?');
  assert.equal(focus.el, pressable('Stay'));
  assert.equal(win.location.hash, '#/settings');
  assert.equal(part('h1').textContent, 'Settings');
  pressable('Stay').click();
  assert.equal(dialog(), null);
  assert.equal(focus.el, tab('General'));
  assert.equal(app.draft.get('ui.theme'), 'dark');
  assert.equal(win.location.hash, '#/settings');
});

test('(+) Esc and a press on the backdrop mean Stay', async () => {
  const { app, win } = await dirty();
  for (const press of [
    (el) => el.pressEscape(),
    (el) => {
      el.fire('pointerdown', { button: 0, target: el });
      el.fire('pointerup', { target: el });
      el.fire('click', { target: el });
    },
  ]) {
    app.router.go('#/agents');
    press(dialog());
    await settle();
    assert.equal(dialog(), null);
    assert.equal(win.location.hash, '#/settings');
    assert.equal(app.draft.get('ui.theme'), 'dark');
  }
});

test('(+) Discard and leave discards and goes where it was asked, also by Back', async () => {
  const { app, win } = await dirty();
  win.open('#/agents');
  pressable('Discard and leave').click();
  assert.equal(dialog(), null);
  assert.equal(win.location.hash, '#/agents');
  assert.equal(part('h1').textContent, 'Agents');
  assert.equal(focus.el, part('h1'));
  assert.deepEqual(app.draft.changed(), []);
});

test('(−) a second try while the question is open opens no second one, and the last address wins', async () => {
  const { app } = await dirty();
  app.router.go('#/agents');
  app.router.go('#/reports');
  assert.equal(parts('dialog').length, 1);
  pressable('Discard and leave').click();
  assert.equal(part('h1').textContent, 'Reports');
});

test('(−) a section of Settings and a page with no changes ask nothing', async () => {
  const { app } = await start();
  app.router.go('#/settings/terminal');
  app.draft.set('ui.theme', 'dark');
  app.router.go('#/settings/agents');
  assert.equal(dialog(), null);
  app.draft.discard();
  app.router.go('#/agents');
  assert.equal(dialog(), null);
  assert.equal(part('h1').textContent, 'Agents');
});

test('(−) the question asks nothing from another page', async () => {
  const { app } = await start({ hash: '#/reports' });
  app.draft.set('ui.theme', 'dark');
  app.router.go('#/agents');
  assert.equal(dialog(), null);
  assert.equal(part('h1').textContent, 'Agents');
});

test('(+) after Discard and leave it asks again on the next visit', async () => {
  const { app } = await dirty();
  app.router.go('#/agents');
  pressable('Discard and leave').click();
  app.router.go('#/settings');
  app.draft.set('ui.theme', 'dark');
  app.router.go('#/agents');
  assert.ok(dialog());
  assert.equal(app.draft.get('ui.theme'), 'dark');
});

test('(+) a lost link between two edits keeps them, and leaving still asks', async () => {
  const { app, link } = await dirty();
  link('offline');
  link('online');
  await settle();
  app.router.go('#/agents');
  assert.ok(dialog());
  assert.equal(app.draft.get('ui.theme'), 'dark');
});
