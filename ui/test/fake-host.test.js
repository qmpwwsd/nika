// The fake host and its fixtures. The fixtures are held to the shapes of the kernel and the host, field by field, so
// that the page is never drawn from data the host could not send.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { render } from '../dev/build-fixtures.js';
import { createFakeHost, SCENARIOS } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { filesOf } from './scan.js';

const DEV = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'dev');
const OPS = JSON.parse(FIXTURES['ops.json']);
/** The time the fixtures are written at. */
const BASE = 1_700_000_000_000;

const fixture = (name) => JSON.parse(FIXTURES[name]);
const host = (options = {}) => createFakeHost({ fixtures: FIXTURES, ops: OPS, now: () => BASE, ...options });
const call = (fake, op, args = {}) => fake.invoke('host_call', { op, args });

async function listening(fake) {
  const seen = [];
  await fake.listen('host_event', (message) => seen.push(message.payload));
  return seen;
}

/** The ops the page can call: the kernel's, events left out, and those of the host's own wire. */
const callable = () => Object.entries({ ...OPS.kernel, ...OPS.host_wire }).filter(([, entry]) => !entry.event);

test('(+) every op of ops.json answers from its fixture', async () => {
  const fake = host();
  for (const [op, entry] of callable()) {
    // `settings.set` needs a patch; an empty one changes nothing.
    const args = op === 'settings.set' ? { patch: {} } : {};
    if (entry.fixture) assert.deepEqual(await call(fake, op, args), fixture(entry.fixture), op);
  }
  assert.deepEqual(await call(fake, 'ping'), {});
  assert.deepEqual(await call(fake, 'subscribe', { topics: ['agents'] }), { topics: ['agents'] });
});

test('(+) after notices.seen the settings tell no notice and no warning', async () => {
  const notices = { ...fixture('settings.json'), notices: ['a notice'], warnings: ['a warning'] };
  const fake = createFakeHost({ fixtures: { ...FIXTURES, 'settings.json': JSON.stringify(notices) }, ops: OPS });
  assert.deepEqual((await call(fake, 'settings.get')).notices, ['a notice']);

  assert.deepEqual(await call(fake, 'notices.seen', {}), {});

  for (const answer of [await call(fake, 'settings.get'), await call(fake, 'settings.set', { patch: {} })]) {
    assert.deepEqual([answer.notices, answer.warnings], [[], []]);
  }
});

test('(−) an op in no list is unsupported', async () => {
  const fake = host();
  const unknown = ['nope', 'agents', 'constructor', '__proto__', 'toString', ...OPS.spec_only];
  for (const op of unknown) await assert.rejects(call(fake, op), { code: 'unsupported' }, op);
  await assert.rejects(fake.invoke('shell_run', {}), { code: 'unsupported' });
  await assert.rejects(fake.invoke('window', { action: 'quit-now' }), { code: 'invalid' });
});

test('(+) the lists of ops.json are the ones of the plan', () => {
  assert.deepEqual(Object.keys(OPS), ['kernel', 'host_wire', 'spec_only']);
  const typed = Object.entries(OPS.kernel).map(([op, entry]) => [op, entry.type]);
  assert.deepEqual(typed, [
    ['hello', 'HelloReply'],
    ['status', 'StatusData'],
    ['snapshot.get', 'Snapshot'],
    ['agents', 'Snapshot'],
  ]);
  const wire = [
    'settings.get',
    'settings.set',
    'notices.seen',
    'models.list',
    'modes.list',
    'kinds.list',
    'subscribe',
    'ping',
  ];
  assert.deepEqual(Object.keys(OPS.host_wire), wire);
  assert.deepEqual(OPS.spec_only, ['doctor', 'session.new', 'session.resume']);
});

test('(−) the three op lists share no name', () => {
  const names = [...Object.keys(OPS.kernel), ...Object.keys(OPS.host_wire), ...OPS.spec_only];
  assert.equal(new Set(names).size, names.length);
});

test('(+) a float field is written as the host writes it, with a decimal point', () => {
  for (const name of ['snapshot-busy.json', 'snapshot-many.json']) {
    const values = [...FIXTURES[name].matchAll(/"pct": ([^,\n]+)/g)].map((match) => match[1]);
    assert.ok(values.length > 0, name);
    assert.deepEqual(
      values.filter((value) => !/^\d+\.\d+$/.test(value)),
      [],
      name,
    );
  }
});

