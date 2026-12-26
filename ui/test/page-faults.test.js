// What a snapshot, a page or the shell gets wrong: a row that cannot be read, an older answer, a page that throws,
// a refused login switch and a cut "Add a project".
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { SECTIONS } from '../src/pages/settings/sections.js';
import { holder, lost, lostText, part, parts, pressable, reset, said, settle, start, withDom } from './link-page.js';

withDom();

/** An `answer` that changes what `op` answers. */
const changed = (op, change) => async (name, _args, real) => {
  const value = await real();
  if (name === op) change(value);
  return value;
};

test('(−) an older snapshot answer does not clear "missed"', async () => {
  const held = holder();
  let first = true;
  const answer = (op, _args, real) => {
    if (op !== 'snapshot.get' || !first) return real();
    first = false;
    return held.hold(real);
  };
  const { app, host } = await start({ answer });
  host.push({ ev: 'agents', data: {} });
  held.waiting[0].land();
  await settle();
  assert.equal(app.store.get().behind, 'missed');
  assert.ok(app.store.get().snapshot);
  assert.match(lostText(), /Live updates are not arriving/);
});

test('(+) one bad row is left out, said to be missing, and the rest is shown', async () => {
  const change = (found) => {
    found.groups[0].sessions[0].session = '';
  };
  const { app } = await start({ answer: changed('snapshot.get', change) });
  const { snapshot, missing } = app.store.get();
  assert.equal(missing, 1);
  assert.equal(snapshot.groups.length, 3);
  assert.match(lostText(), /1 entry could not be read and is not shown\./);
});

test('(+) a bad key drops its group, and two bad entries are counted', async () => {
  const change = (found) => {
    found.groups[0].key = 'a\nb';
    found.groups[1].sessions[0].state = 7;
  };
  const { app } = await start({ answer: changed('snapshot.get', change) });
  assert.equal(app.store.get().missing, 2);
  assert.equal(app.store.get().snapshot.groups.length, 2);
  assert.match(lostText(), /2 entries could not be read and are not shown\./);
});

test('(+) an agents event leaves bad rows out too, and a whole one clears the words', async () => {
  const { app, host } = await start();
  const snapshot = JSON.parse(FIXTURES['snapshot-empty.json']);
  const group = { key: 'general', kind: 'general', name: 'x', sessions: [null] };
  host.push({ ev: 'agents', data: { ...snapshot, groups: [group] } });
  assert.equal(app.store.get().missing, 1);
  host.push({ ev: 'agents', data: snapshot });
  assert.equal(app.store.get().missing, 0);
  assert.equal(lost(), null);
});

// Each takes a group or a row of a whole snapshot and gives it one shape that cannot be read.
const BAD_GROUPS = {
  'a null group': () => null,
  'sessions that is no array': (group) => ({ ...group, sessions: {} }),
  'no kind': ({ kind: _gone, ...group }) => group,
  'a kind that is not text': (group) => ({ ...group, kind: 1 }),
  'no name': ({ name: _gone, ...group }) => group,
  'a name that is not text': (group) => ({ ...group, name: 1 }),
  'a key that is no address': (group) => ({ ...group, key: 'a\nb' }),
};
const BAD_ROWS = {
  'a null row': () => null,
  'a state that is not text': (row) => ({ ...row, state: 7 }),
  'a session that is not text': (row) => ({ ...row, session: 7 }),
  'an empty session': (row) => ({ ...row, session: '' }),
  'agent: 1': (row) => ({ ...row, agent: 1 }),
  'agent: {}': (row) => ({ ...row, agent: {} }),
  'agent: {status: 1}': (row) => ({ ...row, agent: { status: 1 } }),
};

const ids = (groups) => groups.flatMap((group) => group.sessions.map((row) => row.session));

test('(−) each group or row of a wrong shape is left out and counted, and the rest is shown', async () => {
  const whole = JSON.parse(FIXTURES['snapshot-busy.json']).groups;
  const cases = [
    ...Object.entries(BAD_GROUPS).map(([name, bad]) => [
      name,
      (groups) => {
        groups[0] = bad(groups[0]);
      },
      ids(whole.slice(1)),
      whole.length - 1,
    ]),
    ...Object.entries(BAD_ROWS).map(([name, bad]) => [
      name,
      (groups) => {
        groups[0].sessions[0] = bad(groups[0].sessions[0]);
      },
      ids(whole).slice(1),
      whole.length,
    ]),
  ];
  for (const [name, spoil, left, groups] of cases) {
    reset();
    const { app } = await start({ answer: changed('snapshot.get', (found) => spoil(found.groups)) });
    const { snapshot, missing } = app.store.get();
    assert.equal(missing, 1, name);
    assert.equal(snapshot?.groups.length, groups, name);
    assert.deepEqual(ids(snapshot.groups), left, name);
    assert.match(lostText(), /1 entry could not be read and is not shown\./, name);
  }
});

