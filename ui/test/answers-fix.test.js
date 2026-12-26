// What a refused, unanswered or half-made save says, in the leave question, the bar and the sidebar.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { El, focus } from './fake-dom.js';
import { bar, mountDom, part, parts, pressable, reset, selected, settle, start } from './settings-app.js';

let restore;
before(() => {
  restore = mountDom();
  El.prototype.scrollIntoView = () => {};
});
after(() => {
  delete El.prototype.scrollIntoView;
  restore();
});
beforeEach(reset);

const save = () => pressable('Save', bar());
const dialog = () => part('dialog');
const question = () => dialog().querySelector('h2').textContent;
const describedBy = () => dialog().getAttribute('aria-describedby');
/** What the dialog is described by, so what a screen reader reads when it opens. */
const dialogSays = () => part(`[id="${describedBy()}"]`)?.textContent;
const buttons = () =>
  dialog()
    .querySelectorAll('button')
    .map((el) => el.textContent);
const alert = () => bar().querySelector('[role="alert"]');
const said = () => part('[id="say"]');
const rail = () => part('[aria-label="Collapse sidebar"]') ?? part('[aria-label="Expand sidebar"]');
const leaveFor = async (app) => {
  app.router.go('#/agents');
  await settle();
};

const UNKNOWN = 'No answer yet, so it is not known whether your changes were saved.';
const UNREAD = 'Saved, but nika could not read the settings back.';
const KEPT = 'Your changes are still here.';
const BUSY = 'nika is busy. Try again in a moment.';

/** Settings with `path` changed and its save out; `land()` and `refuse(error)` answer it. */
async function saving(path = 'ui.theme', value = 'dark') {
  let held = null;
  const answer = (op, _args, real) => {
    if (op !== 'settings.set') return real();
    return new Promise((resolve, reject) => {
      held = { land: () => resolve(real()), refuse: reject };
    });
  };
  const found = await start({ answer });
  found.app.draft.set(path, value);
  save().click();
  return {
    ...found,
    async land() {
      held.land();
      await settle();
    },
    async refuse(error = { code: 'internal' }) {
      held.refuse(error);
      await settle();
    },
  };
}

test('(−) a save refused during the question says so there, and Discard waits', async () => {
  const { app, win, refuse } = await saving();
  await leaveFor(app);
  await refuse();
  assert.equal(parts('dialog').length, 1);
  assert.equal(question(), 'Leave without saving?');
  assert.equal(dialogSays(), `Could not save (internal).`);
  assert.deepEqual(buttons(), ['Stay', 'Discard and leave']);
  assert.equal(focus.el, pressable('Stay'));
  assert.equal(pressable('Discard and leave').disabled, true);
  pressable('Discard and leave').click();
  win.advance(499);
  pressable('Discard and leave').click();
  assert.equal(part('h1').textContent, 'Settings');
  assert.deepEqual(app.draft.changed(), ['ui.theme']);
  win.advance(1);
  pressable('Discard and leave').click();
  assert.equal(part('h1').textContent, 'Agents');
  assert.deepEqual(app.draft.changed(), []);
});

test('(−) a question asked with no save out can discard at once', async () => {
  const { app } = await start();
  app.draft.set('ui.theme', 'dark');
  await leaveFor(app);
  assert.equal(pressable('Discard and leave').disabled, false);
});

test('(−) the words of a refusal describe the dialog; a question without words has no description', async () => {
  const { app, refuse } = await saving();
  await leaveFor(app);
  assert.equal(describedBy(), null);
  await refuse();
  assert.notEqual(describedBy(), null);
  assert.equal(dialogSays(), 'Could not save (internal).');
});

test('(−) a refusal with nothing left to discard says why and offers no discard', async () => {
  const { app, refuse } = await saving();
  app.draft.set('ui.theme', app.store.get().settings.ui.theme);
  await leaveFor(app);
  await refuse();
  assert.deepEqual(app.draft.changed(), []);
  assert.equal(question(), 'Leave Settings?');
  assert.equal(dialogSays(), 'Could not save (internal).');
  assert.deepEqual(buttons(), ['Stay', 'Leave']);
  pressable('Leave').click();
  assert.equal(part('h1').textContent, 'Agents');
});

test('(−) a refused question whose draft gets empty stops offering to discard', async () => {
  const { app, refuse } = await saving();
  await leaveFor(app);
  await refuse();
  assert.equal(question(), 'Leave without saving?');
  const { settings } = app.store.get();
  app.draft.rebase({ ...settings, ui: { ...settings.ui, theme: 'dark' } });
  assert.deepEqual(app.draft.changed(), []);
  assert.equal(question(), 'Leave Settings?');
  assert.deepEqual(buttons(), ['Stay', 'Leave']);
});

test('(−) behind the question the bar shows no other row and takes no focus', async () => {
  const { app, refuse } = await saving('limits.maxAgents', 3);
  await leaveFor(app);
  const tabs = selected();
  await refuse({ code: 'invalid', detail: { field: 'limits.maxAgents', why: 'too many agents' } });
  assert.deepEqual(selected(), tabs);
  assert.equal(dialog().contains(focus.el), true);
  assert.equal(dialogSays(), 'Could not save (invalid).');
  pressable('Stay').click();
  assert.match(alert().textContent, /Could not save/);
  assert.equal(app.draft.problemOf('limits.maxAgents'), 'Too many agents');
  save().click();
  assert.notDeepEqual(selected(), tabs);
});