test('(+) fixtures.gen.js is what build-fixtures.js writes', () => {
  const written = render();
  assert.deepEqual(Object.keys(written), [
    'fixtures/snapshot-busy.json',
    'fixtures/snapshot-many.json',
    'fixtures.gen.js',
  ]);
  for (const [file, text] of Object.entries(written)) {
    assert.equal(fs.readFileSync(path.join(DEV, file), 'utf8'), text, `run: node ui/dev/build-fixtures.js (${file})`);
  }
  const files = fs.readdirSync(path.join(DEV, 'fixtures')).sort();
  assert.deepEqual(Object.keys(FIXTURES).sort(), [...files, 'ops.json'].sort());
});

test('(+) push delivers events in order with a growing seq', async () => {
  const fake = host();
  const seen = await listening(fake);
  fake.push({ ev: 'agents', data: { n: 1 } });
  fake.push({ ev: 'shell.go', data: { href: '#/agents' } });
  assert.deepEqual(seen, [
    { ev: 'agents', seq: 1, data: { n: 1 } },
    { ev: 'shell.go', seq: 2, data: { href: '#/agents' } },
  ]);
});

test('(−) an unlistened handler and another event name hear nothing', async () => {
  const fake = host();
  let calls = 0;
  const unlisten = await fake.listen('host_event', () => calls++);
  await fake.listen('other', () => calls++);
  unlisten();
  fake.push({ ev: 'agents', data: {} });
  assert.equal(calls, 0);
});

/** The link the fake tells after `window('state')`. */
async function linkOf(scenario) {
  const fake = host({ scenario });
  const seen = await listening(fake);
  const state = await fake.invoke('window', { action: 'state' });
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(Object.keys(state), [
    'version',
    'fake',
    'login_item',
    'login_error',
    'zoom',
    'config_dir',
    'state_dir',
  ]);
  assert.equal(state.fake, true);
  assert.equal(seen.length, 1);
  assert.equal(seen[0].ev, 'shell.link');
  return seen[0].data;
}

test('(+) each scenario tells its link', async () => {
  const states = ['offline', 'not-nika', 'no-program', 'mismatch', 'notices'];
  assert.deepEqual(SCENARIOS, ['busy', 'empty', 'many', ...states, 'loading']);
  const online = { state: 'online', reason: null, agents: null };
  for (const name of ['busy', 'empty', 'many', 'loading']) assert.deepEqual(await linkOf(name), online, name);
  assert.deepEqual(await linkOf('offline'), { state: 'offline', reason: 'not-running', agents: null });
  assert.deepEqual(await linkOf('mismatch'), { state: 'mismatch', reason: 'proto', agents: 3 });
  assert.deepEqual(await linkOf('<nonsense>'), online);
});
test('(+) empty and many answer their own snapshot; offline and mismatch refuse; loading never answers', async () => {
  assert.deepEqual(await call(host({ scenario: 'empty' }), 'snapshot.get'), fixture('snapshot-empty.json'));
  assert.deepEqual(await call(host({ scenario: 'many' }), 'snapshot.get'), fixture('snapshot-many.json'));
  for (const scenario of ['offline', 'mismatch']) {
    await assert.rejects(call(host({ scenario }), 'snapshot.get'), { code: 'unavailable' });
  }
  const slow = call(host({ scenario: 'loading' }), 'snapshot.get');
  const first = await Promise.race([slow, new Promise((resolve) => setImmediate(resolve, 'still waiting'))]);
  assert.equal(first, 'still waiting');
});

test('(+) switching the scenario goes through connecting, and an unknown name changes nothing', async () => {
  const fake = host();
  const seen = await listening(fake);
  fake.scenario('empty');
  fake.scenario('nope');
  assert.deepEqual(
    seen.map((event) => event.data.state),
    ['connecting', 'online'],
  );
  assert.deepEqual(await call(fake, 'snapshot.get'), fixture('snapshot-empty.json'));
});

test('(+) the times of the fixtures move with the clock', async () => {
  const later = await call(host({ now: () => BASE + 5000 }), 'snapshot.get');
  const then = fixture('snapshot-busy.json').groups[0].sessions[0];
  const now = later.groups[0].sessions[0];
  assert.equal(now.started_at, then.started_at + 5000);
  assert.equal(now.last_turn.at, then.last_turn.at + 5000);
  assert.equal(now.agent.since, then.agent.since + 5000);
});

