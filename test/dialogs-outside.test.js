// 0.6.0 (DLG, request 2): a click outside a dialog closes it, or asks first while it holds unsaved typing. Design: design-060-uireq.md
// section 2. The browser is exercised by hand (headless Chrome with a real mouse, see the task report); here the real helper
// (public/dom.js wireOutsideClose / setDirtyCheck) runs against a small fake dialog built on test/fake-dom.js, and the markup, the
// stylesheet and the page sources are read as text. Names and ids are synthetic.
import { test, describe, before, after, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
import { El, installDom, focus } from './fake-dom.js';
import * as dom from '../public/dom.js';
import * as ui from '../public/ui.js';
import { ROLES, CUSTOM } from '../public/models-ui.js';

// a named import would fail the whole file when the helper is missing; this way each case fails on its own
const { wireOutsideClose, setDirtyCheck } = dom;

const PUBLIC = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public');
const read = (f) => fs.readFileSync(path.join(PUBLIC, f), 'utf8');
const code = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|\s)\/\/.*$/gm, '$1');
const INDEX = read('index.html');
const SESSION = read('session.html');
const APP_CSS = code(read('app.css'));

// ---- a small fake dialog ------------------------------------------------------------------------------------------------------------

const RECT = { left: 100, top: 100, right: 500, bottom: 400 };
const OUT = { clientX: 20, clientY: 20 }; // on the backdrop
const IN = { clientX: 300, clientY: 250 }; // inside the dialog's box
const cls = (n) => n.className.split(' ');

/** The selectors the helper uses; anything else throws, so a new one cannot slip by unseen. */
function matches(n, sel) {
  if (sel === '.menu:not([hidden])') return cls(n).includes('menu') && !n.hidden;
  if (sel === '.dlg-ask') return cls(n).includes('dlg-ask');
  if (sel === 'h2') return n.tag === 'h2';
  const a = /^\[data-ask="(\w+)"\]$/.exec(sel);
  if (a) return n.attrs['data-ask'] === a[1];
  throw new Error(`the fake does not know the selector ${sel}`);
}

class FEl extends El {
  contains(n) {
    for (let x = n; x; x = x.parent) if (x === this) return true;
    return false;
  }

  querySelector(sel) { return this.all((n) => matches(n, sel))[0] ?? null; }
}

class Dlg extends FEl {
  constructor(id) {
    super('dialog');
    this.attrs.id = id;
    this.rect = { ...RECT };
  }

  getBoundingClientRect() { return { ...this.rect, width: this.rect.right - this.rect.left, height: this.rect.bottom - this.rect.top }; }

  /** As the browser: the listeners run, and the answer is false when one of them cancelled the event. */
  dispatchEvent(ev) { return !this.fire(ev.type, { cancelable: ev.cancelable }).defaultPrevented; }
}

const node = (tag, props = {}) => Object.assign(new FEl(tag), props);

/**
 * A dialog with a heading, a text field, a hidden menu and, for `ask`, the ask bar. `opener` is the button outside it that has the
 * focus when it opens; the fixture's `close` listener gives the focus back to it, as ui.js restoreFocus does. `log` records the order
 * of the `cancel` and `close` events.
 */
function dialog({ mode = 'close', id = 'dlg-t', bar = mode === 'ask' } = {}) {
  const d = new Dlg(id);
  if (mode) d.setAttribute('data-outside', mode);
  const opener = node('button');
  const heading = node('h2');
  const field = node('textarea');
  const menu = node('ul', { className: 'menu', hidden: true });
  const item = node('button');
  menu.append(item);
  d.append(heading, field, menu);
  let keep = null;
  let discard = null;
  let ask = null;
  if (bar) {
    keep = node('button');
    keep.setAttribute('data-ask', 'keep');
    discard = node('button');
    discard.setAttribute('data-ask', 'discard');
    ask = node('div', { className: 'dlg-ask', hidden: true });
    ask.append(node('p'), node('span', { className: 'dlg-ask-acts' }));
    ask.kids[1].append(keep, discard);
    d.append(ask);
  }
  const log = [];
  d.addEventListener('cancel', () => log.push('cancel'));
  d.addEventListener('close', () => { log.push('close'); opener.focus(); });
  opener.focus();
  d.showModal();
  return { d, opener, heading, field, menu, item, ask, keep, discard, log };
}

/** A primary click on the backdrop as the browser delivers it: pointerdown, then click, the target the dialog itself. */
function click(d, at = OUT, over = {}) {
  d.fire('pointerdown', { target: d, button: 0, ...at, ...over });
  d.fire('click', { target: d, button: 0, ...at, ...over });
}
/** Esc: `cancel` first, and the dialog closes unless something vetoed it. */
function esc(d) {
  if (!d.fire('cancel', { cancelable: true }).defaultPrevented) d.close();
}

