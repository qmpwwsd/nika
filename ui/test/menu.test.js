// Menus and popovers: what opens and closes them, their keys, and where focus returns, from dialogs too.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { button, createMenu, createPopover, h, openDialog, returnFocus } from '../src/shared/index.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';
import { styleOfSheet } from './sheet-rules.js';

let restore;
let win;
let heading;
let opener;
let outside;
let picked;
const made = [];
before(() => {
  restore = installDom();
});
after(() => restore());
beforeEach(() => {
  for (const one of made.splice(0)) one.destroy();
  win = fakeWindow();
  picked = [];
  heading = h('h1', null, 'Page');
  opener = button({ label: 'Actions' });
  outside = h('button', null, 'Elsewhere');
  document.body.replaceChildren(heading, opener, outside);
  focus.el = null;
});

const ITEMS = [
  { id: 'off', label: 'Rename', disabled: true, why: 'Not yet' },
  { id: 'open', label: 'Open', icon: 'folder' },
  { id: 'copy', label: 'Copy' },
  { id: 'end', label: 'End', danger: true },
];

function menu(parts = {}) {
  const one = createMenu({
    doc: document,
    win,
    button: opener,
    label: 'Session actions',
    items: ITEMS,
    onPick: (id) => picked.push(id),
    ...parts,
  });
  made.push(one);
  return one;
}

function popover(parts = {}) {
  const one = createPopover({ doc: document, win, button: opener, label: 'Notifications', ...parts });
  made.push(one);
  return one;
}

const part = (selector) => document.body.querySelector(selector);
const rows = () => document.body.querySelectorAll('[role="menuitem"]');
const row = (label) => rows().find((el) => el.querySelector('.menu-label').textContent === label);
const key = (name, extra = {}) => {
  const event = { type: 'keydown', key: name, bubbles: true, defaultPrevented: false, ...extra };
  (focus.el?.isConnected ? focus.el : document.body).dispatchEvent(event);
  return event;
};
const press = (el) => el.dispatchEvent({ type: 'pointerdown', bubbles: true, button: 0 });
const nothingLeft = () => {
  assert.equal(document.count(), 0);
  assert.equal(win.count('resize'), 0);
  assert.equal(win.watching(), 0);
  assert.equal(part('.layer'), null);
};

test('(+) the button says what it opens, and only while open names it', () => {
  const one = menu();
  assert.equal(opener.getAttribute('aria-haspopup'), 'menu');
  assert.equal(opener.getAttribute('aria-expanded'), 'false');
  assert.equal(opener.getAttribute('aria-controls'), null);
  opener.click();
  const box = part('[role="menu"]');
  assert.equal(one.isOpen(), true);
  assert.equal(box.getAttribute('aria-label'), 'Session actions');
  assert.equal(opener.getAttribute('aria-expanded'), 'true');
  assert.equal(opener.getAttribute('aria-controls'), box.getAttribute('id'));
  one.close();
  assert.equal(opener.getAttribute('aria-expanded'), 'false');
  assert.equal(opener.getAttribute('aria-controls'), null);
  nothingLeft();
});

test('(+) an outside press, Esc, resize and a pick close and give the focus back', () => {
  const one = menu();
  const closers = {
    Escape: () => key('Escape'),
    resize: () => win.emit('resize'),
    pick: () => row('Open').click(),
    'second press': () => {
      press(opener);
      opener.click();
    },
  };
  for (const [name, close] of Object.entries(closers)) {
    one.open();
    close();
    assert.equal(one.isOpen(), false, name);
    assert.equal(focus.el, opener, name);
    nothingLeft();
  }
  assert.deepEqual(picked, ['open']);
});

test('(+) the pick sees the focus already back on the button', () => {
  let seen;
  menu({
    onPick: () => {
      seen = [focus.el, part('.layer')];
    },
  }).open();
  row('Copy').click();
  assert.deepEqual(seen, [opener, null]);
});

test('(−) an outside press keeps the focus where the person pressed', () => {
  const one = menu();
  one.open();
  outside.focus();
  press(outside);
  assert.equal(one.isOpen(), false);
  assert.equal(focus.el, outside);
  nothingLeft();
});

test('(−) a press inside the menu does not close it', () => {
  const one = menu();
  one.open();
  press(row('Open'));
  assert.equal(one.isOpen(), true);
});

test('(−) a disabled item is not picked and says why', () => {
  const one = menu();
  one.open();
  const off = row('Rename');
  off.click();
  assert.deepEqual(picked, []);
  assert.equal(one.isOpen(), true);
  assert.equal(off.getAttribute('aria-disabled'), 'true');
  assert.equal(off.disabled, false, 'the arrow keys reach it');
  const why = off.querySelector('.why');
  assert.equal(why.textContent, 'Not yet');
  assert.equal(off.getAttribute('aria-describedby'), why.getAttribute('id'));
  assert.equal(off.getAttribute('aria-label'), 'Rename');
  assert.equal(row('Open').querySelector('.why'), null);
  assert.equal(row('End').matches('.menu-danger'), true);
});