test('(−) a page that throws half way ends its subscriptions, however often it is tried again', async () => {
  // The page's own subscriber of the draft; the frame around it has others.
  const mine = () => {};
  let drafting = 0;
  const render = ({ store, draft }) => {
    store.subscribe(() => {});
    draft.subscribe(mine);
    throw new Error('a page fault');
  };
  const sections = SECTIONS.map((section, i) => (i ? section : { ...section, render }));
  const reported = [];
  const real = globalThis.reportError;
  globalThis.reportError = (error) => reported.push(error);
  try {
    const { app } = await start({ hash: '#/agents', sections });
    // Counted from the outside: what the store holds for its subscribers.
    let held = 0;
    const subscribe = app.store.subscribe;
    app.store.subscribe = (fn) => {
      const off = subscribe(fn);
      held += 1;
      return () => {
        held -= 1;
        off();
      };
    };
    const drafts = app.draft.subscribe;
    app.draft.subscribe = (fn) => {
      const off = drafts(fn);
      if (fn !== mine) return off;
      drafting += 1;
      return () => {
        drafting -= 1;
        off();
      };
    };
    app.router.go('#/settings');
    for (let turn = 0; turn < 3; turn++) pressable('Try again').click();
    // The page's own one over the store remains: it draws the state.
    assert.equal(held, 1);
    assert.equal(drafting, 0);
    assert.ok(reported.length >= 4);
  } finally {
    globalThis.reportError = real;
  }
});

test('(−) an older answer of the window state is not taken', async () => {
  const held = holder();
  let holding = false;
  const command = (name, args, real) =>
    holding && name === 'window' && args.action === 'state' ? held.hold(real) : real();
  const { app, host } = await start({ command });
  holding = true;
  host.push({ ev: 'shell.state', data: {} });
  host.push({ ev: 'shell.state', data: {} });
  const base = app.store.get().shell;
  held.waiting[1].land({ ...base, login_item: true });
  held.waiting[0].land({ ...base, login_item: false });
  await settle();
  assert.equal(app.store.get().shell.login_item, true);
});

const loginRow = () => parts('.set-row').find((row) => row.textContent.includes('Start at login'));
const loginSwitch = () => loginRow().querySelector('[role="switch"]');
const loginShell = (on) => (name, args, real) => {
  if (name !== 'window') return real();
  if (args.action === 'state') return real().then((found) => ({ ...found, login_item: false }));
  return on(args.action, real);
};

test('(+) a refused login switch is told when the user is on another page, and on the row when back', async () => {
  const held = holder();
  const command = loginShell((_action, real) => held.hold(real));
  const { app } = await start({ command, hash: '#/settings/general' });
  loginSwitch().click();
  app.router.go('#/agents');
  held.waiting[0].refuse({ code: 'unavailable', reason: 'login-item' });
  await settle();
  assert.match(said(), /Start at login: Could not change this\./);
  app.router.go('#/settings/general');
  assert.match(loginRow().textContent, /Could not change this\./);
});

test('(+) the failure on the login row goes once the login item changes, and stays until then', async () => {
  let on = false;
  const command = (name, args, real) => {
    if (name !== 'window') return real();
    if (args.action === 'state') return real().then((found) => ({ ...found, login_item: on }));
    return Promise.reject({ code: 'internal' });
  };
  const { app, host } = await start({ command, hash: '#/settings/general' });
  loginSwitch().click();
  await settle();
  host.push({ ev: 'shell.state', data: {} });
  await settle();
  assert.match(loginRow().textContent, /Could not change this\./);
  // The tray switched it on.
  on = true;
  host.push({ ev: 'shell.state', data: {} });
  await settle();
  assert.doesNotMatch(loginRow().textContent, /Could not change this\./);
  // Also when the user is on another page at that time, and when it changes back.
  loginSwitch().click();
  await settle();
  app.router.go('#/agents');
  for (const value of [false, true]) {
    on = value;
    host.push({ ev: 'shell.state', data: {} });
    await settle();
  }
  app.router.go('#/settings/general');
  assert.doesNotMatch(loginRow().textContent, /Could not change this\./);
});

test('(+) a path nika cannot write is said in words', async () => {
  const command = loginShell(() => Promise.reject({ code: 'unavailable', reason: 'login-path' }));
  await start({ command, hash: '#/settings/general' });
  loginSwitch().click();
  await settle();
  assert.match(
    loginRow().textContent,
    /nika cannot start at login from a folder with a space or special character in its path\./,
  );
});

test('(−) "Add a project" cut by a closing host is not known, is sent once, and the list is read when it is back', async () => {
  const command = (name, _args, real) =>
    name === 'pick_folder' ? Promise.reject({ code: 'unavailable', reason: 'closed' }) : real();
  const { calls, link } = await start({ command });
  part('[aria-label="Add a project"]').click();
  await settle();
  assert.equal(
    said(),
    'No answer yet, so nika does not know whether the folder was added. Look in the list before you try again.',
  );
  calls.length = 0;
  link('offline', 'closed');
  link('online');
  await settle();
  assert.equal(calls.filter((call) => call === 'snapshot.get').length, 1);
  assert.equal(calls.includes('pick_folder'), false);
});