for (const reason of ['timeout', 'closed']) {
  test(`(−) a save cut with "${reason}" during the question: not known, and nothing to discard`, async () => {
    const { app, refuse } = await saving();
    await leaveFor(app);
    await refuse({ code: 'unavailable', reason });
    assert.equal(dialogSays(), UNKNOWN);
    assert.deepEqual(buttons(), ['Stay', 'Leave']);
    pressable('Leave').click();
    assert.equal(part('h1').textContent, 'Agents');
    assert.deepEqual(app.draft.changed(), ['ui.theme']);
  });
}

test('(−) a read that makes the draft equal does not leave by itself', async () => {
  const { app } = await start();
  app.draft.set('ui.theme', 'dark');
  await leaveFor(app);
  const { settings } = app.store.get();
  app.draft.rebase({ ...settings, ui: { ...settings.ui, theme: 'dark' } });
  assert.equal(part('h1').textContent, 'Settings');
  assert.deepEqual(buttons(), ['Stay', 'Leave']);
  pressable('Leave').click();
  assert.equal(part('h1').textContent, 'Agents');
});

test('(+) a save that lands with a change made meanwhile asks again, and Discard waits', async () => {
  const { app, land } = await saving();
  app.draft.set('limits.maxAgents', 3);
  await leaveFor(app);
  await land();
  assert.equal(question(), 'Leave without saving?');
  assert.equal(pressable('Discard and leave').disabled, true);
  assert.equal(focus.el, pressable('Stay'));
});

for (const [reason, words] of [
  ['busy', `${BUSY} ${KEPT}`],
  [undefined, `nika could not write config.json. ${KEPT}`],
  ['no-host', `nika's host is not connected. ${KEPT}`],
  ['not-running', `nika's host is not reachable. ${KEPT}`],
  ['something-else', 'Could not save (unavailable).'],
]) {
  test(`(−) the bar's words for unavailable "${reason}"`, async () => {
    const { refuse } = await saving();
    await refuse({ code: 'unavailable', reason });
    assert.equal(alert().textContent, words);
  });
}

test('(−) a closed save in the sidebar is not known, not "back as it was"', async () => {
  const answer = (op, _args, real) =>
    op === 'settings.set' ? Promise.reject({ code: 'unavailable', reason: 'closed' }) : real();
  await start({ answer });
  rail().click();
  await settle();
  assert.equal(said().textContent, 'No answer yet. It is not known whether the setting was saved.');
});

/** A save of the old link that lands while the new read is refused. `press()` makes the save. */
async function unread(press) {
  let land = null;
  let lost = false;
  const answer = (op, _args, real) => {
    if (op === 'settings.get' && lost) return Promise.reject({ code: 'internal' });
    if (op !== 'settings.set') return real();
    return new Promise((resolve) => {
      land = () => resolve(real());
    });
  };
  const found = await start({ answer });
  press(found);
  found.link('offline');
  lost = true;
  land();
  await settle();
  return found;
}

test('(−) a save that landed without a new document is not called Saved', async () => {
  const { app } = await unread(({ app }) => {
    app.draft.set('ui.theme', 'dark');
    save().click();
  });
  assert.equal(part('.set-bar-saved').hidden, true);
  assert.doesNotMatch(said().textContent, /Saved/);
  assert.equal(alert().textContent, UNREAD);
  assert.deepEqual(app.draft.changed(), ['ui.theme']);
});

test('(−) the sidebar does not say "back as it was" for a save that landed unread', async () => {
  await unread(() => rail().click());
  assert.ok(said().textContent.endsWith(UNREAD));
});

test('(+) a press on the toggle of a narrow window is seen', async () => {
  const { win } = await start();
  win.media('(max-width: 56.25rem)', true);
  await settle();
  const toggle = rail();
  toggle.click();
  const slots = said().querySelectorAll('span');
  assert.ok(slots.length > 0);
  assert.equal(slots.at(-1).className, 'said-seen');
});

test('(+) the sidebar shortcut in a narrow window says why, and it is seen', async () => {
  const { win } = await start();
  win.media('(max-width: 56.25rem)', true);
  await settle();
  part('.side-link').dispatchEvent({
    type: 'keydown',
    key: '\\',
    ctrlKey: true,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    bubbles: true,
    defaultPrevented: false,
    getModifierState: () => false,
  });
  const slot = said().querySelectorAll('span').at(-1);
  assert.equal(slot?.textContent, 'The window is too narrow for the full sidebar.');
  assert.equal(slot.className, 'said-seen');
});

test('(−) a closed theme save from the palette is not said to have failed', async () => {
  const answer = (op, _args, real) =>
    op === 'settings.set' ? Promise.reject({ code: 'unavailable', reason: 'closed' }) : real();
  await start({ answer });
  part('.topbar-search').click();
  parts('[role="option"]')
    .find((el) => el.querySelector('.palette-label').textContent === 'Use the light theme')
    .click();
  await settle();
  assert.equal(said().textContent, 'No answer yet. It is not known whether that worked.');
});
