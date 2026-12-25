// The page with a real host: a host that is missing, another nika's or updated, the first step and the notices of
// a migration.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createFakeHost, SCENARIOS } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { createBridge } from '../src/shared/index.js';
import { fakeWindow } from './fake-window.js';
import {
  holder,
  lost,
  lostText,
  OPS,
  part,
  pressable,
  reset,
  running,
  said,
  settle,
  start,
  withDom,
} from './link-page.js';

withDom();

const LOAD = ['subscribe', 'snapshot.get', 'settings.get', 'models.list', 'modes.list'];
const notes = () => part('.banner-notices');

const NOT_NIKA = 'Another nika install runs the host. It stops when no agent runs and nothing uses it.';
const RUNNING = "nika's host is not running. Your agents run inside the host. Start it to see them.";

// Reason, banner text, button.
const LINKS = [
  ['not-running', RUNNING, "Start nika's host"],
  ['closed', RUNNING, "Start nika's host"],
  ['not-nika', NOT_NIKA, 'Try again'],
  ['no-program', 'The nika program is missing next to this app. Install nika again.', null],
  ['setup', 'nika cannot read its own folders.', 'Try again'],
  ['something-new', RUNNING, "Start nika's host"],
  [null, RUNNING, "Start nika's host"],
];

test('(+) each link state has its words and its action, over old data and without it', async () => {
  for (const [reason, words, action] of LINKS) {
    reset();
    const { link, calls } = await start();
    link('offline', reason);
    assert.equal(lostText(), words, String(reason));
    const button = lost().querySelector('button');
    assert.equal(button?.querySelector('.btn-label').textContent ?? null, action, String(reason));
    button?.click();
    await settle();
    assert.equal(calls.filter((call) => call === 'ping').length, action ? 1 : 0, String(reason));
  }
});

test('(+) without data the page says it in its place, with the same action', async () => {
  const { link } = await start({ scenario: 'loading', hash: '#/agents' });
  link('offline', 'not-nika');
  const state = part('.page-state-offline');
  assert.match(state.textContent, /Another nika install runs the host/);
  assert.equal(state.querySelector('button').querySelector('.btn-label').textContent, 'Try again');
  link('offline', 'no-program');
  assert.match(part('.page-state-offline').textContent, /program is missing/);
  assert.equal(part('.page-state-offline').querySelector('button'), null);
});

test('(+) Start sends one ping and shows busy', async () => {
  const held = holder();
  const answer = (op, _args, real) => (op === 'ping' ? held.hold(real) : real());
  const { link, calls } = await start({ answer });
  link('offline', 'not-running');
  const button = lost().querySelector('button');
  button.click();
  await settle();
  assert.equal(button.getAttribute('aria-disabled'), 'true');
  button.click();
  assert.equal(calls.filter((call) => call === 'ping').length, 1);
  held.waiting[0].land({});
});

test('(−) while offline the page calls nothing by itself', async () => {
  const { link, calls } = await start();
  calls.length = 0;
  link('offline', 'not-running');
  link('offline', 'closed');
  for (let turn = 0; turn < 5; turn++) await settle();
  assert.deepEqual(calls, []);
});

test('(+) back online: everything is read again once and the banner goes', async () => {
  const { link, calls } = await start();
  link('offline', 'not-running');
  calls.length = 0;
  link('online');
  await settle();
  link('online');
  await settle();
  assert.deepEqual(calls, LOAD);
  assert.equal(lost(), null);
});

test('(+) old data stays under the banner', async () => {
  const { app, link } = await start({ hash: '#/agents' });
  const before = app.store.get().snapshot;
  link('offline', 'not-running');
  assert.ok(lost());
  assert.equal(app.store.get().snapshot, before);
  assert.equal(part('.page-state-offline'), null);
});

test('(+) the page waits for listen before it asks for the window state', async () => {
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS });
  let listening = false;
  let asked = null;
  const invoke = (name, args) => {
    if (name === 'window' && args.action === 'state') asked = listening;
    return host.invoke(name, args);
  };
  const listen = async (name, fn) => {
    await settle();
    listening = true;
    return host.listen(name, fn);
  };
  const app = await boot({ bridge: createBridge({ invoke, listen }), doc: document, win: fakeWindow('') });
  running.push(app);
  assert.equal(asked, true);
});

test('(+) the mismatch banner names the agents and sends one restart-host, with no dialog of its own', async () => {
  const { link, calls } = await start();
  link('mismatch', 'proto', 3);
  assert.equal(lostText(), 'nika was updated. Restart the host to use this version. This ends 3 agents.');
  lost().querySelector('button').click();
  await settle();
  assert.equal(calls.filter((call) => call === 'restart-host').length, 1);
  assert.equal(part('dialog'), null);
});

test('(+) a save while offline says the host is not reachable and keeps the edits', async () => {
  for (const reason of ['not-running', 'not-nika', 'no-program', 'setup']) {
    reset();
    const answer = (op, _args, real) =>
      op === 'settings.set' ? Promise.reject({ code: 'unavailable', reason }) : real();
    const { app } = await start({ answer, hash: '#/settings' });
    app.draft.set('ui.theme', 'dark');
    pressable('Save').click();
    await settle();
    assert.equal(part('.set-alert').textContent, "nika's host is not reachable. Your changes are still here.", reason);
    assert.deepEqual(app.draft.changed(), ['ui.theme'], reason);
  }
});

