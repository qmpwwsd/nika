// The tooltips of [data-tip]: when one shows and hides, how it is linked, and that boot attaches them once.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { attachTooltips, createBridge, h, openDialog } from '../src/shared/index.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';
import { px, styleOf, styleOfSheet } from './sheet-rules.js';

let restore;
let win;
let stop;
let named;
let told;
let other;
before(() => {
  restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
});
after(() => restore());
beforeEach(() => {
  stop?.();
  win = fakeWindow();
  named = h('button', { 'aria-label': 'Close', 'data-tip': 'Close' }, h('span', null));
  told = h('button', { 'data-tip': 'Ends the session and keeps the pane', 'aria-describedby': 'kept' }, 'End');
  other = h('button', null, 'No tip');
  document.body.replaceChildren(named, told, other);
  focus.el = null;
  stop = attachTooltips({ doc: document, win });
});

const tip = () => document.documentElement.querySelector('[role="tooltip"]');
const fire = (el, type, extra = {}) => el.dispatchEvent({ type, bubbles: true, defaultPrevented: false, ...extra });
const over = (el) => fire(el, 'pointerover');
const out = (el, to) => fire(el, 'pointerout', { relatedTarget: to });
const esc = () => {
  const event = { type: 'keydown', key: 'Escape', bubbles: true, defaultPrevented: false };
  (focus.el ?? document.body).dispatchEvent(event);
  return event;
};

test('(+) a tooltip shows on hover after 400 ms, not before', () => {
  over(named.children[0]);
  win.advance(399);
  assert.equal(tip(), null);
  win.advance(1);
  assert.equal(tip().textContent, 'Close');
  assert.equal(win.timers(), 0);
});

test('(+) a tooltip shows on focus, stays under the pointer, and Esc hides it', () => {
  named.focus();
  const shown = tip();
  assert.equal(shown.textContent, 'Close', 'at once');
  over(shown.children[0]);
  out(named, shown.children[0]);
  out(named, other);
  assert.equal(tip(), shown, 'the focused one stays');
  const event = esc();
  assert.equal(tip(), null);
  assert.deepEqual([event.defaultPrevented, event.stopped], [false, undefined], 'the key goes on');
});

test('(+) the pointer may move from the element onto its tooltip', () => {
  over(named);
  win.advance(400);
  const shown = tip();
  out(named, shown.children[0]);
  over(shown.children[0]);
  fire(shown, 'pointerdown');
  assert.equal(tip(), shown);
  out(shown.children[0], other);
  assert.equal(tip(), null);
});

test('(−) leaving, a press and a resize hide or cancel', () => {
  over(named);
  out(named, other);
  win.advance(400);
  assert.equal(tip(), null);
  assert.equal(win.timers(), 0);
  over(named);
  fire(named, 'pointerdown');
  win.advance(400);
  assert.equal(tip(), null);
  named.focus();
  assert.equal(tip(), null, 'the focus of a press shows nothing');
  fire(named, 'pointerup');
  // A keyboard focus: its key comes first.
  tab();
  other.focus();
  named.focus();
  assert.ok(tip());
  win.emit('resize');
  assert.equal(tip(), null);
  named.focus();
  other.focus();
  assert.equal(tip(), null);
});

const down = (el) => {
  fire(el, 'pointerdown');
  fire(el, 'pointerup');
};
const tab = () => fire(document.body, 'keydown', { key: 'Tab' });

test('(−) a focus given back after a mouse action shows no tooltip', () => {
  // A menu pick: the press is over when nika puts the focus back.
  down(other);
  named.focus();
  assert.equal(tip(), null);
  // A rail button that was pressed and redrawn.
  down(named);
  const redrawn = h('button', { 'data-tip': 'Collapse' }, 'c');
  named.remove();
  document.body.append(redrawn);
  redrawn.focus();
  assert.equal(tip(), null);
  over(told);
  win.advance(400);
  assert.ok(tip(), 'the pointer still brings one');
});

test('(+) a focus that comes by keyboard after a mouse action shows the tooltip', () => {
  down(other);
  tab();
  named.focus();
  assert.equal(tip().textContent, 'Close');
});

