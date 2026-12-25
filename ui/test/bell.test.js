// The bell: its badge and name, the popover with its tabs and rows, and what stays in place while the data changes.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { createBridge, h } from '../src/shared/index.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const OPS = JSON.parse(FIXTURES['ops.json']);
const EMPTY = JSON.parse(FIXTURES['snapshot-empty.json']);

let restore;
const running = [];
before(() => {
  restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
});
// The last app too: an open bell holds the clock's timer, which would keep a filtered run alive.
const stopRunning = () => {
  for (const app of running.splice(0)) app.stop();
};
after(() => {
  stopRunning();
  restore();
});
beforeEach(() => {
  stopRunning();
  focus.el = null;
  document.body.replaceChildren(h('div', { id: 'app' }));
});

const settle = () => new Promise((resolve) => setImmediate(resolve));
const part = (selector) => document.body.querySelector(selector);
const parts = (selector) => document.body.querySelectorAll(selector);
const bell = () => part('.bell-button');
const badgeEl = () => part('.bell-badge');
const popup = () => part('.popover');
const rows = () => parts('.bell-row');
const titles = () => parts('.bell-name').map((el) => el.textContent);
const tabs = () => popup().querySelectorAll('[role="tab"]');
const tabTexts = () => tabs().map((el) => el.textContent);
const tab = (label) => tabs().find((el) => el.querySelector('.tab-label').textContent === label);
const labelled = (name) => popup().querySelector(`[aria-label="${name}"]`);
const markAll = () =>
  popup()
    .querySelectorAll('button')
    .find((el) => el.textContent === 'Mark all read');
const line = () => part('.bell-line').textContent;
const press = (el) => el.dispatchEvent({ type: 'pointerdown', bubbles: true, button: 0 });
const key = (name) => focus.el.dispatchEvent({ type: 'keydown', key: name, bubbles: true, defaultPrevented: false });

async function start({ hash = '', scenario = 'busy' } = {}) {
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario });
  const win = fakeWindow(hash);
  const app = await boot({ bridge: createBridge(host), doc: document, win });
  running.push(app);
  await settle();
  const push = (...groups) => host.push({ ev: 'agents', data: { ...EMPTY, groups } });
  const link = (state) => host.push({ ev: 'shell.link', data: { state, reason: null, agents: null } });
  return { app, host, win, push, link };
}

const ID = (n) => `11111111-1111-4111-8111-1111111111${String(n).padStart(2, '1')}`;
const row = (n, parts_ = {}) => ({
  session: ID(n),
  state: 'attention',
  agent: null,
  name: `s${n}`,
  attention: 'question',
  last_activity: Date.now() - n * 60_000,
  ...parts_,
});
const group = (...sessions) => ({ key: 'a'.repeat(16), kind: 'project', name: 'web-shop', sessions });

test('(+) the bell says how many are unread', async () => {
  await start();
  assert.equal(bell().getAttribute('aria-label'), 'Notifications, 2 unread');
  assert.equal(bell().getAttribute('data-tip'), 'Notifications, 2 unread');
  assert.equal(bell().getAttribute('aria-haspopup'), 'dialog');
  assert.equal(badgeEl().textContent, '2');
  assert.equal(badgeEl().getAttribute('aria-hidden'), 'true');
  assert.equal(badgeEl().hidden, false);
});

test('(−) with none unread there is no badge and no count in the name', async () => {
  const { push } = await start();
  push(group(row(1, { state: 'working' })));
  assert.equal(bell().getAttribute('aria-label'), 'Notifications');
  assert.equal(badgeEl().hidden, true);
});

test('(+) above 99 the badge stops, the name and the tabs hold the number', async () => {
  const { push } = await start();
  push(group(...Array.from({ length: 101 }, (_, n) => row(n, { session: `${ID(1)}-${n}` }))));
  assert.equal(badgeEl().textContent, '99+');
  assert.equal(bell().getAttribute('aria-label'), 'Notifications, 101 unread');
  bell().click();
  assert.deepEqual(tabTexts(), ['All 101', 'Unread 101', 'Needs you 101']);
});

