import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { createBridge, h } from '../src/shared/index.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const OPS = JSON.parse(FIXTURES['ops.json']);
const LOAD = ['subscribe', 'snapshot.get', 'settings.get', 'models.list', 'modes.list'];
const snapshotOf = (name) => JSON.parse(FIXTURES[name]);
const groupNamed = (name) => ({ key: 'general', kind: 'general', name, sessions: [] });
const named = (name) => ({ ...snapshotOf('snapshot-empty.json'), groups: [groupNamed(name)] });

let restore;
const running = [];
before(() => {
  restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
});
after(() => restore());
beforeEach(() => {
  for (const app of running.splice(0)) app.stop();
  document.body.replaceChildren(h('div', { id: 'app' }));
  document.documentElement.removeAttribute('data-theme');
});

const themeShown = () => document.documentElement.getAttribute('data-theme');

const settle = () => new Promise((resolve) => setImmediate(resolve));
const part = (selector) => document.body.querySelector(selector);

/**
 * The page over the fake host. `answer(op, args, real)` may replace what a host op answers; `ops` records the ops,
 * `themes` the themes the shell was told, `unlistened` how often it was told to stop sending.
 */
async function start({ scenario = 'busy', hash = '', fake = null, answer = null, storage = null, shell = null } = {}) {
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario });
  const seen = { ops: [], themes: [], unlistened: 0 };
  const invoke = (command, args) => {
    if (command === 'theme') seen.themes.push(args.theme);
    if (command === 'window' && shell) return shell(() => host.invoke(command, args));
    if (command !== 'host_call') return host.invoke(command, args);
    seen.ops.push(args.op);
    const real = () => host.invoke(command, args);
    return answer ? answer(args.op, args.args, real) : real();
  };
  const listen = async (name, fn) => {
    const unlisten = await host.listen(name, fn);
    return () => {
      seen.unlistened++;
      unlisten();
    };
  };
  const win = fakeWindow(hash);
  const app = await boot({ bridge: createBridge({ invoke, listen }), doc: document, win, storage, fake });
  running.push(app);
  await settle();
  return { app, host, seen, win, state: () => app.store.get() };
}

/** An `answer` that holds back every `op` until the test releases it. */
function held(op) {
  const waiting = [];
  const answer = (name, _args, real) =>
    name === op ? new Promise((resolve) => waiting.push((value) => resolve(value ?? real()))) : real();
  return { answer, waiting };
}

test('(+) boot subscribes, then reads the snapshot and the settings', async () => {
  const { seen, state } = await start();
  assert.deepEqual(seen.ops, LOAD);
  assert.equal(state().link.state, 'online');
  assert.equal(state().snapshot.groups.length, 3);
  assert.equal(state().settings.ui.theme, 'system');
  assert.deepEqual([state().warnings, state().notices], [[], []]);
  assert.equal(state().models.length, 22);
  assert.equal(state().modes.length, 6);
  assert.equal(state().shell.version, '1.0.0');
  assert.equal(state().seq, -1);
  assert.deepEqual(state().read, new Set());
});

test('(−) boot calls nothing while the link is offline', async () => {
  for (const scenario of ['offline', 'mismatch']) {
    const { seen, state } = await start({ scenario });
    assert.deepEqual(seen.ops, [], scenario);
    assert.equal(state().link.state, scenario);
    assert.equal(state().snapshot, null);
    assert.equal(state().shell.fake, true);
  }
});

test('(+) a host that never answers does not hold up the page', async () => {
  const { state } = await start({ scenario: 'loading' });
  assert.equal(state().snapshot, null);
  assert.equal(part('h1').textContent, 'Dashboard');
});

test('(+) a link that returns loads everything again', async () => {
  const { host, seen, state } = await start({ scenario: 'offline' });
  host.scenario('busy');
  await settle();
  assert.deepEqual(seen.ops, LOAD);
  host.push({ ev: 'shell.link', data: { state: 'online', reason: null, agents: 4 } });
  await settle();
  assert.deepEqual(seen.ops, LOAD);
  assert.equal(state().link.agents, 4);
  host.scenario('empty');
  await settle();
  assert.deepEqual(seen.ops, [...LOAD, ...LOAD]);
  assert.deepEqual(state().snapshot.groups, []);
});

test('(+) an agents event replaces the snapshot', async () => {
  const { host, state } = await start();
  host.push({ ev: 'agents', seq: 5, data: named('five') });
  assert.equal(state().snapshot.groups[0].name, 'five');
  assert.equal(state().seq, 5);
});

