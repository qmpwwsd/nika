// The segmented control and the tab list: one tab stop, the keys, and the line of the chosen one.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { segmented, tablist } from '../src/shared/index.js';
import { focus, installDom } from './fake-dom.js';
import { styleOf } from './sheet-rules.js';

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());

const OPTIONS = [
  { value: 'a', label: 'Alpha' },
  { value: 'b', label: 'Beta', icon: 'eye' },
  { value: 'c', label: 'Gamma' },
];
const TABS = [
  { id: 'a', label: 'Alpha' },
  { id: 'b', label: 'Beta', count: 3, mark: 'new' },
  { id: 'c', label: 'Gamma', count: 0 },
];

/** A key press on `target`, as a browser sends it; `prevented` says whether the control took it. */
const press = (target, key, extra = {}) => ({
  prevented: target.fire('keydown', { key, ...extra }).defaultPrevented,
});

/** Mounts the node, so it can take focus. */
function mount(node) {
  document.body.replaceChildren(node);
  return node;
}

const radios = (el) => el.querySelectorAll('[role="radio"]');
const tabs = (el) => el.querySelectorAll('[role="tab"]');
const stops = (items) => items.map((n) => n.tabIndex);
const states = (items, name) => items.map((n) => n.getAttribute(name));
const marks = (el) => el.all((n) => n.className === 'tab-mark').map((n) => n.textContent);

test('(+) the chosen segment and tab carry the 2 px accent line, the others none', () => {
  const group = segmented({ label: 'View', options: OPTIONS, value: 'b' }).el;
  assert.equal(group.getAttribute('role'), 'radiogroup');
  assert.equal(group.getAttribute('aria-label'), 'View');
  assert.deepEqual(states(radios(group), 'aria-checked'), ['false', 'true', 'false']);
  assert.equal(radios(group)[1].querySelector('.icon').getAttribute('class'), 'icon icon-16');
  const list = tablist({ label: 'Pages', tabs: TABS, current: 'c' });
  assert.equal(list.el.getAttribute('role'), 'tablist');
  assert.deepEqual(states(tabs(list.el), 'aria-selected'), ['false', 'false', 'true']);

  for (const [kind, state] of [
    ['.segment', '[aria-checked="true"]'],
    ['.tab', '[aria-selected="true"]'],
  ]) {
    assert.equal(styleOf(`${kind}${state}`)['border-bottom'], '2px solid var(--accent)');
    assert.equal(styleOf(`${kind}${state}`)['margin-bottom'], '0');
    assert.equal(styleOf(kind).border, '0', 'the others have no line');
    assert.equal(styleOf(kind)['margin-bottom'], '2px', 'so no text moves');
  }
  const vertical = '.tablist-vertical .tab[aria-selected="true"]';
  assert.equal(styleOf(vertical)['border-inline-start'], '2px solid var(--accent)');
  assert.equal(styleOf(vertical)['border-bottom'], '0');
  assert.equal(styleOf('.tablist-vertical .tab')['margin-inline-start'], '2px');
  assert.equal(styleOf(vertical)['margin-inline-start'], '0');
});

test('(−) the pointer does not take the background of the chosen one', () => {
  for (const state of [':hover', ':active']) {
    const segment = `.segment:not([aria-disabled="true"]):not([aria-checked="true"])${state}`;
    assert.ok(styleOf(segment).background, segment);
    assert.ok(styleOf(`.tab:not([aria-selected="true"])${state}`).background, state);
  }
});

test('(+) a tab keeps its count and mark apart from its label', () => {
  const list = tablist({ label: 'Pages', tabs: TABS, current: 'a' });
  const [a, b, c] = tabs(list.el);
  assert.equal(a.querySelector('.tab-count'), null);
  assert.equal(b.querySelector('.tab-count').textContent, '3');
  assert.equal(b.querySelector('.tab-mark').textContent, 'new');
  // The whole name: label, count and mark are words of their own.
  assert.equal(b.accName, 'Beta 3 new');
  list.setMark('b', null);
  assert.equal(b.accName, 'Beta 3');
  list.setMark('b', 'needs you');
  list.setMark('b', 'needs you');
  assert.equal(b.accName, 'Beta 3 needs you');
  assert.equal(c.querySelector('.tab-count').textContent, '0');
  list.setMark('a', 'needs you');
  list.setMark('a', 'needs you');
  assert.deepEqual(marks(a), ['needs you']);
  list.setMark('a', null);
  list.setMark('b', null);
  assert.deepEqual(marks(list.el), []);
  assert.equal(b.querySelector('.tab-label').textContent, 'Beta');
  assert.throws(() => list.setMark('z', 'x'), /tab/);
});

