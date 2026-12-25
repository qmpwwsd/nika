// The bell without the app around it: no data yet, the one clock, and what stop() leaves behind.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { createInbox } from '../src/entities/inbox/index.js';
import { stateView } from '../src/entities/session/index.js';
import { createClock, createStore } from '../src/shared/index.js';
import { createBell } from '../src/widgets/bell/index.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const needsYou = (row) => stateView(row).status === 'attention';

let restore;
const made = [];
// An open bell holds the clock's timer, which would keep a filtered run alive.
const stopMade = () => {
  for (const one of made.splice(0)) one.stop();
};
before(() => {
  restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
});
after(() => {
  stopMade();
  restore();
});
beforeEach(() => {
  stopMade();
  focus.el = null;
  document.body.replaceChildren();
});

const part = (selector) => document.body.querySelector(selector);
const bell = () => part('.bell-button');
const rows = () => document.body.querySelectorAll('.bell-row');
const popup = () => part('.popover');
const press = (el) => el.dispatchEvent({ type: 'pointerdown', bubbles: true, button: 0 });
const key = (name) => focus.el.dispatchEvent({ type: 'keydown', key: name, bubbles: true, defaultPrevented: false });

/** The bell alone, with a clock whose timer the test runs. */
function alone() {
  let now = 1_000_000;
  const timers = [];
  const clock = createClock({
    now: () => now,
    setInterval: (fn) => timers.push(fn),
    clearInterval: () => {},
  });
  let subscribed = 0;
  const counted = {
    now: clock.now,
    subscribe(fn) {
      subscribed += 1;
      const off = clock.subscribe(fn);
      return () => {
        subscribed -= 1;
        off();
      };
    },
  };
  const waiting = {
    session: 's1',
    state: 'attention',
    agent: null,
    name: 's1',
    attention: 'question',
    last_activity: now,
  };
  const snapshot = { groups: [{ key: 'a'.repeat(16), kind: 'project', name: 'web-shop', sessions: [waiting] }] };
  const store = createStore({ snapshot, link: { state: 'online' }, read: new Set() });
  const inbox = createInbox({ store, needsYou });
  const one = createBell({ doc: document, win: fakeWindow(), store, inbox, router: null, clock: counted });
  made.push(one);
  document.body.append(one.el);
  const tick = (ms) => {
    now += ms;
    for (const fn of timers) fn();
  };
  return { one, store, inbox, timers, tick, subscribed: () => subscribed };
}

test('(−) before any data nothing is called last known', () => {
  const store = createStore({ snapshot: null, link: { state: 'connecting' }, read: new Set() });
  const inbox = createInbox({ store, needsYou });
  const one = createBell({ doc: document, win: fakeWindow(), store, inbox, router: null, clock: createClock() });
  made.push(one);
  assert.equal(one.el.getAttribute('aria-label'), 'Notifications');
  inbox.stop();
});

test('(+) times follow the one clock', () => {
  const { timers, tick } = alone();
  bell().click();
  const first = rows()[0];
  assert.equal(part('.bell-time').textContent, 'now');
  tick(60_000);
  assert.equal(part('.bell-time').textContent, '1 min');
  assert.equal(rows()[0], first);
  assert.equal(timers.length, 1);
});

test('(−) the clock is heard only while the popover is open', () => {
  const { one, subscribed } = alone();
  assert.equal(subscribed(), 0);
  bell().click();
  assert.equal(subscribed(), 1);
  key('Escape');
  assert.equal(subscribed(), 0);
  bell().click();
  press(document.body);
  assert.equal(subscribed(), 0);
  bell().click();
  one.stop();
  assert.equal(subscribed(), 0);
  assert.equal(popup(), null);
  assert.equal(document.count(), 0);
});

test('(−) after stop the bell draws no more', () => {
  const { one, store, inbox } = alone();
  one.stop();
  store.set({ snapshot: { groups: [] } });
  assert.equal(one.el.getAttribute('aria-label'), 'Notifications, 1 unread');
  inbox.stop();
});