test('(−) an older seq changes nothing', async () => {
  const { host, state } = await start();
  host.push({ ev: 'agents', seq: 5, data: named('five') });
  const kept = state();
  host.push({ ev: 'agents', seq: 4, data: named('four') });
  host.push({ ev: 'agents', seq: 5, data: named('again') });
  assert.equal(state(), kept);
});

test('(+) the seq starts again with a new link; an event while offline changes nothing', async () => {
  const { host, state } = await start();
  host.push({ ev: 'agents', seq: 50, data: named('before') });
  host.push({ ev: 'shell.link', data: { state: 'offline', reason: 'gone', agents: null } });
  host.push({ ev: 'agents', seq: 51, data: named('stray') });
  assert.equal(state().snapshot.groups[0].name, 'before');
  host.push({ ev: 'shell.link', data: { state: 'online', reason: null, agents: null } });
  await settle();
  host.push({ ev: 'agents', seq: 1, data: named('after') });
  assert.equal(state().snapshot.groups[0].name, 'after');
});

test('(−) a snapshot answer older than an agents event is dropped', async () => {
  const { answer, waiting } = held('snapshot.get');
  const { host, state } = await start({ answer });
  host.push({ ev: 'agents', seq: 9, data: named('newer') });
  waiting[0]();
  await settle();
  assert.equal(state().snapshot.groups[0].name, 'newer');
});