test('(+) the popover has its heading, line, tabs, rows and footer', async () => {
  await start();
  bell().click();
  assert.equal(popup().getAttribute('aria-label'), 'Notifications');
  assert.equal(popup().querySelector('h2').textContent, 'Notifications');
  assert.equal(line(), '2 unread · 2 need you');
  assert.deepEqual(tabTexts(), ['All 2', 'Unread 2', 'Needs you 2']);
  assert.equal(part('[role="tabpanel"]').getAttribute('aria-label'), 'All');
  assert.deepEqual(titles(), ['payment-review', 'schema']);
  const first = rows()[0];
  assert.equal(first.tag, 'button');
  assert.equal(first.querySelector('.chip-attention').textContent, 'Needs you');
  assert.equal(first.querySelector('.bell-project').textContent, 'web-shop');
  assert.equal(first.querySelector('.bell-text').textContent, 'Permission prompt');
  assert.equal(first.querySelector('.bell-time').textContent, '8 min');
  assert.match(first.accName, /Unread/);
  assert.equal(first.querySelector('.bell-dot').getAttribute('aria-hidden'), 'true');
  assert.equal(popup().querySelector('a').getAttribute('href'), '#/notifications');
  assert.equal(popup().querySelector('a').textContent, 'Show all notifications');
  assert.equal(labelled('Notification settings').getAttribute('data-tip'), 'Notification settings');
});

test('(−) one that needs you is singular, and an empty list says so', async () => {
  const { push } = await start();
  push(group(row(1)));
  bell().click();
  assert.equal(line(), '1 unread · 1 needs you');
  push();
  assert.equal(line(), '0 unread · 0 need you');
  assert.equal(rows().length, 0);
  assert.equal(part('.bell-empty').textContent, "You're all caught up.");
});

test('(+) mark all read clears the badge and the Unread tab at once', async () => {
  await start();
  bell().click();
  tab('Unread').click();
  assert.equal(rows().length, 2);
  markAll().focus();
  markAll().click();
  assert.equal(badgeEl().hidden, true);
  assert.equal(bell().getAttribute('aria-label'), 'Notifications');
  assert.deepEqual(tabTexts(), ['All 2', 'Unread 0', 'Needs you 2']);
  assert.equal(rows().length, 0);
  assert.equal(part('.bell-empty').textContent, "You're all caught up.");
  assert.equal(focus.el, tab('Unread'), 'the focus is not left on a disabled button');
  assert.ok(popup(), 'the popover stays open');
});

test('(−) with nothing unread the button is disabled, and not once something is', async () => {
  const { push } = await start();
  push(group(row(1)));
  bell().click();
  assert.equal(markAll().disabled, false);
  markAll().click();
  assert.equal(markAll().disabled, true);
  assert.equal(markAll().getAttribute('aria-disabled'), 'true');
  push(group(row(1), row(2)));
  assert.equal(markAll().disabled, false);
  assert.equal(markAll().getAttribute('aria-disabled'), null);
});

test('(+) an outside press and Esc close it; only Esc moves the focus back', async () => {
  await start();
  const outside = part('h1');
  bell().click();
  assert.equal(focus.el, markAll());
  key('Escape');
  assert.equal(popup(), null);
  assert.equal(focus.el, bell());
  bell().click();
  outside.focus();
  press(outside);
  assert.equal(popup(), null);
  assert.equal(focus.el, outside);
});

test('(+) arrows move between the tabs, and the counts fit the lists', async () => {
  const { push } = await start();
  push(group(row(1), row(2), row(3)));
  bell().click();
  rows()[0].click();
  bell().click();
  tab('All').focus();
  const seen = [
    ['All', 3],
    ['Unread', 2],
    ['Needs you', 3],
    ['All', 3],
  ];
  for (const [label, count] of seen) {
    assert.equal(focus.el, tab(label), label);
    assert.equal(tab(label).getAttribute('aria-selected'), 'true');
    assert.equal(tab(label).querySelector('.tab-mark').textContent, String(count));
    assert.equal(rows().length, count, label);
    assert.equal(part('[role="tabpanel"]').getAttribute('aria-label'), label);
    key('ArrowRight');
  }
});

test('(+) the bell, the pill and the sidebar show the same number', async () => {
  const { push } = await start();
  const failed = row(3, { agent: { status: 'failed' } });
  const other = { key: 'general', kind: 'general', name: 'General', sessions: [row(4)] };
  push(group(row(1), row(2), failed), other);
  assert.equal(badgeEl().textContent, '3');
  assert.equal(part('.pill-needs').textContent, '3 need you');
  assert.equal(part('.side-badge').textContent, '3');
  bell().click();
  assert.equal(rows().length, 3);
});

