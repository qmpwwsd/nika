import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createBridge, HostError } from '../src/shared/index.js';

/** A shell that records what it is asked and whose events the test sends with `emit`. */
function shell(answer = async () => 'ok') {
  const calls = [];
  const state = { handler: null, name: null, unlistened: 0 };
  const bridge = createBridge({
    invoke: (command, args) => {
      calls.push([command, args]);
      return answer(command, args);
    },
    listen: async (name, handler) => {
      state.name = name;
      state.handler = handler;
      return () => state.unlistened++;
    },
  });
  return { bridge, calls, state, emit: (payload) => state.handler({ payload }) };
}

const rejecting = (value) => shell(() => Promise.reject(value)).bridge.call('ping');

const caught = (value) =>
  rejecting(value).then(
    () => assert.fail('it resolved'),
    (error) => error,
  );

test('(+) call sends host_call with op and args', async () => {
  const { bridge, calls } = shell();
  assert.equal(await bridge.call('snapshot.get'), 'ok');
  await bridge.call('subscribe', { topics: ['agents'] });
  assert.deepEqual(calls, [
    ['host_call', { op: 'snapshot.get', args: {} }],
    ['host_call', { op: 'subscribe', args: { topics: ['agents'] } }],
  ]);
});

test('(+) each other method sends its command', async () => {
  const { bridge, calls } = shell();
  await bridge.openLink('https://claude.ai/code/session_a');
  await bridge.window('state');
  await bridge.theme('dark');
  await bridge.pickFolder();
  assert.deepEqual(calls, [
    ['open_link', { url: 'https://claude.ai/code/session_a' }],
    ['window', { action: 'state' }],
    ['theme', { theme: 'dark' }],
    ['pick_folder', {}],
  ]);
});

test('(−) a refusal becomes a HostError with its code and reason', async () => {
  const error = await caught({ code: 'conflict', reason: 'prompt-open', detail: { field: 'x' } });
  assert.ok(error instanceof HostError);
  assert.equal(error.message, 'conflict');
  assert.equal(error.code, 'conflict');
  assert.equal(error.reason, 'prompt-open');
  assert.deepEqual(error.detail, { field: 'x' });
});

test('(−) any other rejection is internal and carries no text', async () => {
  for (const value of ['boom', new Error('secret text'), null, undefined, 3, { code: 7, reason: 'x' }, []]) {
    const error = await caught(value);
    assert.ok(error instanceof HostError);
    assert.deepEqual([error.message, error.code, error.reason, error.detail], ['internal', 'internal', null, null]);
  }
});

test('(−) a code or reason that is not a short word is not kept', async () => {
  for (const bad of ['Not A Word', 'a'.repeat(65), '', '<b>', 'a\u202eb']) {
    const code = await caught({ code: bad, reason: 'fine', detail: { a: 1 } });
    assert.deepEqual([code.code, code.reason, code.detail], ['internal', null, null], bad);
    const reason = await caught({ code: 'conflict', reason: bad });
    assert.deepEqual([reason.code, reason.reason], ['conflict', null], bad);
  }
  assert.equal((await caught({ code: 'a'.repeat(64) })).code, 'a'.repeat(64));
});

test('(−) a shell that throws at once is a HostError too', async () => {
  const bridge = createBridge({
    invoke: () => {
      throw new Error('no');
    },
    listen: async () => () => {},
  });
  await assert.rejects(bridge.call('ping'), { code: 'internal' });
});

test('(+) on listens to host_event and hands over each well-formed event', async () => {
  const { bridge, state, emit } = shell();
  const seen = [];
  const off = bridge.on((event) => seen.push(event));
  await off.ready;
  assert.equal(state.name, 'host_event');
  emit({ ev: 'agents', seq: 0, data: { a: 1 }, more: true });
  assert.deepEqual(seen, [{ ev: 'agents', seq: 0, data: { a: 1 } }]);
});

test('(−) an event of a wrong shape is dropped, and a handler that throws is contained', async () => {
  const { bridge, state, emit } = shell();
  let calls = 0;
  const off = bridge.on(() => {
    calls++;
    throw new Error('boom');
  });
  await off.ready;
  const bad = [null, 'x', 3, [], {}, { ev: 'a', seq: 1 }, { ev: 1, seq: 1, data: {} }];
  bad.push({ ev: 'a', seq: -1, data: {} }, { ev: 'a', seq: 1.5, data: {} }, { ev: 'a', seq: '1', data: {} });
  bad.push({ ev: 'a', seq: 1, data: null }, { ev: 'a', seq: 1, data: 'x' }, { ev: 'a', seq: 1, data: [] });
  for (const payload of bad) emit(payload);
  state.handler(null);
  state.handler(undefined);
  assert.equal(calls, 0);
  emit({ ev: 'a', seq: 1, data: {} });
  assert.equal(calls, 1);
});

test('(−) a stop before listen resolves still unlistens, and no event passes', async () => {
  const { bridge, state, emit } = shell();
  let calls = 0;
  const off = bridge.on(() => calls++);
  off();
  off();
  emit({ ev: 'a', seq: 1, data: {} });
  await off.ready;
  assert.equal(state.unlistened, 1);
  assert.equal(calls, 0);
});

test('(−) a listen that fails is no unhandled error', async () => {
  const bridge = createBridge({ invoke: async () => null, listen: () => Promise.reject(new Error('refused')) });
  const off = bridge.on(() => {});
  await off.ready;
  off();
});
