// Which state the frame draws over which page, when it redraws, and what its actions send.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { frameState } from '../src/entities/host/index.js';
import { createBridge, createStore, h } from '../src/shared/index.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const OPS = JSON.parse(FIXTURES['ops.json']);
const BUSY = JSON.parse(FIXTURES['snapshot-busy.json']);
const EMPTY = JSON.parse(FIXTURES['snapshot-empty.json']);
const UNREADABLE = { ...BUSY, sessions_readable: false };
const FAILED = 'That did not work. Try again.';

let restore;
const running = [];
before(() => {
  restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
  Object.defineProperty(document, 'activeElement', { get: () => focus.el, configurable: true });
});
after(() => restore());
beforeEach(() => {
  for (const app of running.splice(0)) app.stop();
  focus.el = null;
  document.body.replaceChildren(h('div', { id: 'app' }));
});

const settle = () => new Promise((resolve) => setImmediate(resolve));
const part = (selector) => document.body.querySelector(selector);
const heading = () => part('main').querySelector('h2')?.textContent ?? null;
const button = () => part('main').querySelector('button');
const said = () => part('[id="say"]').textContent;

/**
 * The page over the fake host. `snapshot` replaces what `snapshot.get` answers, `answer(op, real)` any host op;
 * `sent` records every command, `shell` answers the window commands in the host's place.
 */
async function start({ scenario = 'busy', hash = '', snapshot = null, answer = null, shell = null } = {}) {
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario });
  const sent = [];
  const invoke = (command, args) => {
    sent.push(command === 'host_call' ? args.op : command === 'window' ? args.action : command);
    if (command === 'window' && shell) return shell(args.action, () => host.invoke(command, args));
    const real = () => host.invoke(command, args);
    if (command !== 'host_call') return real();
    if (args.op === 'snapshot.get' && snapshot) return Promise.resolve(snapshot);
    return answer ? answer(args.op, real) : real();
  };
  const win = fakeWindow(hash);
  const app = await boot({ bridge: createBridge({ invoke, listen: host.listen }), doc: document, win });
  running.push(app);
  await settle();
  const link = (state, agents = null) => host.push({ ev: 'shell.link', data: { state, reason: null, agents } });
  return { app, host, sent, win, link };
}

