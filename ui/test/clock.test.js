import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ago, createClock } from '../src/shared/index.js';

/** A clock over fake timers; `timers` records each call. */
function fake(options = {}) {
  const timers = { set: [], cleared: [], tick: null };
  const clock = createClock({
    now: () => 500,
    setInterval: (fn, every) => {
      timers.tick = fn;
      timers.set.push(every);
      return 7;
    },
    clearInterval: (id) => timers.cleared.push(id),
    ...options,
  });
  return { clock, timers };
}

test('(+) ago', () => {
  const n = 1e12;
  const spans = [0, 59_999, 60_000, 3_600_000, 86_400_000, -5];
  assert.deepEqual(
    spans.map((d) => ago(n - d, n)),
    ['now', 'now', '1 min', '1 h', '1 d', 'now'],
  );
  assert.equal(ago(n - 5 * 60_000, n), '5 min');
  assert.equal(ago(n - 3 * 3_600_000, n), '3 h');
  assert.equal(ago(n - 2 * 86_400_000, n), '2 d');
});

test('(−) ago of no time is empty', () => {
  for (const ms of [null, undefined, Number.NaN, '5']) assert.equal(ago(ms, 1e12), '', String(ms));
});

test('(+) one timer drives every subscriber', () => {
  const { clock, timers } = fake();
  const seen = [];
  clock.subscribe((now) => seen.push(['a', now]));
  clock.subscribe((now) => seen.push(['b', now]));
  assert.deepEqual(timers.set, [30_000]);
  timers.tick();
  assert.deepEqual(seen, [
    ['a', 500],
    ['b', 500],
  ]);
  clock.stop();
  assert.deepEqual(timers.cleared, [7]);
  assert.equal(clock.now(), 500);
});

test('(−) after stop nothing is called and no timer starts', () => {
  const { clock, timers } = fake();
  let calls = 0;
  clock.subscribe(() => calls++);
  const tick = timers.tick;
  clock.stop();
  clock.subscribe(() => calls++);
  tick();
  assert.equal(calls, 0);
  assert.deepEqual(timers.set, [30_000]);
});

test('(−) a subscriber that throws does not stop the others, and a stopped one is left out', () => {
  const { clock, timers } = fake({ every: 10 });
  let calls = 0;
  let stopped = 0;
  clock.subscribe(() => {
    throw new Error('boom');
  });
  clock.subscribe(() => calls++);
  clock.subscribe(() => stopped++)();
  timers.tick();
  assert.equal(calls, 1);
  assert.equal(stopped, 0);
  assert.deepEqual(timers.set, [10]);
});