test('(+) arrows, Home and End move in a segmented control and a tab list', () => {
  const seen = [];
  const made = segmented({ label: 'View', options: OPTIONS, value: 'a', onChange: (v) => seen.push(v) });
  const group = mount(made.el);
  const at = (i) => radios(group)[i];
  for (const [from, key, to] of [
    [0, 'ArrowRight', 1],
    [1, 'ArrowRight', 2],
    [2, 'ArrowRight', 0],
    [0, 'ArrowLeft', 2],
    [2, 'Home', 0],
    [0, 'End', 2],
  ]) {
    assert.equal(press(at(from), key).prevented, true, key);
    assert.equal(focus.el, at(to), `${key} from ${from}`);
    assert.equal(at(to).getAttribute('aria-checked'), 'true');
  }
  assert.deepEqual(seen, ['b', 'c', 'a', 'c', 'a', 'c']);

  const chosen = [];
  const list = tablist({ label: 'Pages', tabs: TABS, current: 'a', onSelect: (id) => chosen.push(id) });
  mount(list.el);
  press(tabs(list.el)[0], 'ArrowRight');
  press(tabs(list.el)[1], 'End');
  press(tabs(list.el)[2], 'Home');
  press(tabs(list.el)[0], 'ArrowLeft');
  assert.deepEqual(chosen, ['b', 'c', 'a', 'c']);
  assert.equal(focus.el, tabs(list.el)[2]);
});

test('(+) a vertical tab list moves with Up and Down', () => {
  const list = tablist({ label: 'Pages', tabs: TABS, current: 'a', vertical: true });
  mount(list.el);
  assert.equal(list.el.getAttribute('aria-orientation'), 'vertical');
  assert.equal(press(tabs(list.el)[0], 'ArrowRight').prevented, false);
  press(tabs(list.el)[0], 'ArrowDown');
  assert.equal(focus.el, tabs(list.el)[1]);
  press(tabs(list.el)[1], 'ArrowUp');
  assert.equal(focus.el, tabs(list.el)[0]);
});

test('(−) other keys and modified arrows are left to the browser', () => {
  let calls = 0;
  const group = mount(segmented({ label: 'View', options: OPTIONS, value: 'a', onChange: () => calls++ }).el);
  for (const [key, extra] of [
    ['a', {}],
    ['ArrowUp', {}],
    ['ArrowDown', {}],
    ['Enter', {}],
    ['ArrowRight', { altKey: true }],
    ['ArrowRight', { metaKey: true }],
    ['ArrowRight', { ctrlKey: true }],
  ]) {
    assert.equal(press(radios(group)[0], key, extra).prevented, false, key);
  }
  assert.equal(calls, 0);
});

test('(+) only the current tab is a tab stop', () => {
  const group = segmented({ label: 'View', options: OPTIONS, value: 'b' }).el;
  assert.deepEqual(stops(radios(group)), [-1, 0, -1]);
  radios(group)[2].click();
  assert.deepEqual(stops(radios(group)), [-1, -1, 0]);
  const list = tablist({ label: 'Pages', tabs: TABS, current: 'b' });
  assert.deepEqual(stops(tabs(list.el)), [-1, 0, -1]);
  list.select('c');
  assert.deepEqual(stops(tabs(list.el)), [-1, -1, 0]);
});

test('(−) a value that is no option leaves one tab stop and none chosen', () => {
  const group = segmented({ label: 'View', options: OPTIONS, value: 'z' }).el;
  assert.deepEqual(stops(radios(group)), [0, -1, -1]);
  assert.deepEqual(states(radios(group), 'aria-checked'), ['false', 'false', 'false']);
  const list = tablist({ label: 'Pages', tabs: TABS, current: 'z' });
  assert.deepEqual(stops(tabs(list.el)), [0, -1, -1]);
  assert.deepEqual(states(tabs(list.el), 'aria-selected'), ['false', 'false', 'false']);
});

test('(+) a click and select() change the choice; select() and a second click call nothing', () => {
  const seen = [];
  const group = segmented({ label: 'View', options: OPTIONS, value: 'a', onChange: (v) => seen.push(v) }).el;
  radios(group)[1].click();
  radios(group)[1].click();
  assert.deepEqual(seen, ['b']);
  const chosen = [];
  const list = tablist({ label: 'Pages', tabs: TABS, current: 'a', onSelect: (id) => chosen.push(id) });
  list.select('b');
  assert.deepEqual(chosen, []);
  tabs(list.el)[1].click();
  tabs(list.el)[2].click();
  assert.deepEqual(chosen, ['c']);
});

test('(−) a disabled segmented control does not move', () => {
  let calls = 0;
  const group = mount(
    segmented({ label: 'View', options: OPTIONS, value: 'a', disabled: true, onChange: () => calls++ }).el,
  );
  for (const item of radios(group)) assert.equal(item.getAttribute('aria-disabled'), 'true');
  assert.equal(press(radios(group)[0], 'ArrowRight').prevented, false);
  radios(group)[1].dispatchEvent({ type: 'click', bubbles: true });
  assert.deepEqual(states(radios(group), 'aria-checked'), ['true', 'false', 'false']);
  assert.equal(calls, 0);
});