let restore;
before(() => {
  restore = installDom();
  Object.defineProperty(globalThis.document, 'activeElement', { get: () => focus.el, configurable: true });
});
after(() => restore());
beforeEach(() => { focus.el = null; });

// ---- close mode -----------------------------------------------------------------------------------------------------------------

describe('wireOutsideClose: close mode', () => {
  test('(+) a primary click that goes down and up on the backdrop outside the box closes the dialog and runs its close listeners (focus back to the opener)', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    t.field.focus();
    click(t.d);
    assert.equal(t.d.open, false);
    assert.deepEqual(t.log, ['cancel', 'close']);
    assert.equal(focus.el, t.opener);
  });

  test('(+) every side of the box: a point 1 px outside closes, the box\'s first and last pixel (its own border) does not', () => {
    const outside = [[RECT.left - 1, 250], [RECT.right, 250], [300, RECT.top - 1], [300, RECT.bottom]];
    const inside = [[RECT.left, 250], [RECT.right - 1, 250], [300, RECT.top], [300, RECT.bottom - 1]];
    for (const [x, y] of outside) {
      const t = dialog();
      wireOutsideClose(t.d);
      click(t.d, { clientX: x, clientY: y });
      assert.equal(t.d.open, false, `${x},${y} is outside`);
    }
    for (const [x, y] of inside) {
      const t = dialog();
      wireOutsideClose(t.d);
      click(t.d, { clientX: x, clientY: y });
      assert.equal(t.d.open, true, `${x},${y} is on the border`);
      assert.deepEqual(t.log, [], `${x},${y}: no cancel either`);
    }
  });

  test('(−) the right or the middle button never closes, down or up', () => {
    for (const button of [1, 2]) {
      const t = dialog();
      wireOutsideClose(t.d);
      click(t.d, OUT, { button });
      assert.equal(t.d.open, true, `button ${button}`);
      assert.deepEqual(t.log, []);
    }
    const t = dialog();
    wireOutsideClose(t.d);
    t.d.fire('pointerdown', { target: t.d, button: 2, ...OUT });
    t.d.fire('click', { target: t.d, button: 0, ...OUT }); // a primary click that did not begin as one
    assert.equal(t.d.open, true);
  });

  test('(−) a click at a point inside the box whose target is the dialog (the border) does nothing', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    click(t.d, { clientX: RECT.left, clientY: 250 });
    assert.equal(t.d.open, true);
    assert.deepEqual(t.log, []);
  });

  test('(−) a press on a child that is released on the backdrop (a text selection dragged out) does nothing; a real backdrop click after it still works', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    t.d.fire('pointerdown', { target: t.field, button: 0, ...IN });
    t.d.fire('click', { target: t.d, button: 0, ...OUT }); // the browser reports the common ancestor
    assert.equal(t.d.open, true);
    assert.deepEqual(t.log, []);
    click(t.d);
    assert.equal(t.d.open, false);
  });

  test('(−) a press on the backdrop that is released inside the box does nothing', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    t.d.fire('pointerdown', { target: t.d, button: 0, ...OUT });
    t.d.fire('click', { target: t.d, button: 0, ...IN });
    assert.equal(t.d.open, true);
    assert.deepEqual(t.log, []);
  });

  test('(−) a click with no press before it (a script\'s dialog.click(), or a press that was cancelled) never closes; the press is used up by one click', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    t.d.fire('click', { target: t.d, button: 0, ...OUT });
    assert.equal(t.d.open, true);
    click(t.d, OUT);
    assert.equal(t.d.open, false);
    const u = dialog();
    wireOutsideClose(u.d);
    u.d.fire('pointerdown', { target: u.d, button: 0, ...OUT });
    u.d.fire('click', { target: u.field, button: 0, ...IN }); // the press ended on a child: its click is not the dialog's
    u.d.fire('click', { target: u.d, button: 0, ...OUT }); // a later click with no press of its own
    assert.equal(u.d.open, true);
  });

  test('(−) a click with no coordinates (a keyboard or a synthetic one) never closes', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    t.d.fire('pointerdown', { target: t.d, button: 0 });
    t.d.fire('click', { target: t.d, button: 0 });
    assert.equal(t.d.open, true);
  });

  test('(−) data-busy set: nothing closes and no cancel fires; once the write is done the same click closes', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    t.d.dataset.busy = '1';
    click(t.d);
    assert.equal(t.d.open, true);
    assert.deepEqual(t.log, []);
    delete t.d.dataset.busy;
    click(t.d);
    assert.equal(t.d.open, false);
  });

  test('(−) a menu open inside the dialog at the press: the dialog stays (the click only closes the menu); with the menu closed it closes', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    t.menu.hidden = false;
    t.d.fire('pointerdown', { target: t.d, button: 0, ...OUT });
    t.menu.hidden = true; // initMenus closes it on the same click
    t.d.fire('click', { target: t.d, button: 0, ...OUT });
    assert.equal(t.d.open, true);
    assert.deepEqual(t.log, []);
    click(t.d);
    assert.equal(t.d.open, false);
  });

  test('(+) the outside click fires the dialog\'s cancel listeners first, then closes; (−) a listener that cancels it (end-dialog.js while ending) keeps the dialog open', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    click(t.d);
    assert.deepEqual(t.log, ['cancel', 'close']);
    const v = dialog();
    let ending = true;
    v.d.addEventListener('cancel', (e) => { if (ending) e.preventDefault(); });
    wireOutsideClose(v.d);
    click(v.d);
    assert.equal(v.d.open, true);
    assert.deepEqual(v.log, ['cancel']);
    ending = false;
    click(v.d);
    assert.equal(v.d.open, false);
  });

  test('(−) a dialog with no data-outside, or an unknown value, is not wired: a backdrop click does nothing', () => {
    for (const mode of [null, '', 'none', 'CLOSE']) {
      const t = dialog({ mode });
      wireOutsideClose(t.d);
      click(t.d);
      assert.equal(t.d.open, true, String(mode));
    }
  });

  test('(−) wired twice it still closes once (one cancel, one close)', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    wireOutsideClose(t.d);
    click(t.d);
    assert.deepEqual(t.log, ['cancel', 'close']);
  });

  test('(+) a dialog that opens again is wired as before: the press state of the first opening does not leak into the second', () => {
    const t = dialog();
    wireOutsideClose(t.d);
    t.d.fire('pointerdown', { target: t.d, button: 0, ...OUT });
    t.d.close();
    t.d.showModal();
    t.d.fire('click', { target: t.d, button: 0, ...OUT }); // no press in this opening
    assert.equal(t.d.open, true);
  });
});