test('(+) keys move and wrap', () => {
  menu().open();
  assert.equal(focus.el, row('Open'), 'the first enabled item');
  const steps = [
    ['ArrowDown', 'Copy'],
    ['ArrowDown', 'End'],
    ['ArrowDown', 'Rename'],
    ['ArrowUp', 'End'],
    ['Home', 'Rename'],
    ['End', 'End'],
    ['o', 'Open'],
    ['E', 'End'],
  ];
  for (const [name, label] of steps) {
    const event = key(name);
    assert.equal(focus.el, row(label), name);
    assert.equal(event.defaultPrevented, true, name);
  }
});

test('(+) a repeated first letter goes through the items that start with it', () => {
  menu({ items: ['Start', 'Stop', 'Share'].map((label) => ({ id: label, label })) }).open();
  for (const label of ['Stop', 'Share', 'Start']) {
    key('s');
    assert.equal(focus.el, row(label));
  }
});

test('(−) a letter with Ctrl or while composing moves nothing', () => {
  menu().open();
  for (const extra of [{ ctrlKey: true }, { metaKey: true }, { altKey: true }, { isComposing: true }]) {
    const event = key('c', extra);
    assert.equal(focus.el, row('Open'));
    assert.equal(event.defaultPrevented, false);
  }
  key('q');
  assert.equal(focus.el, row('Open'));
});

test('(+) Tab closes the menu from the button, so the browser moves on from there', () => {
  const one = menu();
  one.open();
  const event = key('Tab');
  assert.equal(one.isOpen(), false);
  assert.equal(focus.el, opener);
  assert.equal(event.defaultPrevented, false);
});

/** A key sent to the key listeners of `doc` itself, which needs no global document. */
function keyOf(doc, name, target) {
  const event = { type: 'keydown', key: name, target, defaultPrevented: false };
  event.preventDefault = () => {
    event.defaultPrevented = true;
  };
  for (const listener of doc.listening('keydown', true)) listener(event);
  return event;
}

test('(+) a layer reads the focus of its own doc, with no global document', () => {
  const doc = document;
  // Building the box needs the global one; the keys must not.
  const without = (fn) => {
    globalThis.document = undefined;
    try {
      return fn();
    } finally {
      globalThis.document = doc;
    }
  };
  const one = menu();
  one.open();
  assert.equal(without(() => keyOf(doc, 'ArrowDown', focus.el)).defaultPrevented, true);
  one.close();
  const two = popover({ render: () => h('button', null, 'Only') });
  two.open();
  without(() => keyOf(doc, 'Tab', focus.el));
  assert.equal(two.isOpen(), false);
});

test('(−) a button that is off opens nothing', () => {
  opener.setAttribute('aria-disabled', 'true');
  const one = menu();
  opener.click();
  one.open();
  assert.equal(one.isOpen(), false);
});

test('(+) destroy takes the listeners and the button names with it', () => {
  const one = menu();
  one.open();
  one.destroy();
  nothingLeft();
  for (const name of ['aria-haspopup', 'aria-expanded', 'aria-controls']) assert.equal(opener.getAttribute(name), null);
  opener.click();
  assert.equal(part('.layer'), null);
});

test('(+) a menu in a dialog is inside it, else in the body', async () => {
  const inside = button({ label: 'More' });
  const dialog = openDialog({ doc: document, title: 'Settings', body: inside });
  menu({ button: inside }).open();
  assert.equal(part('.layer').parent, dialog.el);
  made[0].close();
  menu().open();
  assert.equal(part('.layer').parent, document.body);
  dialog.close();
});

test('(+) Esc closes the menu and leaves the dialog open', () => {
  const inside = button({ label: 'More' });
  const dialog = openDialog({ doc: document, title: 'Settings', body: inside });
  const one = menu({ button: inside });
  one.open();
  const event = key('Escape');
  assert.equal(one.isOpen(), false);
  assert.equal(dialog.el.open, true);
  assert.deepEqual([event.defaultPrevented, event.stopped], [true, true], 'the dialog gets no cancel');
  assert.equal(focus.el, inside);
  const second = key('Escape');
  assert.equal(second.defaultPrevented, false, 'now the dialog takes it');
  dialog.close();
});

test('(−) a layer under a dialog leaves Esc to the dialog', () => {
  const one = popover({ render: () => 'Text' });
  one.open();
  const dialog = openDialog({ doc: document, title: 'Sure?' });
  const event = key('Escape');
  assert.equal(event.defaultPrevented, false);
  assert.equal(one.isOpen(), true);
  dialog.close();
});

