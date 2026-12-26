// A real host answers late, out of order or not at all. The page must still show what the host holds.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { createPrefs } from '../src/widgets/sidebar/index.js';
import { El } from './fake-dom.js';
import { bar, mountDom, part, parts, pressable, reset, settle, start } from './settings-app.js';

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
const alert = () => bar()?.querySelector('[role="alert"]');
const say = () => part('[id="say"]').textContent;
const rail = () => parts('button').find((el) => el.getAttribute('aria-label') === 'Collapse sidebar');
const settings = (app) => app.store.get().settings;
const TIMEOUT = { code: 'unavailable', reason: 'timeout' };

/**
 * An `answer` that holds back the settings calls `holds` picks. The host takes the call at once; only its answer waits.
 * `release(i)` gives the i-th answer, `drain()` all of them, the last first.
 */
function held(holds = () => true) {
  const waiting = [];
  const answer = (op, _args, real) => {
    if (!op.startsWith('settings.') || !holds(op)) return real();
    const taken = real();
    return new Promise((resolve, reject) => waiting.push({ op, resolve: () => resolve(taken), reject }));
  };
  const drain = async () => {
    while (waiting.length > 0) {
      waiting.pop().resolve();
      await settle();
    }
  };
  return { answer, waiting, drain };
}

test('(+) a read asked before a save does not overwrite it', async () => {
  const { answer, waiting, drain } = held((op) => op === 'settings.get');
  const { app } = await start({ answer });
  rail().click();
  await settle();
  assert.equal(waiting.length, 1);
  await drain();
  assert.equal(settings(app).ui.sidebar, 'rail');
});

test('(+) two saves answered in the other order end with both', async () => {
  const { answer, drain } = held((op) => op === 'settings.set');
  const { app } = await start({ answer });
  app.draft.set('limits.maxAgents', 3);
  save().click();
  rail().click();
  await drain();
  assert.equal(settings(app).limits.maxAgents, 3);
  assert.equal(settings(app).ui.sidebar, 'rail');
  assert.deepEqual(app.draft.changed(), []);
});

test('(+) a read asked after a save that is out does not answer with the older document', async () => {
  // The host runs each call on its own thread, so this read may answer before the save it was asked after.
  let before = null;
  let saveOut = false;
  let release = null;
  let reads = 0;
  const answer = (op, _args, real) => {
    if (op === 'settings.get') {
      reads += 1;
      if (reads === 1) return Promise.reject({ code: 'internal' });
      if (saveOut) return before;
    }
    if (op !== 'settings.set') return real();
    const taken = real();
    saveOut = true;
    return new Promise((resolve) => {
      release = () => {
        saveOut = false;
        resolve(taken);
      };
    });
  };
  const found = await start({ answer });
  const { app, host } = found;
  before = host.invoke('host_call', { op: 'settings.get', args: {} });
  await before;
  rail().click();
  pressable('Try again').click();
  await settle();
  release();
  await settle();
  assert.equal(settings(app).ui.sidebar, 'rail');
});

test("(−) the answer of an old link's save is not stored: the settings are read again", async () => {
  const waiting = [];
  const answer = (op, _args, real) => {
    if (op !== 'settings.set') return real();
    return new Promise((resolve) => waiting.push(resolve));
  };
  const { app, host, ops, link } = await start({ answer });
  const old = await host.invoke('host_call', { op: 'settings.get', args: {} });
  old.settings.limits.maxAgents = 7;
  rail().click();
  link('connecting');
  link('online');
  await settle();
  const reads = ops.filter((op) => op === 'settings.get').length;
  waiting[0](old);
  await settle();
  assert.notEqual(settings(app).limits.maxAgents, 7);
  assert.equal(ops.filter((op) => op === 'settings.get').length, reads + 1);
});