test('(−) an answer to a read begun before the link went away is dropped', async () => {
  for (const op of ['snapshot.get', 'settings.get', 'models.list', 'modes.list']) {
    const { answer, waiting } = held(op);
    const { host, state } = await start({ answer });
    host.push({ ev: 'shell.link', data: { state: 'offline', reason: null, agents: null } });
    const kept = state();
    waiting[0]();
    await settle();
    assert.equal(state(), kept, op);
    running.splice(0)[0].stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

test('(−) an answer of the link before does not replace the answer of this one', async () => {
  const { answer, waiting } = held('snapshot.get');
  const { host, state } = await start({ answer });
  host.scenario('busy');
  await settle();
  waiting[1](named('second'));
  await settle();
  waiting[0](named('first'));
  await settle();
  assert.equal(state().snapshot.groups[0].name, 'second');
});

test('(−) a subscribe that answers after the link went away starts no read', async () => {
  const { answer, waiting } = held('subscribe');
  const { host, seen } = await start({ answer });
  host.push({ ev: 'shell.link', data: { state: 'offline', reason: null, agents: null } });
  waiting[0]();
  await settle();
  assert.deepEqual(seen.ops, ['subscribe']);
});

test('(−) a read that is refused leaves its part empty and the others loaded', async () => {
  const answer = (op, _args, real) => (op === 'settings.get' ? Promise.reject({ code: 'internal' }) : real());
  const { state } = await start({ answer });
  assert.equal(state().settings, null);
  assert.equal(state().models.length, 22);
  assert.equal(state().snapshot.groups.length, 3);
});

test('(−) an answer of a wrong shape changes nothing', async () => {
  const good = snapshotOf('snapshot-empty.json');
  const wrong = [42, null, 'x', [], {}, { ...good, groups: {} }, { ...good, groups: [null] }];
  const group = { key: 'general', kind: 'general', name: 'x', sessions: [] };
  wrong.push({ ...good, groups: [{ ...group, sessions: undefined }] }, { ...good, more: '1' });
  wrong.push({ ...good, sessions_readable: 1 }, { ...good, groups: [{ ...group, sessions: [1] }] });
  wrong.push({ ...good, groups: [{ ...group, kind: undefined }] }, { ...good, groups: [{ ...group, kind: 1 }] });
  const sessions = [{ agent: null }, { state: 1, agent: null }, { state: 'working' }, { state: 'working', agent: 1 }];
  sessions.push({ state: 'working', agent: {} }, { state: 'working', agent: { status: 1 } });
  wrong.push(...sessions.map((session) => ({ ...good, groups: [{ ...group, sessions: [session] }] })));
  wrong.push({ settings: [], warnings: [], notices: [] }, { settings: {}, warnings: [1], notices: [] });
  wrong.push({ models: [{}] }, { modes: [1] });
  for (const value of wrong) {
    const answer = (op, _args, real) => (op === 'subscribe' ? real() : Promise.resolve(value));
    const { state } = await start({ answer });
    for (const key of ['snapshot', 'settings', 'warnings', 'notices', 'models', 'modes']) {
      assert.equal(state()[key], null, `${key}: ${JSON.stringify(value)}`);
    }
    running.splice(0)[0].stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

test('(−) an event of a wrong shape, or of a name the page does not know, changes nothing', async () => {
  // Not the dashboard: an unknown address would take the page there.
  const { host, seen, state, win } = await start({ hash: '#/settings' });
  const kept = state();
  const events = [
    ['agents', { groups: 'x' }],
    ['agents', {}],
    ['shell.link', { state: 'gone', reason: null, agents: null }],
    ['shell.link', { state: 'offline', reason: 3, agents: null }],
    ['shell.link', { state: 'offline', reason: null, agents: -1 }],
    ['shell.link', {}],
    ['shell.go', {}],
    ['shell.go', { href: 'https://example.test/' }],
    ['shell.go', { href: '#/nope' }],
    ['constructor', {}],
    ['toString', {}],
  ];
  for (const [ev, data] of events) host.push({ ev, seq: 100, data });
  await settle();
  assert.deepEqual(state(), { ...kept, behind: 'missed' }); // only: the data may be old
  assert.equal(win.location.hash, '#/settings');
  assert.equal(state().route.page, 'settings');
  assert.deepEqual(seen.ops, LOAD);
});

test('(−) a window state of a wrong shape is not kept', async () => {
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS });
  const odd = () => Promise.resolve({ version: 1 });
  const invoke = (command, args) => (command === 'window' ? odd() : host.invoke(command, args));
  const bridge = createBridge({ invoke, listen: host.listen });
  const app = await boot({ bridge, doc: document, win: fakeWindow(), storage: null });
  running.push(app);
  await settle();
  assert.equal(app.store.get().shell, null);
});

test('(+) the shell can send the page to a route', async () => {
  const { host, state, win } = await start();
  host.push({ ev: 'shell.go', data: { href: '#/settings/terminal' } });
  assert.equal(win.location.hash, '#/settings/terminal');
  assert.deepEqual(state().route, { page: 'settings', id: 'terminal', known: true });
});

test('(+) the frame has its parts and a link to each route', async () => {
  await start();
  const tags = part('[id="app"]').childNodes.map((node) => node.tag);
  assert.deepEqual(tags, ['button', 'div', 'header', 'main', 'div']);
  assert.equal(part('main').getAttribute('tabindex'), '-1');
  const links = part('nav').querySelectorAll('a');
  assert.equal(links.length, 8);
  assert.equal(links[0].getAttribute('href'), '#/dashboard');
  assert.equal(part('[id="say"]').getAttribute('aria-live'), 'polite');
  assert.equal(document.body.querySelectorAll('[aria-live]').length, 1);
});

test('(+) the skip link focuses main and leaves the address alone', async () => {
  const { win } = await start({ hash: '#/agents' });
  const skip = part('button');
  assert.equal(skip.textContent, 'Skip to content');
  skip.click();
  assert.equal(focus.el, part('main'));
  assert.equal(win.location.hash, '#/agents');
  assert.deepEqual(win.replaced, []);
});

test('(+) a route change names the page and focuses its heading', async () => {
  const { app, win } = await start();
  focus.el = null;
  assert.equal(document.title, 'Dashboard · nika');
  part('main').scrollTop = 40;
  win.open('#/notifications');
  assert.equal(document.title, 'Notifications · nika');
  assert.equal(part('h1').textContent, 'Notifications');
  assert.equal(focus.el, part('h1'));
  assert.equal(part('h1').getAttribute('tabindex'), '-1');
  assert.equal(part('main').scrollTop, 0);
  assert.deepEqual(win.scrolled, [[0, 0]]);
  assert.equal(app.store.get().route.page, 'notifications');
  const current = part('nav').querySelectorAll('[aria-current="page"]');
  assert.deepEqual(
    current.map((link) => link.textContent),
    ['Notifications'],
  );
});

test('(+) the first page takes no focus', async () => {
  focus.el = null;
  await start({ hash: '#/reports' });
  assert.equal(focus.el, null);
});

test('(+) the fake says so on screen and in the title', async () => {
  const controls = h('label', { text: 'Scenario' });
  await start({ fake: { label: 'Fake data', controls } });
  const ribbon = part('.ribbon');
  assert.equal(ribbon.childNodes[0].textContent, 'Fake data');
  assert.equal(ribbon.childNodes[1], controls);
  assert.equal(document.title, 'Dashboard · nika (fake data)');
});

test('(−) without a fake there is no ribbon and no suffix', async () => {
  await start();
  assert.equal(part('.ribbon'), null);
  assert.equal(document.title, 'Dashboard · nika');
});

/** A settings answer whose theme is `theme`. */
const settingsOf = (theme) => ({
  settings: { ...snapshotOf('settings.json').settings, ui: { theme } },
  warnings: [],
  notices: [],
});

test('(−) a store of the browser that throws is no error', async () => {
  const calls = [];
  const refuse = (key) => {
    calls.push(key);
    throw new Error('storage');
  };
  const answer = (op, _args, real) => (op === 'settings.get' ? Promise.resolve(settingsOf('dark')) : real());
  const { state, seen } = await start({ storage: { getItem: refuse, setItem: refuse }, answer });
  // One read before the first render and one write for the setting, both refused.
  assert.deepEqual(calls, ['nika.theme', 'nika.theme']);
  assert.equal(state().snapshot.groups.length, 3);
  assert.equal(themeShown(), 'dark');
  assert.deepEqual(seen.themes, ['dark']);
});

test('(+) boot applies the stored theme first and the saved one when settings arrive', async () => {
  const kept = new Map([['nika.theme', 'light']]);
  const storage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value) };
  const atFirstRender = [];
  const { getElementById } = document;
  document.getElementById = (id) => {
    atFirstRender.push(themeShown());
    return getElementById(id);
  };
  const { answer, waiting } = held('settings.get');
  let page;
  try {
    page = await start({ storage, answer });
  } finally {
    document.getElementById = getElementById;
  }
  const { app, seen } = page;
  assert.deepEqual(atFirstRender, ['light']);
  assert.deepEqual(seen.themes, []);
  waiting[0](settingsOf('dark'));
  await settle();
  assert.equal(themeShown(), 'dark');
  assert.equal(kept.get('nika.theme'), 'dark');
  assert.deepEqual(seen.themes, ['dark']);
  app.store.set({ settings: settingsOf('system').settings });
  assert.equal(themeShown(), null);
  app.theme.set('light');
  assert.equal(themeShown(), 'light');
  assert.deepEqual(seen.themes, ['dark', 'system', 'light']);
});

test('(−) settings without a theme, or with an unknown one, change nothing', async () => {
  for (const settings of [{}, { ui: null }, { ui: {} }, { ui: { theme: 'blue' } }]) {
    const answer = (op, _args, real) =>
      op === 'settings.get' ? Promise.resolve({ settings, warnings: [], notices: [] }) : real();
    const { state, seen } = await start({ answer });
    assert.deepEqual(state().settings, settings);
    assert.equal(themeShown(), null);
    assert.deepEqual(seen.themes, []);
    running.splice(0)[0].stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

test('(−) after stop neither settings nor a page change the theme', async () => {
  const { app, seen } = await start();
  const told = [...seen.themes];
  app.stop();
  app.store.set({ settings: settingsOf('dark').settings });
  app.theme.set('light');
  assert.equal(themeShown(), null);
  assert.deepEqual(seen.themes, told);
});

test('(−) after stop nothing changes', async () => {
  const { answer, waiting } = held('snapshot.get');
  const { app, host, seen, state, win } = await start({ answer });
  let calls = 0;
  app.store.subscribe(() => calls++);
  const kept = state();
  app.stop();
  app.stop();
  assert.equal(seen.unlistened, 1);
  assert.equal(win.count('hashchange'), 0);
  waiting[0]();
  host.push({ ev: 'agents', seq: 7, data: named('late') });
  host.scenario('empty');
  win.open('#/agents');
  app.router.go('#/reports');
  app.clock.subscribe(() => calls++);
  try {
    await settle();
    assert.equal(win.location.hash, '#/agents');
    assert.equal(state(), kept);
    assert.equal(calls, 0);
    assert.equal(part('h1').textContent, 'Dashboard');
    assert.deepEqual(seen.ops, LOAD);
  } finally {
    // A clock that stop left running must not hold the run open.
    app.clock.stop();
  }
});

test('(−) after stop a late window state changes nothing', async () => {
  const waiting = [];
  const shell = (real) => new Promise((resolve) => waiting.push(() => resolve(real())));
  const { app, state } = await start({ shell });
  app.stop();
  assert.equal(waiting.length, 1);
  waiting[0]();
  await settle();
  assert.equal(state().shell, null);
});

test("(−) after stop the clock's timer is ended", async () => {
  const { setInterval, clearInterval } = globalThis;
  const live = new Set();
  globalThis.setInterval = (fn, ms) => {
    const timer = setInterval(fn, ms);
    live.add(timer);
    return timer;
  };
  globalThis.clearInterval = (timer) => {
    live.delete(timer);
    clearInterval(timer);
  };
  try {
    const { app } = await start();
    app.clock.subscribe(() => {});
    assert.equal(live.size, 1);
    app.stop();
    assert.equal(live.size, 0);
  } finally {
    // A timer that stop left behind must not hold the run open.
    for (const timer of live) clearInterval(timer);
    Object.assign(globalThis, { setInterval, clearInterval });
  }
});