test('(+) the focus stays when a row, a count or a time changes, also when the row moves', async () => {
  const { push } = await start();
  push(group(row(1), row(2)));
  bell().click();
  const held = rows()[1];
  held.focus();
  // As in a browser, a list that is filled again loses the focus it held.
  const list = part('.bell-list');
  const fill = list.replaceChildren.bind(list);
  list.replaceChildren = (...nodes) => {
    focus.el = null;
    fill(...nodes);
  };
  push(group(row(1), row(2, { name: 'renamed', last_activity: Date.now() }), row(3)));
  assert.deepEqual(titles(), ['renamed', 's1', 's3']);
  assert.equal(rows()[0], held, 'the same element');
  assert.equal(focus.el, held);
  assert.deepEqual(tabTexts(), ['All 3', 'Unread 3', 'Needs you 3']);
  assert.equal(held.querySelector('.bell-time').textContent, 'now');
});

test('(+) when the focused row goes, the focus moves to the next row, else to the selected tab', async () => {
  const { push } = await start();
  push(group(row(1), row(2), row(3)));
  bell().click();
  rows()[1].focus();
  push(group(row(1), row(3)));
  assert.equal(focus.el, rows()[1]);
  assert.equal(focus.el.querySelector('.bell-name').textContent, 's3');
  push(group(row(1)));
  assert.equal(focus.el, tab('All'));
});

test('(−) a change without focus in the list moves none', async () => {
  const { push } = await start();
  push(group(row(1), row(2)));
  bell().click();
  markAll().focus();
  push(group(row(1)));
  assert.equal(focus.el, markAll());
});

test('(+) the open popover is placed again when its data or tab changes', async () => {
  const { push } = await start();
  bell().click();
  let measured = 0;
  popup().getBoundingClientRect = () => {
    measured += 1;
    return { width: 100, height: 100, top: 0, left: 0, right: 100, bottom: 100 };
  };
  push(group(row(1), row(2), row(3)));
  assert.equal(measured, 1);
  tab('Unread').click();
  assert.equal(measured, 2);
});

test('(−) a hostile name and attention text are text', async () => {
  const { push } = await start();
  const name = `<img src=x onerror=alert(1)>\u202E${'n'.repeat(300)}`;
  push({ ...group(row(1, { name, attention: '<b>hi</b>' })), name: '<script>' });
  bell().click();
  const shown = name.replace('\u202E', '');
  assert.equal(part('.bell-name').textContent, shown);
  assert.equal(part('.bell-name').getAttribute('title'), shown);
  assert.equal(part('.bell-text').textContent, '<b>hi</b>');
  assert.equal(part('.bell-text').getAttribute('title'), '<b>hi</b>');
  assert.equal(part('.bell-project').getAttribute('title'), '<script>');
  for (const tag of ['img', 'b', 'script']) assert.equal(popup().querySelector(tag), null, tag);
});

test('(+) a row marks it read, closes the popover and goes to the agents', async () => {
  const { win, app } = await start();
  bell().click();
  rows()[0].focus();
  rows()[0].click();
  assert.equal(popup(), null);
  assert.equal(win.location.hash, '#/agents');
  assert.equal(focus.el, part('h1'));
  assert.equal(app.store.get().read.size, 1);
  assert.equal(bell().getAttribute('aria-label'), 'Notifications, 1 unread');
  bell().click();
  assert.equal(rows()[0].querySelector('.bell-unread').hidden, true);
  assert.doesNotMatch(rows()[0].accName, /Unread/);
});

test('(+) the settings button leads to the Notifications page of Settings', async () => {
  const { win } = await start();
  bell().click();
  labelled('Notification settings').click();
  assert.equal(popup(), null);
  assert.equal(win.location.hash, '#/settings/notifications');
  assert.equal(focus.el, part('h1'));
});

test('(+) the link leads to all notifications', async () => {
  const { win } = await start();
  bell().click();
  const event = { type: 'click', bubbles: true, defaultPrevented: false };
  popup().querySelector('a').dispatchEvent(event);
  assert.equal(event.defaultPrevented, true);
  assert.equal(popup(), null);
  assert.equal(win.location.hash, '#/notifications');
});