test('(−) a save that waits for its turn is not sent to another host', async () => {
  const { answer, drain } = held((op) => op === 'settings.set');
  const { app, saves, link } = await start({ answer });
  app.draft.set('limits.maxAgents', 3);
  rail().click();
  save().click();
  link('offline');
  await drain();
  assert.equal(saves.length, 1);
  // `closed` also ends a call that was sent, so the words are the ones that are true in both cases.
  assert.equal(alert().textContent, 'No answer yet, so it is not known whether your changes were saved.');
  assert.deepEqual(app.draft.patch(), { limits: { maxAgents: 3 } });
});

test("(+) a new link's reads do not wait for a call of the old one", async () => {
  const { answer } = held((op) => op === 'settings.set');
  const { ops, link } = await start({ answer });
  rail().click();
  const reads = ops.filter((op) => op === 'settings.get').length;
  link('connecting');
  link('online');
  await settle();
  assert.equal(ops.filter((op) => op === 'settings.get').length, reads + 1);
});

test('(+) a palette theme picked during a save leaves the word Saved up', async () => {
  const { answer, drain } = held((op) => op === 'settings.set');
  const { app } = await start({ answer });
  app.draft.set('ui.theme', 'dark');
  save().click();
  part('.topbar-search').click();
  parts('[role="option"]')
    .find((el) => el.querySelector('.palette-label').textContent === 'Use the light theme')
    .click();
  await drain();
  assert.equal(settings(app).ui.theme, 'light');
  assert.equal(part('.set-bar-saved').hidden, false);
});

test('(+) a save that timed out says that it is not known, and reads again', async () => {
  // The shell ends a call that never answers after 30 s with this refusal; the host may still have saved.
  const answer = (op, _args, real) => {
    if (op !== 'settings.set') return real();
    real();
    return Promise.reject(TIMEOUT);
  };
  const { app, ops } = await start({ answer });
  app.draft.set('limits.maxAgents', 3);
  const reads = ops.filter((op) => op === 'settings.get').length;
  save().click();
  await settle();
  assert.equal(ops.filter((op) => op === 'settings.get').length, reads + 1);
  assert.equal(settings(app).limits.maxAgents, 3);
  assert.equal(alert().textContent, 'No answer yet, so it is not known whether your changes were saved.');
  assert.equal(bar().hidden, false);
  app.draft.set('limits.maxAgents', 4);
  assert.equal(alert(), null);
});

test('(+) a sidebar choice that timed out does not say it is back as it was', async () => {
  const answer = (op, _args, real) => (op === 'settings.set' ? Promise.reject(TIMEOUT) : real());
  await start({ answer });
  rail().click();
  await settle();
  assert.equal(say(), 'No answer yet. It is not known whether the setting was saved.');
});

test('(+) a palette theme that timed out does not say it did not work', async () => {
  const answer = (op, _args, real) => (op === 'settings.set' ? Promise.reject(TIMEOUT) : real());
  await start({ answer });
  part('.topbar-search').click();
  parts('[role="option"]')
    .find((el) => el.querySelector('.palette-label').textContent === 'Use the light theme')
    .click();
  await settle();
  assert.equal(say(), 'No answer yet. It is not known whether that worked.');
});

test('(−) a listener that throws does not block the saves after it', async (t) => {
  const reported = [];
  const before = globalThis.reportError;
  globalThis.reportError = (error) => reported.push(error);
  t.after(() => {
    globalThis.reportError = before;
  });
  const sent = [];
  const prefs = createPrefs({ save: async (patch) => sent.push(patch), say: () => {} });
  let calls = 0;
  prefs.subscribe(() => {
    calls += 1;
    if (calls === 2) throw new Error('drawing failed');
  });
  prefs.choose('sidebar', 'rail');
  await settle();
  prefs.choose('pageWidth', 'full');
  await settle();
  assert.deepEqual(sent, [{ ui: { sidebar: 'rail' } }, { ui: { pageWidth: 'full' } }]);
  assert.equal(reported.length, 1);
});
