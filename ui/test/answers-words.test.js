// What the page says and to whom: names that start with the shown words, messages that are neither lost nor said
// twice, a running action, focus and tooltips.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { counts } from '../src/entities/session/index.js';
import { attachTooltips, openDialog } from '../src/shared/index.js';
import { focus } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';
import { mountDom, part, parts, pressable, reset, settle, start } from './settings-app.js';

let restore;
before(() => {
  restore = mountDom();
});
after(() => {
  reset();
  restore();
});
beforeEach(reset);

const say = () => part('[id="say"]');
const EMPTY = JSON.parse(FIXTURES['snapshot-empty.json']);
const group = (sessions) => ({ key: 'a'.repeat(16), kind: 'project', name: 'web-shop', sessions });
const rows = (n, state) => Array.from({ length: n }, (_, i) => ({ session: `${state}-${i}`, state, agent: null }));
const refused = () => Promise.reject({ code: 'internal' });
const noSave = (op, _args, real) => (op === 'settings.set' ? refused() : real());
const collapse = () => part('[aria-label="Collapse sidebar"]').click();

test('(+) a capped pill is named with the shown words first, then the whole number', async () => {
  const { host } = await start({ hash: '#/agents' });
  const sessions = [...rows(120, 'attention'), ...rows(100, 'working')];
  host.push({ ev: 'agents', data: { ...EMPTY, groups: [group(sessions)] } });
  await settle();
  const names = parts('.pill').map((pill) => pill.getAttribute('aria-label'));
  assert.deepEqual(names, ['99+ need you, 120 in all', '99+ working · 1 project, 100 in all']);
});

test('(+) an agent no file shows yet counts as live, a failed one does not', () => {
  const failed = { session: 'f', state: 'unseen', agent: { status: 'failed' } };
  const found = counts({ groups: [group([...rows(2, 'unseen'), failed])] });
  assert.equal(found.groups.get('a'.repeat(16)).live, 2);
});

test('(+) a message while a dialog is open is said inside the dialog', async () => {
  const { link } = await start({ hash: '#/agents' });
  openDialog({ doc: document, title: 'Any dialog' });
  link('offline');
  await settle();
  assert.equal(part('.dialog-say')?.getAttribute('role'), 'status');
  assert.match(part('.dialog-say').textContent, /host is not running/);
});

test('(−) a lost link does not replace a refusal', async () => {
  const { link } = await start({ answer: noSave });
  collapse();
  await settle();
  const first = say().firstElementChild;
  assert.match(first.textContent, /Could not save the setting/);
  link('offline');
  await settle();
  assert.match(say().textContent, /Could not save the setting/);
  assert.match(say().textContent, /host is not running/);
  assert.equal(first.isConnected, true);
});

test('(−) a route change with the link lost does not say the lost link again', async () => {
  const { app, link } = await start({ hash: '#/agents' });
  link('offline');
  await settle();
  const said = say().firstElementChild;
  app.router.go('#/reports');
  assert.equal(say().firstElementChild, said);
  assert.equal(say().textContent, "nika's host is not running");
});

test('(+) the same refusal twice is new in the live region the second time, and it is seen', async () => {
  await start({ answer: noSave });
  const press = async () => {
    collapse();
    await settle();
    return say().firstElementChild;
  };
  const first = await press();
  const second = await press();
  assert.equal(second.textContent, first.textContent);
  assert.notEqual(second, first);
  assert.equal(first.isConnected, false);
  assert.equal(second.className, 'said-seen');
});

test('(−) news that is no refusal stays unseen', async () => {
  const { link } = await start({ hash: '#/agents' });
  link('offline');
  await settle();
  assert.equal(say().firstElementChild?.className, 'visually-hidden');
});

test('(−) a running action of a page state is still running after a route change', async () => {
  let pings = 0;
  const answer = (op, _args, real) => {
    if (op === 'snapshot.get') return Promise.reject({ code: 'unavailable', reason: 'closed' });
    if (op !== 'ping') return real();
    pings += 1;
    return new Promise(() => {});
  };
  const { app, link } = await start({ hash: '#/agents', answer });
  link('offline');
  await settle();
  pressable("Start nika's host").click();
  app.router.go('#/reports');
  const again = pressable("Start nika's host");
  assert.equal(again.getAttribute('aria-disabled'), 'true');
  again.click();
  await settle();
  assert.equal(pings, 1);
});

test('(+) focus goes to the heading when Try again goes away on a reconnect', async () => {
  let reads = 0;
  const answer = (op, _args, real) => {
    if (op !== 'settings.get') return real();
    reads += 1;
    return reads === 1 ? refused() : new Promise(() => {});
  };
  const { link } = await start({ hash: '#/settings', answer });
  pressable('Try again').focus();
  link('offline');
  link('online');
  await settle();
  assert.equal(pressable('Try again'), undefined);
  assert.equal(focus.el, part('h1'));
});

/** One anchor with two children under a tooltip. */
function tipped() {
  const win = fakeWindow('');
  const anchor = document.createElement('button');
  anchor.setAttribute('data-tip', 'Old words');
  const one = document.createElement('span');
  const two = document.createElement('span');
  anchor.append(one, two);
  document.body.append(anchor);
  const stop = attachTooltips({ doc: document, win });
  const fire = (el, type, extra = {}) => el.dispatchEvent({ type, bubbles: true, defaultPrevented: false, ...extra });
  return { win, anchor, one, two, stop, fire };
}

test('(−) a dismissed tooltip does not come back between the children of its element', () => {
  const { win, one, two, stop, fire } = tipped();
  fire(one, 'pointerover');
  win.advance(400);
  fire(one, 'keydown', { key: 'Escape' });
  fire(one, 'pointerout', { relatedTarget: two });
  fire(two, 'pointerover');
  win.advance(400);
  assert.equal(part('.tooltip'), null);
  stop();
});

test('(+) a dismissed tooltip comes back after the pointer left and returned', () => {
  const { win, one, stop, fire } = tipped();
  fire(one, 'pointerover');
  win.advance(400);
  fire(one, 'keydown', { key: 'Escape' });
  fire(one, 'pointerout', { relatedTarget: document.body });
  fire(one, 'pointerover');
  win.advance(400);
  assert.ok(part('.tooltip'));
  stop();
});

test('(+) changed words change in the shown tooltip', () => {
  const { win, anchor, one, stop, fire } = tipped();
  fire(one, 'pointerover');
  win.advance(400);
  anchor.setAttribute('data-tip', 'New words');
  win.mutate();
  assert.equal(part('.tooltip').textContent, 'New words');
  stop();
});