test("(+) the app's own keys are the host's: the same settings with awaits and without", async () => {
  assert.deepEqual(fixture('settings-awaits.json'), {});
  for (const op of ['settings.get', 'settings.set']) {
    const plain = await call(host(), op, { patch: {} });
    const { ui, host: restart, notifications } = plain.settings;
    assert.deepEqual([ui.pageWidth, ui.density, ui.sessionView], ['compact', 'comfortable', 'split']);
    assert.deepEqual(restart, { afterRestart: 'ask' });
    assert.deepEqual(notifications, { needsYou: true, workflowFailed: true });
    assert.deepEqual(await call(host({ awaits: true }), op, { patch: {} }), plain);
  }
});

test('(+) settings.set lays its patch one level deep over the settings and remembers it', async () => {
  const fake = host({ awaits: true });
  const set = await call(fake, 'settings.set', { patch: { ui: { sidebar: 'rail' } } });
  const read = await call(fake, 'settings.get');
  for (const { settings } of [set, read]) {
    assert.equal(settings.ui.sidebar, 'rail');
    assert.equal(settings.ui.theme, 'system');
    assert.equal(settings.ui.pageWidth, 'compact');
  }
  await call(fake, 'settings.set', { patch: { ui: { pageWidth: 'full' }, permissionMode: 'plan' } });
  const { settings } = await call(fake, 'settings.get');
  assert.deepEqual([settings.ui.sidebar, settings.ui.pageWidth, settings.permissionMode], ['rail', 'full', 'plan']);
});

test('(−) a settings.set without a patch, or while offline, remembers nothing', async () => {
  const fake = host();
  // As the host: no patch, or one that is no object, is refused with no detail.
  for (const args of [{}, { patch: null }, { patch: 'rail' }, { patch: [] }]) {
    await assert.rejects(call(fake, 'settings.set', args), { code: 'invalid' }, JSON.stringify(args));
  }
  const down = host({ scenario: 'offline' });
  await assert.rejects(call(down, 'settings.set', { patch: { ui: { sidebar: 'rail' } } }), { code: 'unavailable' });
  down.scenario('busy');
  for (const one of [fake, down]) assert.equal((await call(one, 'settings.get')).settings.ui.sidebar, 'full');
});

/** Refused with `detail`, and the settings stay as they were, the good keys of the patch too. */
async function refused(fake, patch, detail) {
  const before = await call(fake, 'settings.get');
  await assert.rejects(call(fake, 'settings.set', { patch }), { code: 'invalid', detail }, JSON.stringify(patch));
  assert.deepEqual(await call(fake, 'settings.get'), before);
}

test('(−) limits.maxAgents outside 1 to 8 is refused in the words of the host', async () => {
  const detail = { field: 'limits.maxAgents', why: 'must be an integer from 1 to 8' };
  const fake = host();
  for (const maxAgents of [0, 9, 1.5, -1, '3', null]) {
    await refused(fake, { ui: { sidebar: 'rail' }, limits: { maxAgents } }, detail);
  }
  for (const maxAgents of [1, 8]) {
    const { settings } = await call(fake, 'settings.set', { patch: { limits: { maxAgents } } });
    assert.equal(settings.limits.maxAgents, maxAgents);
  }
});

test('(−) a patch with an unknown group or key is refused', async () => {
  const top = { field: 'patch', why: 'unknown or read-only key' };
  const fake = host();
  for (const patch of [{ nope: 1 }, { defaults: {} }, JSON.parse('{"__proto__": {"a": 1}}')]) {
    await refused(fake, { ui: { sidebar: 'rail' }, ...patch }, top);
  }
  await refused(fake, JSON.parse('{"__proto__": {"a": 1}}'), top);
  await refused(fake, { ui: { nope: 1 } }, { field: 'ui', why: 'unknown key' });
  await refused(fake, { limits: { constructor: 1 } }, { field: 'limits', why: 'unknown key' });
  await refused(fake, { ui: 'rail' }, { field: 'ui', why: 'must be an object' });
});

test("(−) a wrong value of the app's own keys is refused in the words of the host", async () => {
  const fake = host();
  const toggle = 'must be true or false';
  for (const [group, key, value, why] of [
    ['ui', 'pageWidth', 'wide', 'must be full or compact'],
    ['ui', 'density', 'dense', 'must be comfortable or compact'],
    ['ui', 'sessionView', 'tabs', 'must be chat, split or terminal'],
    ['host', 'afterRestart', 'maybe', 'must be ask, resume or nothing'],
    ['notifications', 'needsYou', 'off', toggle],
    ['notifications', 'workflowFailed', 0, toggle],
  ]) {
    await refused(fake, { [group]: { [key]: value } }, { field: `${group}.${key}`, why });
  }
  const patch = { host: { afterRestart: 'resume' }, notifications: { needsYou: false } };
  const { settings } = await call(fake, 'settings.set', { patch });
  assert.deepEqual([settings.host.afterRestart, settings.notifications.needsYou], ['resume', false]);
});