test('(+) a tooltip that says more than the name describes the element, one that repeats it does not', () => {
  told.focus();
  assert.equal(told.getAttribute('aria-describedby'), `kept ${tip().getAttribute('id')}`);
  named.focus();
  assert.equal(told.getAttribute('aria-describedby'), 'kept');
  assert.equal(named.getAttribute('aria-describedby'), null);
  const plain = h('a', { href: '#/a', 'data-tip': 'Agents' }, 'Agents');
  const bare = h('button', { 'data-tip': 'More words' }, 'x');
  document.body.append(plain, bare);
  plain.focus();
  assert.equal(plain.getAttribute('aria-describedby'), null);
  bare.focus();
  assert.ok(bare.getAttribute('aria-describedby'));
  stop();
  assert.equal(bare.getAttribute('aria-describedby'), null);
});

test('(−) a hostile or long text is text and wraps', () => {
  const text = `<img onerror=x>${'a'.repeat(300)}`;
  const el = h('button', { 'data-tip': text }, 'x');
  document.body.append(el);
  el.focus();
  assert.equal(tip().textContent, text);
  assert.equal(tip().querySelector('img'), null);
  const style = styleOfSheet('overlay.css', '.tooltip-text');
  assert.equal(style['overflow-wrap'], 'anywhere');
  assert.ok(style['max-width']);
});

test('(+) an element that asks for the side gets its tooltip there, the others below', () => {
  const railed = h('button', { 'data-tip': 'Agents', 'data-tip-side': 'right' }, 'a');
  railed.rect = { x: 12, y: 100, width: 40, height: 36 };
  document.body.append(railed);
  const { append } = document.body;
  document.body.append = function sized(node) {
    node.rect = { x: 0, y: 0, width: 80, height: 30 };
    append.call(this, node);
  };
  railed.focus();
  const { props } = tip().style;
  assert.deepEqual([props.left, props.top], ['52px', '103px']);
  assert.equal(tip().className, 'layer tooltip tooltip-side');
  named.focus();
  assert.equal(tip().className, 'layer tooltip');
  document.body.append = append;
});

test('(−) a side tooltip of one line is no taller than a rail button, so it never reaches the reason under it', () => {
  const [sides, text] = ['.tooltip-side', '.tooltip-text'].map((selector) => styleOfSheet('overlay.css', selector));
  assert.equal(sides.padding, '0 6px');
  assert.equal(text.padding, 'var(--sp-1) var(--sp-2)');
  const line = Number.parseFloat(text['font-size']) * 16 * Number(styleOfSheet('base.css', 'body')['line-height']);
  const tall = line + 2 * 4 + 2 * Number.parseFloat(text.border);
  assert.ok(tall <= px(styleOf('.btn-icon .btn-face')['min-height']), `${tall}px`);
});

test('(−) no element without a text gets one', () => {
  other.focus();
  const empty = h('button', { 'data-tip': '' }, 'x');
  document.body.append(empty);
  empty.focus();
  over(other);
  win.advance(400);
  assert.equal(tip(), null);
});

test('(+) a tooltip in a dialog is inside it, and Esc still closes the dialog', () => {
  const inside = h('button', { 'data-tip': 'Inside' }, 'i');
  const dialog = openDialog({ doc: document, title: 'T', body: inside });
  assert.equal(tip().parent, dialog.el);
  assert.equal(esc().defaultPrevented, false);
  dialog.close();
});

test('(−) a tooltip whose element leaves the page, or loses its text, goes too', () => {
  named.focus();
  named.remove();
  win.mutate();
  assert.equal(tip(), null);
  told.focus();
  told.removeAttribute('data-tip');
  win.mutate();
  assert.equal(tip(), null);
  const gone = h('button', { 'data-tip': 'x' }, 'x');
  document.body.append(gone);
  over(gone);
  gone.remove();
  win.advance(400);
  assert.equal(tip(), null);
});

test('(+) stop leaves no listener, timer, observer or tooltip', () => {
  told.focus();
  over(named);
  stop();
  assert.equal(tip(), null);
  assert.deepEqual([document.count(), win.timers(), win.watching(), win.count('resize')], [0, 0, 0, 0]);
});

test('(+) boot attaches the tooltips once', async () => {
  stop();
  const host = createFakeHost({ fixtures: FIXTURES, ops: JSON.parse(FIXTURES['ops.json']), scenario: 'busy' });
  document.body.replaceChildren(h('div', { id: 'app' }));
  const app = await boot({ bridge: createBridge(host), doc: document, win });
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(document.count('pointerover'), 1);
  app.stop();
  assert.equal(document.count(), 0);
  assert.equal(win.watching(), 0);
});