// ---- ask mode -------------------------------------------------------------------------------------------------------------------

describe('wireOutsideClose: ask mode', () => {
  const asking = (dirty = true) => {
    const t = dialog({ mode: 'ask' });
    setDirtyCheck(t.d, () => dirty);
    wireOutsideClose(t.d);
    return t;
  };

  test('(+) dirty: the ask bar shows, Keep editing has the focus, the dialog stays and no cancel fires', () => {
    const t = asking();
    t.field.focus();
    click(t.d);
    assert.equal(t.ask.hidden, false);
    assert.equal(focus.el, t.keep);
    assert.equal(t.d.open, true);
    assert.deepEqual(t.log, []);
  });

  test('(+) Discard closes the dialog as Esc would (cancel, then close) and the bar is hidden again', () => {
    const t = asking();
    click(t.d);
    t.discard.click();
    assert.equal(t.d.open, false);
    assert.deepEqual(t.log, ['cancel', 'close']);
    assert.equal(t.ask.hidden, true);
    assert.equal(focus.el, t.opener);
  });

  test('(+) Keep editing hides the bar and puts the focus back on the control that had it when the user pressed', () => {
    const t = asking();
    t.field.focus();
    click(t.d);
    t.keep.click();
    assert.equal(t.ask.hidden, true);
    assert.equal(t.d.open, true);
    assert.equal(focus.el, t.field);
  });

  test('(+) with no control of the dialog focused at the press, Keep editing gives the focus to the dialog\'s heading', () => {
    const t = asking();
    click(t.d); // the opener (outside the dialog) has the focus
    t.keep.click();
    assert.equal(focus.el, t.heading);
  });

  test('(+) the control to return to is read at each press: an earlier round\'s control is not used when the focus was outside this time', () => {
    const t = asking();
    t.field.focus();
    click(t.d);
    t.keep.click();
    t.opener.focus();
    click(t.d);
    t.keep.click();
    assert.equal(focus.el, t.heading);
  });

  test('(+) Esc while the bar shows is Keep editing (the dialog stays, the bar hides); a second Esc closes', () => {
    const t = asking();
    t.field.focus();
    click(t.d);
    const first = t.d.fire('cancel', { cancelable: true });
    assert.equal(first.defaultPrevented, true);
    assert.equal(t.ask.hidden, true);
    assert.equal(focus.el, t.field);
    t.log.length = 0;
    esc(t.d);
    assert.equal(t.d.open, false);
    assert.deepEqual(t.log, ['cancel', 'close']);
  });

  test('(+) Esc with no bar showing closes the dialog without asking, as today', () => {
    const t = asking();
    esc(t.d);
    assert.equal(t.d.open, false);
  });

  test('(+) focus moving to a control of the dialog outside the bar hides the bar; focus on the bar\'s own buttons does not', () => {
    const t = asking();
    click(t.d);
    t.d.fire('focusin', { target: t.discard });
    assert.equal(t.ask.hidden, false);
    t.d.fire('focusin', { target: t.keep });
    assert.equal(t.ask.hidden, false);
    t.d.fire('focusin', { target: t.field });
    assert.equal(t.ask.hidden, true);
    assert.equal(t.d.open, true);
  });

  test('(+) a second outside click while the bar shows: the bar stays and Keep editing takes the focus again', () => {
    const t = asking();
    click(t.d);
    t.discard.focus();
    click(t.d);
    assert.equal(t.ask.hidden, false);
    assert.equal(focus.el, t.keep);
    assert.equal(t.d.open, true);
  });

  test('(−) not dirty: closes at once, no bar', () => {
    const t = asking(false);
    click(t.d);
    assert.equal(t.d.open, false);
    assert.equal(t.ask.hidden, true);
    assert.deepEqual(t.log, ['cancel', 'close']);
  });

  test('(+) the check is asked at the click: typing after the dialog opened makes it dirty, undoing it makes it clean again', () => {
    const t = dialog({ mode: 'ask' });
    let text = '';
    setDirtyCheck(t.d, () => text !== '');
    wireOutsideClose(t.d);
    text = 'a brief';
    click(t.d);
    assert.equal(t.ask.hidden, false);
    t.keep.click();
    text = '';
    click(t.d);
    assert.equal(t.d.open, false);
  });

  test('(−) ask mode with no registered check never closes (fail safe) and shows no bar', () => {
    const t = dialog({ mode: 'ask' });
    wireOutsideClose(t.d);
    click(t.d);
    assert.equal(t.d.open, true);
    assert.equal(t.ask.hidden, true);
    assert.deepEqual(t.log, []);
    setDirtyCheck(t.d, () => false); // registered after wiring: it counts from then on
    click(t.d);
    assert.equal(t.d.open, false);
  });

  test('(−) ask mode with no bar in the markup never closes either', () => {
    const t = dialog({ mode: 'ask', bar: false });
    setDirtyCheck(t.d, () => true);
    wireOutsideClose(t.d);
    click(t.d);
    assert.equal(t.d.open, true);
    assert.deepEqual(t.log, []);
  });

  test('(−) busy: no bar and nothing closes; a Discard pressed while a write is on its way does nothing', () => {
    const t = asking();
    t.d.dataset.busy = '1';
    click(t.d);
    assert.equal(t.ask.hidden, true);
    delete t.d.dataset.busy;
    click(t.d);
    t.d.dataset.busy = '1';
    t.discard.click();
    assert.equal(t.d.open, true);
    assert.deepEqual(t.log, []);
  });

  test('(−) a drag out, a border click and the right button ask nothing', () => {
    const t = asking();
    t.d.fire('pointerdown', { target: t.field, button: 0, ...IN });
    t.d.fire('click', { target: t.d, button: 0, ...OUT });
    click(t.d, { clientX: RECT.left, clientY: 250 });
    click(t.d, OUT, { button: 2 });
    assert.equal(t.ask.hidden, true);
    assert.equal(t.d.open, true);
  });

  test('(+) the bar is hidden again when the dialog closes any other way, so the next opening starts clean', () => {
    const t = asking();
    click(t.d);
    assert.equal(t.ask.hidden, false);
    t.d.close();
    assert.equal(t.ask.hidden, true);
  });
});