test('(+) frameState for each scenario of the fake', async () => {
  const cases = [
    ['busy', 'ready'],
    ['many', 'ready'],
    ['empty', 'first-run'],
    ['offline', 'offline'],
    ['mismatch', 'mismatch'],
    ['loading', 'loading'],
  ];
  for (const [scenario, state] of cases) {
    const { app } = await start({ scenario });
    assert.equal(frameState(app.store), state, scenario);
    running.splice(0)[0].stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

test('(+) a connecting link is judged by the snapshot it left', () => {
  const link = { state: 'connecting', reason: null, agents: null };
  assert.equal(frameState(createStore({ link, snapshot: BUSY })), 'ready');
  assert.equal(frameState(createStore({ link, snapshot: null })), 'loading');
});

test('(−) a group of an unknown kind is no project', () => {
  const link = { state: 'online', reason: null, agents: null };
  const snapshot = { ...BUSY, groups: [{ ...BUSY.groups[0], kind: 'planet' }] };
  assert.equal(frameState(createStore({ link, snapshot })), 'first-run');
});

test('(−) an unreadable sessions folder is an error, not empty', async () => {
  for (const snapshot of [UNREADABLE, { ...EMPTY, sessions_readable: false }]) {
    const { app } = await start({ snapshot });
    assert.equal(frameState(app.store), 'unreadable');
    assert.equal(heading(), "Claude's session folder cannot be read");
    assert.equal(part('h1').textContent, 'Dashboard');
    running.splice(0)[0].stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

test('(+) the states of the sessions are drawn on the pages that show sessions alone', async () => {
  for (const [hash, shown] of [
    ['#/dashboard', 'Add your first project'],
    ['#/projects', 'Add your first project'],
    ['#/agents', 'Add your first project'],
    ['#/reports', 'Nothing here yet'],
    ['#/settings', 'General'],
  ]) {
    await start({ scenario: 'empty', hash });
    assert.equal(heading(), shown, hash);
    running.splice(0)[0].stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

test('(+) loading: everywhere while connecting, on the session pages once online', async () => {
  await start({ hash: '#/settings', shell: () => new Promise(() => {}) });
  assert.equal(heading(), 'Loading');
  running.splice(0)[0].stop();
  document.body.replaceChildren(h('div', { id: 'app' }));
  const { win } = await start({ scenario: 'loading', hash: '#/settings' });
  assert.equal(heading(), 'Loading');
  win.open('#/agents');
  assert.equal(heading(), 'Loading');
});

test('(−) without a snapshot a lost link is one state, no banner, and is said', async () => {
  for (const [scenario, title] of [
    ['offline', "nika's host is not running"],
    ['mismatch', 'nika was updated'],
  ]) {
    await start({ scenario, hash: '#/settings' });
    assert.equal(part('.banner'), null, scenario);
    assert.equal(heading(), title);
    assert.equal(part('main').querySelectorAll('button').length, 1);
    assert.equal(said(), title);
    running.splice(0)[0].stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

test('(+) old data stays under the offline banner', async () => {
  const { app, link } = await start({ hash: '#/reports' });
  link('offline');
  const banner = part('main').children[0];
  assert.equal(banner.matches('.banner.banner-warn'), true);
  assert.equal(banner.getAttribute('role'), 'status');
  assert.equal(
    banner.querySelector('p').textContent,
    "nika's host is not running. Your agents run inside the host. Start it to see them.",
  );
  assert.equal(banner.querySelector('.btn-label').textContent, "Start nika's host");
  assert.deepEqual(
    part('main').children.map((node) => node.tag),
    ['div', 'h1', 'section'],
  );
  assert.equal(heading(), 'Nothing here yet');
  assert.equal(said(), "nika's host is not running");
  assert.equal(app.store.get().snapshot.groups.length, 3);
});

test('(+) a link lost over old data is said, and unsaid when the link is back', async () => {
  const { link } = await start();
  for (const [state, title] of [
    ['offline', "nika's host is not running"],
    ['mismatch', 'nika was updated'],
  ]) {
    link(state, 1);
    assert.ok(part('.banner'), state);
    assert.equal(said(), title);
    link('online');
    await settle();
    assert.equal(said(), '', state);
  }
});

test('(+) the mismatch banner follows the number of agents', async () => {
  const { link } = await start();
  link('mismatch', 3);
  assert.match(part('.banner').textContent, /This ends 3 agents\./);
  link('mismatch', 1);
  assert.match(part('.banner').textContent, /This ends 1 agent\./);
  link('online');
  await settle();
  assert.equal(part('.banner'), null);
});

test('(+) the frame redraws only when what it shows changes', async () => {
  const { host } = await start();
  const drawn = part('h1');
  host.push({ ev: 'agents', seq: 7, data: BUSY });
  assert.equal(part('h1'), drawn);
  host.push({ ev: 'agents', seq: 8, data: EMPTY });
  assert.notEqual(part('h1'), drawn);
  assert.equal(heading(), 'Add your first project');
});

test('(−) a redraw takes no focus, but gives a replaced one to the heading', async () => {
  const { link } = await start();
  link('offline');
  assert.equal(focus.el, null);
  const nav = part('nav').querySelector('a');
  nav.focus();
  link('online');
  await settle();
  assert.equal(focus.el, nav);
  part('h1').focus();
  link('offline');
  assert.equal(focus.el, part('h1'));
  button().focus();
  link('online');
  await settle();
  assert.equal(focus.el, part('h1'));
});

test('(+) Start sends a ping and a refusal is said', async () => {
  const { sent } = await start({ scenario: 'offline' });
  button().click();
  await settle();
  assert.deepEqual(
    sent.filter((what) => what === 'ping'),
    ['ping'],
  );
  // Behind the title of the lost link, which stays.
  assert.equal(said(), `nika's host is not running${FAILED}`);
  assert.equal(button().getAttribute('aria-disabled'), null);
});

test("(+) the banner's button sends the same action and a refusal is said", async () => {
  const { sent, host } = await start();
  // The fake host itself goes, so it refuses the ping.
  host.scenario('offline');
  part('.banner').querySelector('button').click();
  await settle();
  assert.deepEqual(
    sent.filter((what) => what === 'ping'),
    ['ping'],
  );
  assert.equal(said(), `nika's host is not running${FAILED}`);
});

test('(+) Restart asks the shell; a refusal is said', async () => {
  const { sent } = await start({ scenario: 'mismatch' });
  button().click();
  await settle();
  assert.ok(sent.includes('restart-host'));
  assert.equal(said(), `nika was updated${FAILED}`);
});

test('(+) Add a project opens the folder picker', async () => {
  const { sent } = await start({ scenario: 'empty' });
  button().click();
  await settle();
  assert.ok(sent.includes('pick_folder'));
  assert.equal(said(), '');
});

test('(+) Try again reads the snapshot and stores it', async () => {
  let answered = UNREADABLE;
  const answer = (op, real) => (op === 'snapshot.get' ? Promise.resolve(answered) : real());
  const { app, sent } = await start({ answer });
  sent.length = 0;
  answered = BUSY;
  button().click();
  await settle();
  assert.deepEqual(sent, ['snapshot.get']);
  assert.equal(frameState(app.store), 'ready');
  assert.equal(heading(), 'Nothing here yet');
});

test('(−) Try again with a refused or misshapen answer keeps the state', async () => {
  let next = () => Promise.resolve(UNREADABLE);
  const answer = (op, real) => (op === 'snapshot.get' ? next() : real());
  const { app } = await start({ answer });
  const kept = app.store.get().snapshot;
  next = () => Promise.resolve({ groups: 'x' });
  button().click();
  await settle();
  assert.equal(app.store.get().snapshot, kept);
  next = () => Promise.reject({ code: 'internal' });
  button().click();
  await settle();
  assert.equal(said(), `Live updates are not arriving${FAILED}`);
  assert.equal(app.store.get().snapshot, kept);
});

test('(−) an answer to Try again that is older than the link changes nothing', async () => {
  const waiting = [];
  let next = () => Promise.resolve(UNREADABLE);
  const answer = (op, real) => (op === 'snapshot.get' ? next() : real());
  const { app, link } = await start({ answer });
  next = () => new Promise((resolve) => waiting.push(resolve));
  button().click();
  await settle();
  link('offline');
  const kept = app.store.get().snapshot;
  waiting[0](BUSY);
  await settle();
  assert.equal(app.store.get().snapshot, kept);
});
