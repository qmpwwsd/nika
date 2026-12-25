// The dialog: how it opens, what closes it and where focus goes.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { button, h, openDialog, returnFocus, toggle } from '../src/shared/index.js';
import { focus, installDom } from './fake-dom.js';

let restore;
let opener;
let heading;
before(() => {
  restore = installDom();
});
after(() => restore());

beforeEach(() => {
  heading = h('h1', null, 'Page');
  opener = h('button', null, 'Open');
  document.body.replaceChildren(heading, opener);
  opener.focus();
});

const open = (parts = {}) => openDialog({ doc: document, title: 'Stop it?', body: 'Sure', opener, ...parts });
const shown = () => document.body.all((n) => n.tag === 'dialog');
const closed = () => new Promise((resolve) => setImmediate(resolve));

/** A press from `down` to `up`, ending in the click a browser sends to the common element. */
function click(el, down, up = down, button = 0) {
  const send = (type, target) => {
    for (const fn of el.listeners[type] ?? []) fn({ button, target });
  };
  send('pointerdown', down);
  send('pointerup', up);
  send('click', down === up ? down : el);
}

test('(+) a dialog is modal, named by its heading and holds the body and actions', () => {
  const stop = button({ label: 'Stop', kind: 'danger' });
  const { el } = open({ body: h('p', { text: '<b>x</b>' }), actions: [stop] });
  assert.equal(el.tag, 'dialog');
  assert.equal(el.open, true);
  assert.equal(el.modal, true);
  const title = el.querySelector('h2');
  assert.equal(title.textContent, 'Stop it?');
  assert.equal(el.getAttribute('aria-labelledby'), title.getAttribute('id'));
  assert.equal(el.querySelector('p').textContent, '<b>x</b>');
  assert.equal(el.querySelector('.btn-danger'), stop);
});

test('(−) a dialog never starts on a destructive button', () => {
  const danger = button({ label: 'Delete', kind: 'danger' });
  const fill = button({ label: 'Delete all', kind: 'danger-fill' });
  const cancel = button({ label: 'Cancel' });
  open({ actions: [danger, fill, cancel] }).close();
  opener.focus();
  const first = open({ actions: [danger, fill, cancel] });
  assert.equal(focus.el, cancel);
  first.close();
  const second = open({ actions: [danger, fill] });
  assert.equal(focus.el, second.el.querySelector('h2'));
  assert.equal(second.el.querySelector('h2').tabIndex, -1);
  second.close();
});

test('(+) focus goes to the first control, skipping what takes no focus', () => {
  const unchosen = h('button', { tabindex: -1 }, 'a');
  const dead = button({ label: 'dead', disabled: true });
  const gone = h('div', { hidden: true }, h('input', null));
  const flip = toggle({ label: 'Keep', on: true }).el;
  const made = open({ body: [unchosen, dead, gone, flip], actions: [button({ label: 'Ok' })] });
  assert.equal(focus.el, flip);
  made.close();
});

test('(+) Esc and the backdrop close a dialog and focus returns', async () => {
  const escaped = open({ actions: [button({ label: 'Ok' })] });
  escaped.el.pressEscape();
  assert.deepEqual(shown(), []);
  assert.equal(focus.el, opener);
  opener.focus();
  const pressed = open({ actions: [button({ label: 'Ok' })] });
  click(pressed.el, pressed.el);
  assert.deepEqual(shown(), []);
  assert.equal(focus.el, opener);
  await closed();
});

test('(+) a close the browser makes itself cleans up and returns focus', async () => {
  const made = open();
  made.el.close();
  await closed();
  assert.deepEqual(shown(), []);
  assert.equal(focus.el, opener);
});

test('(−) a press that starts inside does not close it', () => {
  const made = open();
  const inside = made.el.querySelector('h2');
  click(made.el, inside);
  click(made.el, inside, made.el);
  click(made.el, made.el, inside);
  click(made.el, made.el, made.el, 2);
  assert.equal(shown().length, 1);
  made.close();
});

test('(−) a gone opener sends focus to the heading', () => {
  const made = open();
  opener.remove();
  made.close();
  assert.equal(focus.el, heading);
  assert.equal(heading.tabIndex, -1);
  const none = open({ opener: null });
  focus.el = null;
  none.close();
  assert.equal(focus.el, heading);
});

test('(−) an opener disabled while the dialog was open sends focus to the heading', () => {
  const made = open();
  opener.disabled = true;
  made.close();
  assert.equal(focus.el, heading);
});

test('(+) a second dialog whose opener left the first one gives the focus to the first title', () => {
  const next = button({ label: 'Next' });
  const first = open({ body: next });
  const second = openDialog({ doc: document, title: 'Second', opener: next });
  next.remove();
  second.close();
  assert.equal(focus.el, first.el.querySelector('.dialog-title'));
  first.close();
});

test('(+) the fallback is the last dialog that is open', () => {
  const first = open();
  const second = openDialog({ doc: document, title: 'Second' });
  const third = openDialog({ doc: document, title: 'Third', opener: h('button', null, 'gone') });
  third.close();
  assert.equal(focus.el, second.el.querySelector('.dialog-title'));
  second.close();
  first.close();
});

test('(−) with no dialog open the fallback stays the page heading', () => {
  open().close();
  returnFocus({ doc: document, opener: h('button', null, 'gone') });
  assert.equal(focus.el, heading);
});

test('(+) a dialog with a body is described by it', () => {
  const made = open();
  const body = made.el.querySelector('.dialog-body');
  assert.ok(body.getAttribute('id'));
  assert.equal(made.el.getAttribute('aria-describedby'), body.getAttribute('id'));
  made.close();
});

test('(−) a dialog without a body has no description', () => {
  const made = openDialog({ doc: document, title: 'Stop it?' });
  assert.equal(made.el.getAttribute('aria-describedby'), null);
  made.close();
});

test('(−) a second close and an Esc after close do nothing', async () => {
  const made = open();
  made.close();
  const elsewhere = h('button', null, 'x');
  document.body.append(elsewhere);
  elsewhere.focus();
  made.close();
  made.el.pressEscape();
  await closed();
  assert.equal(focus.el, elsewhere);
});

test('(−) a removed dialog closes without moving focus', () => {
  const made = open();
  const elsewhere = h('button', null, 'x');
  document.body.append(elsewhere);
  made.el.remove();
  elsewhere.focus();
  assert.doesNotThrow(() => made.close());
  assert.equal(focus.el, elsewhere);
});

test('(+) the listeners are gone after the close', () => {
  const made = open();
  const counts = () => Object.values(made.el.listeners).map((list) => list.length);
  assert.ok(counts().some((n) => n > 0));
  made.close();
  assert.deepEqual(
    counts().filter((n) => n > 0),
    [],
  );
});