// ---- the markup -----------------------------------------------------------------------------------------------------------------

const dialogsOf = (html) => [...html.matchAll(/<dialog\b([^>]*)>([\s\S]*?)<\/dialog>/g)].map((m) => ({
  id: /\bid="([^"]+)"/.exec(m[1])?.[1], mode: /\bdata-outside="([^"]*)"/.exec(m[1])?.[1], open: m[1], inner: m[2],
}));

describe('the markup: every dialog says what an outside click does', () => {
  const INDEX_MODES = {
    'dlg-ps-item': 'ask', 'dlg-setup': 'close', 'dlg-spawn': 'ask', 'dlg-rules': 'close', 'dlg-plugins': 'close', 'dlg-models': 'ask',
    'dlg-confirm': 'close', 'dlg-removed': 'close', 'end-dlg': 'close', 'kbd-dlg': 'close', 'dlg-report': 'close',
  };
  const SESSION_MODES = { 'end-dlg': 'close', 'clear-dlg': 'close', 'subs-dlg': 'close', 'img-dlg': 'close', 'kbd-dlg': 'close' };

  test('(+) index.html: the 11 dialogs, each with data-outside, the three that ask and the eight that close (design 2.4)', () => {
    const got = Object.fromEntries(dialogsOf(INDEX).map((d) => [d.id, d.mode]));
    assert.deepEqual(got, INDEX_MODES);
  });

  test('(+) session.html: the 5 dialogs, each with data-outside="close"', () => {
    const got = Object.fromEntries(dialogsOf(SESSION).map((d) => [d.id, d.mode]));
    assert.deepEqual(got, SESSION_MODES);
  });

  test('(+) exactly dlg-ps-item, dlg-spawn and dlg-models carry an ask bar: one .dlg-ask each, a labelled group, hidden, with Keep editing and Discard', () => {
    const asks = dialogsOf(INDEX).filter((d) => d.mode === 'ask');
    assert.deepEqual(asks.map((d) => d.id), ['dlg-ps-item', 'dlg-spawn', 'dlg-models']);
    for (const d of asks) {
      const bars = [...d.inner.matchAll(/<div class="dlg-ask"[^>]*>[\s\S]*?<\/div>\s*(?=<|$)/g)]; // 0.6.0 (PSUX, 2b): details has no footer, so its bar ends the dialog (design-060-uireq.md 2.3)
      assert.equal(bars.length, 1, `${d.id}: one ask bar`);
      const bar = bars[0][0];
      const open = /<div class="dlg-ask"[^>]*>/.exec(bar)[0];
      assert.match(open, /\brole="group"/, d.id);
      assert.match(open, /\bhidden\b/, d.id);
      const label = /\baria-labelledby="([^"]+)"/.exec(open)?.[1];
      assert.ok(label, `${d.id}: the bar is labelled`);
      assert.match(bar, new RegExp(`<p id="${label}">`), `${d.id}: the label names the question`);
      assert.match(bar, /Discard the changes you made here\?<\/p>/, d.id);
      assert.match(bar, /<svg class="ic" aria-hidden="true"><use href="#i-warn"\/><\/svg>/, d.id);
      assert.match(bar, /<span class="dlg-ask-acts">/, d.id);
      assert.equal([...bar.matchAll(/<button\b[^>]*\bdata-ask="keep"[^>]*>Keep editing<\/button>/g)].length, 1, `${d.id}: Keep editing`);
      assert.equal([...bar.matchAll(/<button\b[^>]*\bclass="btn danger"[^>]*\bdata-ask="discard"[^>]*>Discard<\/button>|<button\b[^>]*\bdata-ask="discard"[^>]*\bclass="btn danger"[^>]*>Discard<\/button>/g)].length, 1, `${d.id}: Discard`);
      assert.doesNotMatch(bar, /\bdata-close\b/, `${d.id}: no data-close (the document handler would close the dialog)`);
      assert.doesNotMatch(bar, /\bstyle=/, `${d.id}: no inline style`);
    }
  });

  test('(−) no other dialog, on either page, has a .dlg-ask', () => {
    assert.equal([...dialogsOf(INDEX), ...dialogsOf(SESSION)].filter((d) => /dlg-ask/.test(d.inner)).length, 3, 'only the three that ask');
    for (const d of [...dialogsOf(INDEX), ...dialogsOf(SESSION)]) {
      if (d.mode === 'ask') continue;
      assert.doesNotMatch(d.inner, /dlg-ask|data-ask=/, d.id);
    }
    assert.doesNotMatch(SESSION, /dlg-ask/);
  });

  test('(+) the bar sits right above the dialog\'s footer (inside the form for Spawn), and its question ids are unique on the page', () => {
    assert.equal(dialogsOf(INDEX).filter((x) => x.mode === 'ask').length, 3);
    for (const d of dialogsOf(INDEX).filter((x) => x.mode === 'ask')) {
      const ask = d.inner.indexOf('class="dlg-ask"');
      const foot = d.inner.indexOf('class="dlg-foot"');
      if (d.id === 'dlg-ps-item') {
        // 0.6.0 (PSUX, 2b): the details dialog's footer Close is gone (the X is the one close control), so the bar is its last child
        assert.equal(foot, -1, `${d.id}: no footer`);
        assert.ok(ask > 0, `${d.id}: the bar is there`);
        assert.equal(d.inner.slice(d.inner.indexOf('</div>', ask) + '</div>'.length).trim(), '', `${d.id}: nothing follows the bar`);
        continue;
      }
      assert.ok(ask > 0 && foot > ask, `${d.id}: the bar comes before the footer`);
      const between = d.inner.slice(d.inner.indexOf('</div>', ask) + '</div>'.length, foot).replace(/\s+/g, '');
      assert.equal(between, '<div', `${d.id}: nothing but the footer's own opening tag between the bar and the footer`);
    }
    const spawn = dialogsOf(INDEX).find((d) => d.id === 'dlg-spawn');
    assert.ok(spawn.inner.indexOf('class="dlg-ask"') < spawn.inner.indexOf('</form>'), 'Spawn: inside #spawn-form');
    const ids = [...INDEX.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
    assert.equal(new Set(ids).size, ids.length, 'every id on index.html is unique');
  });
});

