// The inbox: which sessions need you, newest first, and which of them you have seen.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { createInbox, inboxItems } from '../src/entities/inbox/index.js';
import { stateView } from '../src/entities/session/index.js';
import { createStore } from '../src/shared/index.js';

const BUSY = JSON.parse(FIXTURES['snapshot-busy.json']);
const needsYou = (row) => stateView(row).status === 'attention';
const ID = (n) => `11111111-1111-4111-8111-11111111111${n}`;
const row = (n, parts = {}) => ({ session: ID(n), state: 'attention', agent: null, name: `s${n}`, ...parts });
const snapshotOf = (...sessions) => ({ groups: [{ key: 'k', kind: 'project', name: 'web-shop', sessions }] });
const itemsOf = (...sessions) => inboxItems(snapshotOf(...sessions), needsYou);

function start(snapshot = BUSY) {
  const store = createStore({ snapshot, read: new Set() });
  const inbox = createInbox({ store, needsYou });
  let told = 0;
  inbox.subscribe(() => {
    told += 1;
  });
  return { store, inbox, told: () => told };
}

test('(+) one item per session that needs you, newest first', () => {
  const items = inboxItems(BUSY, needsYou);
  assert.deepEqual(items[0], {
    id: 'needs:11111111-1111-4111-8111-222222222211',
    kind: 'needs-you',
    session: '11111111-1111-4111-8111-222222222211',
    project: 'web-shop',
    title: 'payment-review',
    text: 'Permission prompt',
    at: 1699999520000,
  });
  assert.deepEqual(
    items.map((item) => item.title),
    ['payment-review', 'schema'],
  );
});

test('(+) no time sorts last and equal times keep the order of the snapshot', () => {
  const items = itemsOf(
    row(1),
    row(2, { last_activity: 5 }),
    row(3, { last_activity: null }),
    row(4, { last_activity: 9 }),
    row(5, { last_activity: 9 }),
  );
  assert.deepEqual(
    items.map((item) => item.title),
    ['s4', 's5', 's2', 's1', 's3'],
  );
  assert.equal(items[3].at, null);
});

test('(−) a missing or wrong field does not throw', () => {
  const none = itemsOf(row(1, { session: undefined }), row(2, { session: 7 }), row(3, { session: '' }));
  assert.deepEqual(none, []);
  for (const attention of [undefined, null, 7, '', '  ', '\u200B', {}]) {
    assert.equal(itemsOf(row(1, { attention }))[0].text, 'Needs your answer', String(attention));
  }
  for (const name of [undefined, null, 7, '', '\u202E\u200B']) {
    assert.equal(itemsOf(row(1, { name }))[0].title, 'Unnamed session', String(name));
  }
  assert.equal(itemsOf(row(1, { last_activity: '5' }))[0].at, null);
  assert.deepEqual(inboxItems(null, needsYou), []);
});

test('(−) a failed agent and every other state are no items', () => {
  const failed = row(1, { agent: { status: 'failed' } });
  assert.deepEqual(itemsOf(failed, row(2, { state: 'working' }), row(3, { state: 'ended' })), []);
});

test('(+) outside text loses its control characters and stays whole', () => {
  const long = 'x'.repeat(500);
  const [item] = itemsOf(row(1, { name: `a\u202Eb\n${long}`, attention: 'a\u0007sk' }));
  assert.equal(item.title, `ab${long}`);
  assert.equal(item.text, 'Ask');
});

test('(+) a line break or a tab in an attention text becomes a space', () => {
  const textOf = (attention) => itemsOf(row(1, { attention }))[0].text;
  assert.equal(textOf('allow the edit?\nsrc/a.js\tsrc/b.js\rdone'), 'Allow the edit? src/a.js src/b.js done');
  assert.equal(textOf('one\r\ntwo'), 'One two');
  assert.equal(textOf('\n\t\r'), 'Needs your answer');
});

test('(+) a mark replaces the set of read items', () => {
  const { store, inbox, told } = start();
  const before = store.get().read;
  assert.equal(inbox.unread(), 2);
  assert.equal(inbox.needsYou(), 2);
  inbox.markRead(inbox.items()[0].id);
  assert.notEqual(store.get().read, before);
  assert.equal(before.size, 0);
  assert.equal(inbox.unread(), 1);
  assert.equal(inbox.needsYou(), 2);
  assert.equal(told(), 1);
  inbox.markAllRead();
  assert.equal(inbox.unread(), 0);
  assert.equal(told(), 2);
});

test('(−) a mark of nothing, or a second one, changes nothing', () => {
  const { store, inbox, told } = start();
  inbox.markRead('needs:nobody');
  assert.equal(store.get().read.size, 0);
  inbox.markAllRead();
  const { read } = store.get();
  inbox.markAllRead();
  inbox.markRead(inbox.items()[0].id);
  assert.equal(store.get().read, read);
  assert.equal(told(), 1);
});

test('(+) a second need is unread again', () => {
  const { store, inbox, told } = start(snapshotOf(row(1), row(2)));
  inbox.markAllRead();
  store.set({ snapshot: snapshotOf(row(1, { state: 'working' }), row(2)) });
  assert.deepEqual([...store.get().read], [`needs:${ID(2)}`]);
  assert.equal(told(), 2, 'once for the mark, once for the item that went');
  store.set({ snapshot: snapshotOf(row(1), row(2)) });
  assert.equal(inbox.unread(), 1);
  assert.equal(told(), 3);
});

test('(−) the same snapshot twice makes no new unread', () => {
  const { store, inbox, told } = start(snapshotOf(row(1)));
  inbox.markAllRead();
  const { read } = store.get();
  store.set({ snapshot: snapshotOf(row(1)) });
  assert.equal(store.get().read, read);
  assert.equal(inbox.unread(), 0);
  assert.equal(told(), 1);
});

test('(−) after stop nothing is followed or told', () => {
  const { store, inbox, told } = start(snapshotOf(row(1)));
  inbox.stop();
  store.set({ snapshot: snapshotOf(row(1), row(2)) });
  assert.equal(inbox.items().length, 1);
  assert.equal(told(), 0);
});