test('(+) a menu over a popover: Esc and a press in the menu leave the popover', () => {
  const more = button({ label: 'More' });
  const below = popover({ render: () => more });
  below.open();
  const above = menu({ button: more });
  above.open();
  press(row('Open'));
  assert.equal(below.isOpen(), true);
  key('Escape');
  assert.deepEqual([above.isOpen(), below.isOpen()], [false, true]);
  key('Escape');
  assert.equal(below.isOpen(), false);
  nothingLeft();
});

test('(+) a popover is a dialog that is not modal, with focus on its first control', () => {
  const all = button({ label: 'Mark all read' });
  const last = h('a', { href: '#/notifications' }, 'All');
  const one = popover({ render: () => [h('h2', null, 'Notifications'), all, last] });
  one.open();
  const box = part('[role="dialog"]');
  assert.equal(box.tag, 'div');
  assert.equal(box.getAttribute('aria-label'), 'Notifications');
  assert.equal(opener.getAttribute('aria-haspopup'), 'dialog');
  assert.equal(focus.el, all);
  assert.equal(key('Tab').defaultPrevented, false);
  assert.equal(one.isOpen(), true, 'Tab moves inside it');
  last.focus();
  assert.equal(key('Tab').defaultPrevented, false);
  assert.deepEqual([one.isOpen(), focus.el], [false, opener]);
  one.open();
  const back = key('Tab', { shiftKey: true });
  assert.deepEqual([one.isOpen(), focus.el, back.defaultPrevented], [false, opener, true]);
  nothingLeft();
});

test('(+) a popover without a control takes focus itself, and its render may close it', () => {
  let close;
  const one = popover({
    render: (layer) => {
      close = layer.close;
      return 'Nothing here';
    },
  });
  one.open();
  assert.equal(focus.el, part('[role="dialog"]'));
  close();
  assert.equal(one.isOpen(), false);
  one.open();
  key('Tab');
  assert.equal(one.isOpen(), false);
});

/** An open popover with two buttons. */
function twoButtons() {
  const first = button({ label: 'First' });
  const last = button({ label: 'Last' });
  const one = popover({ render: () => [first, last] });
  one.open();
  return { one, first, last };
}

const focusOut = (el, to) => el.dispatchEvent({ type: 'focusout', bubbles: true, relatedTarget: to });

test('(+) Shift+Tab on the popover box itself leaves like Shift+Tab on the first control', () => {
  const { one } = twoButtons();
  part('[role="dialog"]').focus();
  assert.equal(key('Tab').defaultPrevented, false, 'forward goes into the box');
  assert.equal(one.isOpen(), true);
  const back = key('Tab', { shiftKey: true });
  assert.deepEqual([one.isOpen(), focus.el, back.defaultPrevented], [false, opener, true]);
  nothingLeft();
});

test('(+) a menu on the last control, then Tab past the popover, closes the popover too', () => {
  const { one, last } = twoButtons();
  const above = menu({ button: last });
  above.open();
  key('Tab');
  assert.deepEqual([above.isOpen(), one.isOpen(), focus.el], [false, true, last]);
  // The fake has no tab order: this is the browser going on from the button.
  outside.focus();
  assert.deepEqual([one.isOpen(), focus.el], [false, outside]);
  nothingLeft();
});

test('(−) focus that goes nowhere, to the button or within the popover closes nothing', () => {
  const { one, first, last } = twoButtons();
  focusOut(first, null);
  last.focus();
  opener.focus();
  assert.equal(one.isOpen(), true);
});

test('(+) a press on the button closes a popover also when the focus first goes to what holds the button', () => {
  // WebKit on macOS gives a pressed button's focus to its nearest focusable ancestor.
  const main = h('main', { tabindex: -1 }, opener);
  document.body.append(main);
  const { one, first } = twoButtons();
  assert.equal(focus.el, first);
  main.focus();
  opener.click();
  assert.equal(one.isOpen(), false);
  nothingLeft();
});

test('(+) a resize leaves the focus on its control in a dialog opened from the popover', () => {
  const { one, last } = twoButtons();
  const control = button({ label: 'Save' });
  const dialog = openDialog({ doc: document, title: 'Rename', body: control, opener: last });
  control.focus();
  win.emit('resize');
  assert.equal(one.isOpen(), false);
  assert.equal(focus.el, control);
  dialog.close();
});

test('(−) a menu or a dialog opened from inside the popover keeps it open', () => {
  const { one, last } = twoButtons();
  const above = menu({ button: last });
  above.open();
  assert.deepEqual([above.isOpen(), one.isOpen()], [true, true]);
  above.close();
  const dialog = openDialog({ doc: document, title: 'Rename', opener: last });
  assert.equal(one.isOpen(), true);
  dialog.close();
  assert.deepEqual([one.isOpen(), focus.el], [true, last]);
});