test('(+) a test can have the next save refused, once', async () => {
  const fake = host();
  const error = { code: 'io', reason: 'disk' };
  fake.refuseNextSave(error);
  await call(fake, 'settings.get');
  const patch = { ui: { sidebar: 'rail' } };
  await assert.rejects(call(fake, 'settings.set', { patch }), error);
  assert.equal((await call(fake, 'settings.get')).settings.ui.sidebar, 'full');
  assert.equal((await call(fake, 'settings.set', { patch })).settings.ui.sidebar, 'rail');
});

// The shapes of nika-kernel (view.rs, proto.rs, ids.rs) and of the host's answers, as serde writes them.
const keys = (value, names, what) => assert.deepEqual(Object.keys(value), names.split(' '), what);
const oneOf = (value, words, what) => assert.ok(words.split(' ').includes(value), `${what}: ${value}`);
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const uint = (value, what) => assert.ok(Number.isSafeInteger(value) && value >= 0, `${what}: ${value}`);
const text = (value, what) => assert.equal(typeof value, 'string', what);
const textOrNull = (value, what) => assert.ok(value === null || typeof value === 'string', what);
const uintOrNull = (value, what) => value === null || uint(value, what);

function checkAgent(agent) {
  keys(agent, 'id project name model status reason since', 'AgentRow');
  assert.match(agent.id, /^[0-9a-f]{16}$/);
  assert.match(agent.project, /^[a-z0-9]{16}$/);
  assert.match(agent.name, /^[a-z0-9][a-z0-9-]{0,39}$/);
  assert.match(agent.model, /^claude-[a-z0-9-]{3,60}$/);
  oneOf(agent.status, 'working waiting ended failed', 'AgentStatus');
  text(agent.reason, 'reason');
  uint(agent.since, 'since');
}

const SESSION_ROW =
  'session agent state attention unverified name title model context cwd worktree branch version started_at ' +
  'last_activity last_prompt last_turn bridge_url report subagents subagents_more terminals';

function checkRow(row) {
  keys(row, SESSION_ROW, 'SessionRow');
  assert.match(row.session, UUID);
  if (row.agent) checkAgent(row.agent);
  oneOf(row.state, 'working waiting attention ended unseen', 'RowState');
  assert.equal(typeof row.unverified, 'boolean');
  text(row.name, 'name');
  const texts = 'attention title cwd worktree branch version last_prompt bridge_url';
  for (const k of texts.split(' ')) textOrNull(row[k], k);
  if (row.model) keys(row.model, 'id label', 'ModelView');
  if (row.context) {
    keys(row.context, 'tokens window pct compact_at compaction', 'ContextView');
    uint(row.context.tokens, 'tokens');
    uintOrNull(row.context.window, 'window');
    uintOrNull(row.context.compact_at, 'compact_at');
    assert.equal(typeof row.context.pct, 'number');
    oneOf(row.context.compaction, 'off on none', 'CompactionState');
  }
  uintOrNull(row.started_at, 'started_at');
  uintOrNull(row.last_activity, 'last_activity');
  if (row.last_turn) {
    keys(row.last_turn, 'by at', 'TurnView');
    oneOf(row.last_turn.by, 'user assistant', 'Speaker');
    uint(row.last_turn.at, 'at');
  }
  assert.equal(row.report, null);
  assert.deepEqual(row.subagents, []);
  uint(row.subagents_more, 'subagents_more');
  uint(row.terminals, 'terminals');
}

function checkSnapshot(snapshot) {
  keys(snapshot, 'groups hidden skipped more sessions_readable transcripts_readable', 'Snapshot');
  for (const group of snapshot.groups) {
    keys(group, 'key kind name dir hidden sessions', 'Group');
    assert.match(group.key, /^(?:[a-z0-9]{16}|general)$/);
    oneOf(group.kind, 'project folder general', 'GroupKind');
    text(group.name, 'name');
    textOrNull(group.dir, 'dir');
    uint(group.hidden, 'hidden');
    for (const row of group.sessions) checkRow(row);
  }
  for (const k of ['hidden', 'skipped', 'more']) uint(snapshot[k], k);
  assert.equal(typeof snapshot.sessions_readable, 'boolean');
  assert.equal(typeof snapshot.transcripts_readable, 'boolean');
}