test('(−) going to the page that is shown gives the focus back to the bell', async () => {
  for (const [hash, pick] of [
    ['#/agents', () => rows()[0]],
    ['#/settings/notifications', () => labelled('Notification settings')],
    ['#/notifications', () => popup().querySelector('a')],
  ]) {
    document.body.replaceChildren(h('div', { id: 'app' }));
    const { win, app } = await start({ hash });
    bell().click();
    pick().focus();
    pick().dispatchEvent({ type: 'click', bubbles: true, defaultPrevented: false });
    assert.equal(win.location.hash, hash);
    assert.equal(focus.el, bell(), hash);
    app.stop();
  }
});

test('(+) a lost link keeps the items, and the bell says last known when the pill does', async () => {
  const { link } = await start();
  const pill = () => part('.pill-needs').getAttribute('aria-label');
  bell().click();
  link('offline');
  assert.equal(bell().getAttribute('aria-label'), 'Notifications, 2 unread, last known');
  assert.match(pill(), /, last known$/);
  assert.equal(line(), '2 unread · 2 need you · last known');
  assert.equal(rows().length, 2);
  await settle(link('online')); // last known until the new snapshot is there
  assert.equal(bell().getAttribute('aria-label'), 'Notifications, 2 unread');
  assert.doesNotMatch(pill(), /last known/);
  assert.equal(line(), '2 unread · 2 need you');
});

const UNKNOWN = 'nika has no data from the host yet.';

test('(+) with no snapshot the popover says that nothing is known, without numbers', async () => {
  await start({ scenario: 'offline' });
  assert.equal(bell().getAttribute('aria-label'), 'Notifications');
  bell().click();
  assert.equal(line(), 'Nothing known yet');
  assert.equal(part('.bell-empty').textContent, UNKNOWN);
  assert.deepEqual(tabTexts(), ['All', 'Unread', 'Needs you']);
  assert.equal(markAll().disabled, true);
  tab('Unread').click();
  assert.equal(part('.bell-empty').textContent, UNKNOWN);
  assert.deepEqual(tabTexts(), ['All', 'Unread', 'Needs you']);
});

test('(+) the first snapshot changes the open popover in place', async () => {
  const { host } = await start({ scenario: 'offline' });
  bell().click();
  const open = popup();
  host.scenario('busy');
  await settle();
  assert.equal(popup(), open);
  assert.equal(line(), '2 unread · 2 need you');
  assert.deepEqual(tabTexts(), ['All 2', 'Unread 2', 'Needs you 2']);
  assert.equal(rows().length, 2);
  assert.equal(part('.bell-empty'), null);
});

test('(−) two rows with one id stay two rows through a redraw, and one press reads both', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval'] });
  const { push, app } = await start();
  const twins = (first, second) => group(row(1, { name: first }), row(2, { session: ID(1), name: second }));
  const both = (names, when) => {
    assert.deepEqual(titles(), names, when);
    assert.equal(tab('All').querySelector('.tab-mark').textContent, String(rows().length), when);
  };
  push(twins('first', 'second'));
  bell().click();
  both(['first', 'second'], 'at open');
  t.mock.timers.tick(30_000);
  both(['first', 'second'], 'after the clock tick');
  push(twins('third', 'fourth'));
  both(['third', 'fourth'], 'after new data');
  rows()[1].click();
  assert.equal(app.store.get().read.size, 1);
  assert.equal(bell().getAttribute('aria-label'), 'Notifications');
  bell().click();
  both(['third', 'fourth'], 'opened again');
  assert.deepEqual(
    rows().map((el) => el.querySelector('.bell-unread').hidden),
    [true, true],
  );
});

test('(−) an empty snapshot, also one that arrives while open, still says all caught up', async () => {
  const { push } = await start({ scenario: 'loading' });
  bell().click();
  assert.equal(line(), 'Nothing known yet');
  push();
  assert.equal(line(), '0 unread · 0 need you');
  assert.equal(part('.bell-empty').textContent, "You're all caught up.");
  assert.deepEqual(tabTexts(), ['All 0', 'Unread 0', 'Needs you 0']);
});
