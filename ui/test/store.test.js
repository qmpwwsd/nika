import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createStore } from '../src/shared/index.js';

test('(+) a patch merges shallowly and tells each subscriber the new and the old state', () => {
  const store = createStore({ a: 1, b: 2 });
  const seen = [];
  store.subscribe((next, prev) => seen.push([next, prev]));
  store.set({ b: 3 });
  assert.deepEqual(store.get(), { a: 1, b: 3 });
  assert.deepEqual(seen, [
    [
      { a: 1, b: 3 },
      { a: 1, b: 2 },
    ],
  ]);
});

test('(+) a patch that changes nothing calls nobody', () => {
  const list = [];
  const store = createStore({ a: Number.NaN, list });
  let calls = 0;
  store.subscribe(() => calls++);
  store.set({ a: Number.NaN, list });
  store.set({});
  assert.equal(calls, 0);
  store.set({ list: [] });
  assert.equal(calls, 1);
});

test('(+) a stopped subscriber is not called again', () => {
  const store = createStore({ a: 1 });
  let calls = 0;
  const stop = store.subscribe(() => calls++);
  stop();
  store.set({ a: 2 });
  assert.equal(calls, 0);
});

test('(−) a subscriber that throws does not stop the others', (t) => {
  const reported = [];
  const saved = globalThis.reportError;
  globalThis.reportError = (error) => reported.push(error.message);
  t.after(() => {
    globalThis.reportError = saved;
  });
  const store = createStore({ a: 1 });
  let calls = 0;
  store.subscribe(() => {
    throw new Error('boom');
  });
  store.subscribe(() => calls++);
  store.set({ a: 2 });
  assert.equal(calls, 1);
  assert.deepEqual(reported, ['boom']);
});