test('(+) the snapshot fixtures have the shape of Snapshot, with no session twice', () => {
  for (const name of ['snapshot-busy.json', 'snapshot-empty.json', 'snapshot-many.json']) {
    const snapshot = fixture(name);
    checkSnapshot(snapshot);
    const ids = snapshot.groups.flatMap((group) => group.sessions.map((row) => row.session));
    assert.equal(new Set(ids).size, ids.length, name);
  }
});

test('(+) hello.json is a HelloReply and status.json a StatusData', () => {
  const hello = fixture('hello.json');
  keys(hello, 'proto host caller', 'HelloReply');
  assert.deepEqual(hello.proto, [1, 0]);
  keys(hello.host, 'version pid', 'HostInfo');
  keys(hello.caller, 'kind', 'CallerView');
  oneOf(hello.caller.kind, 'user orchestrator sub-orchestrator agent outside-agent', 'CallerKind');
  const status = fixture('status.json');
  keys(status, 'agents', 'StatusData');
  assert.ok(status.agents.length > 0);
  for (const agent of status.agents) checkAgent(agent);
});

test("(+) settings, models, modes and kinds are the host's answers", () => {
  const view = fixture('settings.json');
  keys(view, 'settings warnings notices', 'SettingsView');
  const groups = 'models remoteControl permissionMode limits defaults rules ui compaction attachments terminal';
  keys(view.settings, `${groups} host notifications`, 'Settings');
  const { models } = fixture('models.json');
  assert.equal(models.length, 22);
  const plain = 'id label group window';
  for (const model of models) keys(model, model.note ? `${plain} note` : plain, model.id);
  assert.deepEqual(fixture('modes.json'), {
    modes: ['default', 'manual', 'acceptEdits', 'plan', 'auto', 'dontAsk'],
  });
  const kinds = fixture('kinds.json');
  keys(kinds, 'kinds warnings', 'KindsView');
  for (const kind of kinds.kinds) keys(kind, 'name label icon role builtin', kind.name);
  assert.deepEqual(
    kinds.kinds.map((kind) => kind.name),
    ['coder', 'reviewer', 'tester', 'designer', 'scout', 'writer', 'agent'],
  );
});

const rowsOf = (snapshot) => snapshot.groups.flatMap((group) => group.sessions);

test('(+) the busy snapshot has three projects and eleven rows of the planned states', () => {
  const snapshot = fixture('snapshot-busy.json');
  assert.deepEqual(
    snapshot.groups.map((g) => [g.key, g.name, g.dir]),
    [
      ['aaaaaaaaaaaaaaaa', 'web-shop', '~/w/web-shop'],
      ['bbbbbbbbbbbbbbbb', 'tide-api', '~/w/tide-api'],
      ['cccccccccccccccc', 'notes', '~/w/notes'],
    ],
  );
  const rows = rowsOf(snapshot);
  const count = (state) => rows.filter((row) => row.state === state).length;
  assert.equal(rows.length, 11);
  assert.deepEqual(['attention', 'working', 'waiting', 'ended'].map(count), [2, 5, 2, 2]);
  const failed = rows.filter((row) => row.agent?.status === 'failed');
  assert.deepEqual(
    failed.map((row) => row.state),
    ['ended'],
  );
});

test('(+) the many snapshot has twelve projects, 120 working rows in one and one hostile name', () => {
  const snapshot = fixture('snapshot-many.json');
  assert.equal(snapshot.groups.length, 12);
  const big = snapshot.groups.filter((g) => g.sessions.filter((row) => row.state === 'working').length === 120);
  assert.equal(big.length, 1);
  const hostile = snapshot.groups.filter((g) => g.name.includes('<'));
  assert.equal(hostile.length, 1);
  assert.equal([...hostile[0].name].length, 300);
  assert.ok(hostile[0].name.includes(String.fromCodePoint(0x202e)));
  assert.ok(FIXTURES['snapshot-many.json'].includes('\\u202e'));
});

test('(−) no file of ui/dev holds a hidden character as itself', () => {
  const hidden = /[^\P{Cc}\n]|[\p{Bidi_Control}\u200B-\u200D\u2060\uFEFF\u2028\u2029]/u;
  const faults = filesOf(DEV, '').filter((file) => hidden.test(fs.readFileSync(file, 'utf8')));
  assert.deepEqual(faults, []);
});