describe('the stylesheet: the ask bar', () => {
  const rule = (sel) => new RegExp(`(?:^|[}\\s,])${sel.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\s*\\{([^}]*)\\}`, 'm').exec(APP_CSS)?.[1] ?? null;

  test('(+) .dlg-ask is a wrapping band on --idle-soft with a 1 px --line top edge, 10px 16px padding; [hidden] really hides it', () => {
    const r = rule('.dlg-ask');
    assert.ok(r, '.dlg-ask exists');
    assert.match(r, /display:\s*flex/);
    assert.match(r, /flex-wrap:\s*wrap/);
    assert.match(r, /padding:\s*10px 16px/);
    assert.match(r, /border-top:\s*1px solid var\(--line\)/);
    assert.match(r, /background:\s*var\(--idle-soft\)/);
    assert.match(rule('.dlg-ask[hidden]') ?? '', /display:\s*none/, 'display:flex would otherwise beat the hidden attribute');
  });

  test('(+) the question is --text, weight 600, with the icon in --idle; the two buttons are one group pushed right', () => {
    assert.match(rule('.dlg-ask p') ?? '', /color:\s*var\(--text\)/);
    assert.match(rule('.dlg-ask p') ?? '', /font-weight:\s*600/);
    assert.match(rule('.dlg-ask .ic') ?? '', /color:\s*var\(--idle\)/);
    const acts = rule('.dlg-ask-acts') ?? '';
    assert.match(acts, /display:\s*flex/);
    assert.match(acts, /margin-left:\s*auto/);
  });

  test('(−) no new colour or token: only existing custom properties are used by the bar', () => {
    for (const sel of ['.dlg-ask', '.dlg-ask p', '.dlg-ask .ic', '.dlg-ask-acts']) {
      const r = rule(sel);
      assert.ok(r, `${sel} exists`);
      assert.doesNotMatch(r, /#[0-9a-fA-F]{3,8}\b|rgb\(|hsl\(/, sel);
      for (const m of r.matchAll(/var\((--[\w-]+)/g)) assert.ok(new RegExp(`${m[1]}\\s*:`).test(read('tokens.css')), `${sel}: ${m[1]} is an existing token`);
    }
  });
});

// ---- the sources ----------------------------------------------------------------------------------------------------------------

describe('the sources: one helper, no dialog compares the click target with itself any more', () => {
  const BACKDROP = /\b(?:e\.)?target\s*===\s*(?:dlg|dialog|e\.currentTarget|\$\('#dlg-[\w-]+'\))\b|\bdown\s*===\s*dlg\b/;

  test('(−) project.js, app.js, session.js and image-viewer.js have no backdrop handler of their own', () => {
    for (const f of ['project.js', 'app.js', 'session.js', 'image-viewer.js']) {
      const lines = code(read(f)).split('\n');
      const bad = lines.filter((l) => BACKDROP.test(l));
      assert.deepEqual(bad, [], f);
    }
  });

  test('(+) the helper is in dom.js: it listens for pointerdown and click, never writes, and never reads request data', () => {
    const src = code(read('dom.js'));
    assert.match(src, /export function wireOutsideClose\(dlg\)/);
    assert.match(src, /export function setDirtyCheck\(dlg, isDirty\)/);
    const body = src.slice(src.indexOf('export function wireOutsideClose'));
    assert.match(body, /addEventListener\('pointerdown'/);
    assert.match(body, /addEventListener\('click'/);
    assert.doesNotMatch(body.slice(0, body.indexOf('\n}\n') + 3), /appFetch|fetch\(|localStorage|sessionStorage|innerHTML|\.style\b/);
  });

  test('(+) initDialogs wires every dialog that has data-outside, after its own busy check', () => {
    const src = code(read('ui.js'));
    const fn = src.slice(src.indexOf('export function initDialogs()'), src.indexOf('\n}\n', src.indexOf('export function initDialogs()')));
    assert.match(fn, /wireOutsideClose\(dlg\)/);
    assert.match(fn, /data-outside|dataset\.outside/);
    assert.ok(fn.indexOf("'cancel'") < fn.indexOf('wireOutsideClose'), 'the busy check is registered first');
  });

  test('(+) initDialogs, run: a dialog marked data-outside closes on a backdrop click, an unmarked one does not, and a busy one never does', () => {
    const marked = dialog({ id: 'dlg-a' });
    const plain = dialog({ id: 'dlg-b', mode: null });
    const busy = dialog({ id: 'dlg-c' });
    busy.d.dataset.busy = '1';
    const saved = globalThis.document;
    const dlgs = [marked.d, plain.d, busy.d];
    globalThis.document = { ...saved, querySelectorAll: (sel) => (sel === 'dialog' ? dlgs : []), querySelector: () => null, addEventListener() {}, get activeElement() { return focus.el; } };
    try {
      ui.initDialogs();
      for (const t of [marked, plain, busy]) click(t.d);
    } finally {
      globalThis.document = saved;
    }
    assert.equal(marked.d.open, false);
    assert.equal(plain.d.open, true);
    assert.equal(busy.d.open, true);
  });

  test('(+) the session page wires its five dialogs once, in boot, in every mode (a subagent window has a shortcuts dialog too)', () => {
    const src = code(read('session.js'));
    const at = src.indexOf('function wireOutsideDialogs()');
    assert.ok(at >= 0, 'wireOutsideDialogs exists');
    const fn = src.slice(at, src.indexOf('\n}\n', at) + 2);
    const wired = [];
    const ctx = { $: (id) => ({ id }), wireOutsideClose: (d) => wired.push(d.id) };
    vm.runInNewContext(`${fn}\nwireOutsideDialogs();`, ctx);
    assert.deepEqual(wired, ['end-dlg', 'clear-dlg', 'subs-dlg', 'img-dlg', 'kbd-dlg']);
    const boot = src.slice(src.indexOf('function boot()'));
    assert.equal([...boot.matchAll(/wireOutsideDialogs\(\)/g)].length, 1);
    assert.ok(boot.indexOf('wireOutsideDialogs()') < boot.indexOf('if (!SUB) {\n    wireHist();'), 'before the pane-only wiring, so a subagent window has it');
    assert.match(src, /import \{[^}]*\bwireOutsideClose\b[^}]*\} from '\.\/dom\.js'/);
  });

  test('(+) the three ask dialogs register a dirty check, and no other dialog does', () => {
    const reg = [];
    for (const f of ['project.js', 'ps.js', 'app.js', 'session.js', 'settings.js']) {
      for (const m of code(read(f)).matchAll(/setDirtyCheck\(([^,]+),\s*(\w+)\)/g)) reg.push(`${f}:${m[1].trim()}:${m[2]}`);
    }
    assert.deepEqual(reg.sort(), ["project.js:$('#dlg-models'):modelsDirty", "project.js:$('#dlg-spawn'):spawnDirty", 'ps.js:dlg:skillDirty']);
  });

  // 0.6.0 (SF2): the Plugins dialog's panel marks the dialog busy while a row pick saves
  test('(+) openPS hands the Plugins dialog to the panel as busyHost', () => {
    assert.match(declSource(code(read('project.js')), 'function openPS(p)'), /busyHost: \$\('#dlg-plugins'\),/);
  });
});

// ---- the dirty checks -----------------------------------------------------------------------------------------------------------

/** The source of the function or arrow declared by `head`, to its closing brace. */
function declSource(src, head) {
  const at = src.indexOf(head);
  assert.ok(at >= 0, `${head} exists`);
  const open = src.indexOf('{', at + head.length - 1);
  for (let i = open, depth = 0; i < src.length; i++) {
    if (src[i] === '{') depth += 1;
    else if (src[i] === '}' && --depth === 0) return src.slice(at, i + 1);
  }
  throw new Error(`${head} is not closed`);
}
const lineSource = (src, re) => {
  const m = re.exec(src);
  assert.ok(m, `${re} exists`);
  return m[0];
};

describe('the dirty checks', () => {
  const PROJECT = code(read('project.js'));
  const PS = code(read('ps.js'));

  describe('Spawn agent: a brief with text, or a name that is not the one nika filled in', () => {
    const run = ({ brief = '', name = 'builder-1', autoName = 'builder-1', model = '', custom = '', customAtOpen = '' } = {}) => {
      const fields = { '#sp-brief': { value: brief }, '#sp-name': { value: name }, '#sp-model': { value: model }, '#sp-model-custom': { value: custom } };
      const ctx = { $: (s) => fields[s], sp: { autoName, customAtOpen }, CUSTOM };
      return vm.runInNewContext(`${declSource(PROJECT, 'function spawnDirty()')}\nspawnDirty();`, ctx);
    };

    test('(+) a brief with text is dirty; so is a name the user changed', () => {
      assert.equal(run({ brief: 'Write the tests' }), true);
      assert.equal(run({ name: 'builder-7' }), true);
      assert.equal(run({ brief: 'x', name: 'builder-7' }), true);
      assert.equal(run({ name: '' }), true, 'an emptied name is a change too');
    });

    test('(−) the opened sheet untouched is not dirty; a brief of spaces and newlines only is not dirty', () => {
      assert.equal(run(), false);
      assert.equal(run({ brief: '  \n\t ' }), false);
    });

    test('(−) a name that was refilled by a role switch (still the automatic one) is not dirty', () => {
      assert.equal(run({ name: 'lead-1', autoName: 'lead-1' }), false);
    });

    // 0.6.0 (SF/Open question 1): a typed Custom model ID counts as typing; the ID nika filled in at open does not
    test('(+) a Custom model ID typed in the sheet is dirty; a Custom ID with the text nika filled in at open is not', () => {
      assert.equal(run({ model: CUSTOM, custom: 'my-model', customAtOpen: '' }), true, 'typed: dirty');
      assert.equal(run({ model: CUSTOM, custom: 'my-model', customAtOpen: 'my-model' }), false, 'filled by nika at open: clean');
      assert.equal(run({ model: CUSTOM, custom: '  my-model  ', customAtOpen: 'my-model' }), false, 'whitespace around is trimmed');
    });

    test('(−) a typed text while the model select is not Custom (field hidden) is not dirty; Custom with an empty field is not dirty', () => {
      assert.equal(run({ model: 'claude-opus-5-5', custom: 'typed', customAtOpen: '' }), false, 'field hidden: clean');
      assert.equal(run({ model: CUSTOM, custom: '', customAtOpen: '' }), false, 'Custom, empty: clean');
    });
  });

  describe('Models: a draft that differs from what was loaded', () => {
    const run = ({ phase = 'ready', loaded = { orchestrator: null, reasoner: null, builder: null, scout: null }, picks = {}, custom = {} } = {}) => {
      const sels = Object.fromEntries(ROLES.map((r) => [`#md-model-${r}`, { value: picks[r] ?? '' }]));
      const cus = Object.fromEntries(ROLES.map((r) => [`#md-model-${r}-custom`, { value: custom[r] ?? '' }]));
      const ctx = { $: (s) => ({ ...sels, ...cus })[s], ROLES, CUSTOM, md: { phase, loaded } };
      const src = [lineSource(PROJECT, /^const mdSel = .*$/m), lineSource(PROJECT, /^const mdCustom = .*$/m), declSource(PROJECT, 'function mdDraft()'),
        declSource(PROJECT, 'const mdChanged = () =>'), declSource(PROJECT, 'function modelsDirty()')].join('\n');
      return vm.runInNewContext(`${src}\nmodelsDirty();`, ctx);
    };

    test('(+) a role whose pick differs from the loaded value is dirty (a model, the default back, or a Custom ID text)', () => {
      assert.equal(run({ picks: { builder: 'claude-sonnet-5-5' } }), true);
      assert.equal(run({ loaded: { orchestrator: 'claude-opus-5-5', reasoner: null, builder: null, scout: null } }), true, 'the pick went back to the default');
      assert.equal(run({ picks: { scout: CUSTOM }, custom: { scout: ' my-model ' } }), true);
    });

    test('(−) untouched is not dirty; a change put back is not dirty; a Custom ID with the loaded text is not dirty', () => {
      assert.equal(run(), false);
      assert.equal(run({ loaded: { orchestrator: 'claude-opus-5-5', reasoner: null, builder: null, scout: null }, picks: { orchestrator: 'claude-opus-5-5' } }), false);
      assert.equal(run({ loaded: { orchestrator: null, reasoner: null, builder: null, scout: 'my-model' }, picks: { scout: CUSTOM }, custom: { scout: ' my-model ' } }), false);
    });

    test('(−) while the list loads or has failed there is no draft: not dirty, and nothing throws on the missing loaded values', () => {
      assert.equal(run({ phase: 'loading', loaded: null, picks: { builder: 'x' } }), false);
      assert.equal(run({ phase: 'error', loaded: null }), false);
    });
  });

  describe('details: the SKILL.md text differs from the text loaded (or saved last)', () => {
    const run = (editor) => vm.runInNewContext(`${declSource(PS, 'function skillDirty()')}\nskillDirty();`, { item: { editor } });

    test('(+) an edited text is dirty', () => {
      assert.equal(run({ area: { value: 'new text' }, loaded: 'old text' }), true);
      assert.equal(run({ area: { value: '' }, loaded: 'old text' }), true, 'all of it deleted is a change');
    });

    test('(−) the text as loaded, a plugin (no editor) and a skill that cannot be edited are not dirty', () => {
      assert.equal(run({ area: { value: 'same' }, loaded: 'same' }), false);
      assert.equal(run(null), false);
    });
  });
});