test('(+) no project shows the first step, and adding one leaves it', async () => {
  const project = { key: 'a'.repeat(16), kind: 'project', name: 'web-shop', sessions: [] };
  const command = (name, _args, real) => (name === 'pick_folder' ? Promise.resolve({ added: true, project }) : real());
  const { host, calls } = await start({ scenario: 'empty', command });
  assert.match(part('.page-state-no-projects').textContent, /Add your first project/);
  part('.page-state-no-projects').querySelector('button').click();
  await settle();
  assert.equal(calls.filter((call) => call === 'pick_folder').length, 1);
  const snapshot = JSON.parse(FIXTURES['snapshot-empty.json']);
  host.push({ ev: 'agents', data: { ...snapshot, groups: [project] } });
  assert.equal(part('.page-state-no-projects'), null);
});

const WARNING = 'the theme could not be carried over';
/** An `answer` whose settings carry notices until `told.seen`; `inner` answers the calls themselves. */
const noticed = (told, inner) => async (op, args, real) => {
  const value = await inner(op, args, real);
  if (op === 'settings.get' && !told.seen) {
    value.notices = ['nika moved your settings.', '<b>x</b>'];
    value.warnings = [WARNING];
  }
  return value;
};

test('(+) notices stay until OK on every page, then notices.seen is sent once', async () => {
  const told = { seen: false };
  const held = holder();
  const inner = (op, _args, real) => (op === 'notices.seen' ? held.hold(real) : real());
  const { app, calls } = await start({ answer: noticed(told, inner) });
  assert.match(notes().textContent, /nika moved your settings\./);
  assert.match(notes().textContent, /<b>x<\/b>/);
  assert.equal(part('b'), null);
  assert.equal(notes().querySelector('summary').textContent, 'Details');
  assert.match(notes().querySelector('details').textContent, new RegExp(WARNING));
  for (const hash of ['#/agents', '#/settings', '#/reports']) {
    app.router.go(hash);
    assert.ok(notes(), hash);
  }
  assert.equal(calls.includes('notices.seen'), false);
  notes().querySelector('button').click();
  await settle();
  notes().querySelector('button').click();
  assert.equal(calls.filter((call) => call === 'notices.seen').length, 1);
  assert.ok(notes(), 'the banner stays until the host answers');
  told.seen = true;
  held.waiting[0].land({});
  await settle();
  assert.equal(notes(), null);
});

test('(−) a refused notices.seen keeps the banner and says it will show again', async () => {
  const refused = (error) => (op, _args, real) => (op === 'notices.seen' ? Promise.reject(error) : real());
  const CASES = [
    [{ code: 'unavailable' }, 'nika could not mark it as read. It will show again.'],
    [{ code: 'unavailable', reason: 'not-running' }, "nika's host is not reachable. It will show again."],
    [{ code: 'unavailable', reason: 'closed' }, 'No answer yet. It is not known whether it was marked as read.'],
    [{ code: 'internal' }, 'That did not work. Try again.'],
  ];
  for (const [error, words] of CASES) {
    reset();
    await start({ answer: noticed({ seen: false }, refused(error)) });
    notes().querySelector('button').click();
    await settle();
    assert.ok(notes(), error.reason);
    assert.equal(said(), words, error.reason);
    assert.equal(notes().querySelector('button').getAttribute('aria-disabled'), null);
  }
});

/** A page with the notes up and one save of the settings held, so that the queue is busy. */
async function saving() {
  const held = holder();
  const inner = (op, _args, real) => (op === 'settings.set' ? held.hold(real) : real());
  const page = await start({ answer: noticed({ seen: false }, inner), hash: '#/settings' });
  page.app.draft.set('ui.theme', 'dark');
  pressable('Save').click();
  return { ...page, held };
}
const seen = (calls) => calls.filter((call) => call === 'notices.seen').length;

test('(+) notices.seen waits for the save that is out', async () => {
  const { calls, held } = await saving();
  notes().querySelector('button').click();
  await settle();
  assert.equal(seen(calls), 0);
  held.waiting[0].land();
  await settle();
  assert.equal(seen(calls), 1);
});

test('(−) a notices.seen asked over an older link sends nothing', async () => {
  const { calls, held, link } = await saving();
  notes().querySelector('button').click();
  link('offline', 'closed');
  link('online');
  held.waiting[0].land();
  await settle();
  assert.equal(seen(calls), 0);
});

test('(+) the focus goes to the heading when the notes banner goes', async () => {
  const told = { seen: false };
  const inner = (op, _args, real) => {
    if (op !== 'notices.seen') return real();
    told.seen = true;
    return Promise.resolve({});
  };
  await start({ answer: noticed(told, inner) });
  const button = notes().querySelector('button');
  button.focus();
  assert.equal(document.activeElement, button);
  button.click();
  await settle();
  assert.equal(notes(), null);
  assert.equal(document.activeElement, part('h1'));
});

test('(−) an unknown link state is shown as not running, never as fine', async () => {
  const { app, link } = await start();
  link('gone', 'proto');
  assert.equal(app.store.get().link.state, 'offline');
  assert.match(lostText(), /nika's host is not running/);
});

test('(+) the fake has the states of a real host', async () => {
  for (const name of ['not-nika', 'no-program', 'notices']) assert.ok(SCENARIOS.includes(name), name);
  const linkOf = async (scenario) => {
    const fake = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario });
    let seen = null;
    await fake.listen('host_event', ({ payload }) => {
      seen = payload.data;
    });
    await fake.invoke('window', { action: 'state' });
    await settle();
    return seen;
  };
  assert.equal((await linkOf('not-nika')).reason, 'not-nika');
  assert.equal((await linkOf('no-program')).reason, 'no-program');
  const fake = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario: 'notices' });
  const told = await fake.invoke('host_call', { op: 'settings.get', args: {} });
  assert.ok(told.notices.length > 0 && told.warnings.length > 0);
});