test('(−) a render that throws leaves a working button and no layer', () => {
  let broken = true;
  const one = popover({
    render: () => {
      if (broken) throw new Error('boom');
      return 'Fine';
    },
  });
  assert.throws(() => one.open(), /boom/);
  assert.deepEqual([one.isOpen(), opener.getAttribute('aria-expanded')], [false, 'false']);
  nothingLeft();
  one.close();
  broken = false;
  opener.click();
  assert.equal(one.isOpen(), true);
  opener.click();
  nothingLeft();
});

test('(−) a render that closes leaves a working button and no layer', () => {
  let empty = true;
  const one = popover({
    render: (layer) => {
      if (empty) layer.close();
      return 'Text';
    },
  });
  opener.focus();
  opener.click();
  assert.deepEqual([one.isOpen(), focus.el, opener.getAttribute('aria-expanded')], [false, opener, 'false']);
  nothingLeft();
  empty = false;
  opener.click();
  assert.equal(one.isOpen(), true);
  one.close();
  nothingLeft();
});

test('(+) the box goes where place says, through CSSOM', () => {
  opener.rect = { x: 660, y: 100, width: 40, height: 30 };
  const append = document.body.append;
  document.body.append = function sized(node) {
    node.rect = { x: 0, y: 0, width: 200, height: 100 };
    append.call(this, node);
  };
  menu().open();
  document.body.append = append;
  const { props } = part('.layer').style;
  const place = [props.left, props.top, props['max-width'], props['max-height']];
  assert.deepEqual(place, ['500px', '136px', '1008px', '624px']);
  assert.equal(part('.layer').getAttribute('style'), null);
});

test('(+) a layer whose button leaves the page closes', () => {
  const one = menu();
  one.open();
  opener.remove();
  win.mutate();
  assert.equal(one.isOpen(), false);
  assert.equal(focus.el, heading);
  nothingLeft();
});

test('(+) a menu whose button is redrawn in a dialog leaves the focus in the dialog', () => {
  const inside = button({ label: 'More' });
  const dialog = openDialog({ doc: document, title: 'Settings', body: inside });
  const one = menu({ button: inside });
  one.open();
  const body = dialog.el.querySelector('.dialog-body');
  inside.remove();
  body.append(button({ label: 'More' }));
  win.mutate();
  assert.equal(one.isOpen(), false);
  assert.equal(focus.el, dialog.el.querySelector('.dialog-title'));
  dialog.close();
});

test('(+) an opener inside a closed menu gives the focus to its button', () => {
  const one = menu();
  one.open();
  const item = row('Open');
  one.close();
  outside.focus();
  returnFocus({ doc: document, opener: item });
  assert.equal(focus.el, opener);
});

test('(+) a dialog opened from a menu gives the focus back to the button', () => {
  let dialog;
  menu({
    onPick: () => {
      dialog = openDialog({ doc: document, title: 'Rename', opener: focus.el });
    },
  }).open();
  row('Open').click();
  dialog.close();
  assert.equal(focus.el, opener);
});

test('(+) a dialog opened from a closing dialog gives the focus to the first opener', () => {
  for (const order of ['close first', 'open first']) {
    const next = button({ label: 'Next' });
    const first = openDialog({ doc: document, title: 'First', body: next, opener });
    if (order === 'close first') first.close();
    const second = openDialog({ doc: document, title: 'Second', opener: next });
    const inside = focus.el;
    if (order === 'open first') {
      first.close();
      assert.equal(focus.el, inside, 'the closing dialog does not pull the focus out');
    }
    second.close();
    assert.equal(focus.el, opener, order);
  }
});

test('(−) a gone opener gives the focus to the heading', () => {
  const item = h('button', null, 'x');
  returnFocus({ doc: document, opener: item });
  assert.equal(focus.el, heading);
  assert.equal(heading.getAttribute('tabindex'), '-1');
  const hidden = h('div', { hidden: true }, item);
  document.body.append(hidden);
  outside.focus();
  returnFocus({ doc: document, opener: item });
  assert.equal(focus.el, heading, 'a hidden opener is not used');
});

test('(+) items are at least 24 px high, names are cut and a reason wraps', () => {
  const style = (selector) => styleOfSheet('overlay.css', selector);
  assert.ok(Number.parseInt(style('.menu-item')['min-height'], 10) >= 24);
  assert.equal(style('.menu-label')['text-overflow'], 'ellipsis');
  assert.equal(style('.menu-label').overflow, 'hidden');
  assert.equal(style('.menu-item .why')['white-space'], 'normal');
});
