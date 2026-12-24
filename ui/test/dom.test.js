import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { h, safeText, setChildren } from '../src/shared/index.js';
import { El, focus, installDom } from './fake-dom.js';

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());

const tags = (e) => e.childNodes.map((n) => n.tag);

test('(+) text and children become text nodes', () => {
  const e = h('p', { text: '<b>x</b>' });
  assert.equal(e.textContent, '<b>x</b>');
  assert.equal(e.children.length, 0);
});

test('(+) children are flattened, strings and numbers become text and empty values are skipped', () => {
  const span = h('span', null, 'a');
  const e = h('div', null, ['<i>', [span, 0]], null, undefined, false);
  assert.deepEqual(tags(e), ['#text', 'span', '#text']);
  assert.equal(e.textContent, '<i>a0');
});

test('(−) an unknown attribute, style and srcdoc throw', () => {
  for (const k of ['style', 'src', 'srcdoc', 'action', 'formaction', 'xlink:href']) {
    assert.throws(() => h('a', { [k]: 'x' }), new TypeError(`attribute: ${k}`));
  }
});

const HOST_TAGS = 'script style iframe frame object embed base meta link template noscript'.split(' ');

test('(−) a tag that loads or runs something throws, in any case', () => {
  for (const tag of HOST_TAGS.flatMap((t) => [t, t.toUpperCase(), t[0].toUpperCase() + t.slice(1)])) {
    assert.throws(() => h(tag, { text: 'x' }), new TypeError(`tag: ${tag}`), tag);
  }
});

test('(−) a tag that is not a lower-case name throws', () => {
  for (const tag of ['', 'a b', 'svg:path', 'x-y', '1p', 'P', '<p>', 'p\n', ['p'], null, undefined]) {
    assert.throws(() => h(tag, null), new TypeError(`tag: ${tag}`), String(tag));
  }
});

test('(+) an ordinary tag is built', () => {
  for (const tag of ['p', 'h1', 'svg', 'path', 'dialog']) assert.equal(h(tag, null).tag, tag);
});

test('(−) a name that only looks allowed throws, also without a value', () => {
  for (const k of ['constructor', '__proto__', 'toString', 'aria-', 'data-', 'on', 'Class', 'onClick', 'innerText']) {
    assert.throws(() => h('a', Object.fromEntries([[k, 'x']])), new TypeError(`attribute: ${k}`));
  }
  assert.throws(() => h('a', { style: undefined }), new TypeError('attribute: style'));
});

test('(+) every attribute of the fixed set, aria-* and data-* are set', () => {
  const plain = 'id role type name value title for scope tabindex placeholder autocomplete spellcheck';
  const other = 'maxlength min max step lang viewBox d fill stroke width height aria-label data-fk';
  const names = `${plain} ${other}`.split(' ');
  const e = h('input', Object.fromEntries(names.map((n) => [n, 'v'])));
  for (const n of names) assert.equal(e.getAttribute(n), 'v', n);
});

test('(+) class, text and a function handler work; a missing handler is skipped', () => {
  let clicks = 0;
  const e = h('button', { class: 'a b', text: 'go', onclick: () => clicks++, onkeydown: null });
  e.click();
  assert.equal(e.className, 'a b');
  assert.equal(e.textContent, 'go');
  assert.equal(clicks, 1);
  assert.equal(e.listeners.keydown, undefined);
});

test('(−) a string event handler throws', () => {
  assert.throws(() => h('a', { onclick: 'x()' }), TypeError);
});

const BOOLEAN = ['disabled', 'hidden', 'checked', 'open', 'selected'];

test('(+) a boolean attribute is set for true', () => {
  for (const k of BOOLEAN) assert.equal(h('input', { [k]: true }).getAttribute(k), '', k);
});

test('(+) a boolean attribute is left out for false, null and undefined', () => {
  for (const k of BOOLEAN) {
    for (const v of [false, null, undefined]) assert.equal(h('input', { [k]: v }).hasAttribute(k), false, `${k} ${v}`);
  }
});

test('(−) a boolean attribute takes no other value', () => {
  for (const k of BOOLEAN) {
    for (const v of ['false', '', 0, 1]) {
      const build = () => h('input', { [k]: v });
      assert.throws(build, new TypeError(`attribute: ${k}`), `${k} ${v}`);
    }
  }
});

test('(+) an aria state is written as the word true or false', () => {
  const e = h('div', { 'aria-selected': 'false', 'aria-busy': false, 'aria-hidden': true, tabindex: 0 });
  assert.equal(e.getAttribute('aria-selected'), 'false');
  assert.equal(e.getAttribute('aria-busy'), 'false');
  assert.equal(e.getAttribute('aria-hidden'), 'true');
  assert.equal(e.getAttribute('tabindex'), '0');
});

test('(−) null and undefined leave an aria state out; other names keep false out and true empty', () => {
  const e = h('div', { 'aria-busy': null, 'aria-hidden': undefined, 'data-on': true, 'data-off': false });
  assert.equal(e.hasAttribute('aria-busy'), false);
  assert.equal(e.hasAttribute('aria-hidden'), false);
  assert.equal(e.getAttribute('data-on'), '');
  assert.equal(e.hasAttribute('data-off'), false);
});

const LINK = 'https://claude.ai/code/session_';

test('(−) href takes only routes and session links', () => {
  const bad = ['javascript:x', 'https://example.test/', '//x', '/x', `${LINK}a/b`, LINK, `${LINK}${'a'.repeat(65)}`];
  bad.push(`${LINK}a\n`, ` #/x`, `#x`, `HTTPS://claude.ai/code/session_a`, true, 1, { toString: () => '#/x' });
  for (const u of bad) assert.throws(() => h('a', { href: u }), new TypeError('href'), String(u));
});

test('(+) href takes a route and a session link', () => {
  for (const u of ['#/projects', `${LINK}01Ab`, `${LINK}a`, `${LINK}${'a'.repeat(64)}`]) {
    assert.equal(h('a', { href: u }).getAttribute('href'), u);
  }
});

test('(+) setChildren replaces the children with the same rules as h', () => {
  const e = h('div', null, 'old');
  const old = e.childNodes[0];
  setChildren(e, ['<b>', [null, false]], h('i', null, 'x'), undefined, 2);
  assert.deepEqual(tags(e), ['#text', 'i', '#text']);
  assert.equal(e.textContent, '<b>x2');
  assert.equal(old.parent, null);
});

test('(+) safeText drops controls and bidi marks and cuts by code point', () => {
  assert.equal(safeText('a\u202eb\u0007c'), 'abc');
  assert.equal([...safeText('😀'.repeat(300), 10)].length, 10);
  assert.equal(safeText('😀'.repeat(300), 10).at(-1), '…');
});

test('(−) safeText drops every C0, C1, DEL, bidi, zero-width and line separator character', () => {
  const codes = [0, 9, 10, 13, 0x1b, 0x1f, 0x7f, 0x80, 0x9f, 0x61c, 0x200b, 0x200c, 0x200e, 0x200f, 0x2028, 0x2029];
  codes.push(0x202a, 0x202b, 0x202c, 0x202d, 0x202e, 0x2060, 0x2066, 0x2067, 0x2068, 0x2069, 0xfeff);
  for (const c of codes) assert.equal(safeText(`a${String.fromCodePoint(c)}b`), 'ab', c.toString(16));
});

test('(+) safeText keeps the joiner, so joined emoji survive', () => {
  const family = '\u{1F468}\u200D\u{1F469}\u200D\u{1F467}';
  assert.equal(safeText(family), family);
});

test('(+) safeText never cuts a surrogate pair, keeps a text of exactly max and defaults to 200', () => {
  assert.equal(safeText('ab😀😀', 4), 'ab😀😀');
  assert.equal(safeText('ab😀😀x', 4), 'ab😀…');
  assert.equal(safeText('x'.repeat(200)), 'x'.repeat(200));
  assert.equal(safeText('x'.repeat(201)), `${'x'.repeat(199)}…`);
  assert.equal(safeText(42), '42');
});

test('(+) the fake DOM answers contains, closest, matches and querySelector', () => {
  const link = h('a', { class: 'nav on', href: '#/x', 'data-fk': 'k' });
  const box = h('nav', { id: 'n' }, h('div', null, link));
  assert.equal(box.contains(link), true);
  assert.equal(box.contains(box), true);
  assert.equal(link.contains(box), false);
  assert.equal(box.contains(null), false);
  assert.equal(link.closest('nav[id="n"]'), box);
  assert.equal(link.matches('a.nav.on[data-fk="k"][href]'), true);
  assert.equal(box.querySelector('.on'), link);
  assert.deepEqual(box.querySelectorAll('div'), [box.childNodes[0]]);
});

test('(−) the fake DOM finds nothing for another name and throws on a selector it cannot read', () => {
  const box = h('div', null, h('a', { class: 'x' }));
  assert.equal(box.querySelector('.y'), null);
  assert.equal(box.querySelector('[data-fk="k"]'), null);
  assert.equal(box.closest('div.x'), null);
  for (const s of ['', 'div a', 'a,b', '#n', 'a:focus', 'div > a']) {
    assert.throws(() => box.querySelectorAll(s), SyntaxError, s);
  }
});

test('(+) the fake DOM matches what a property write left, and reads class as an attribute', () => {
  const e = h('button', { class: 'a b' });
  assert.equal(e.getAttribute('class'), 'a b');
  for (const name of ['hidden', 'disabled', 'open']) {
    e[name] = true;
    assert.equal(e.matches(`[${name}]`), true, name);
    e[name] = false;
    assert.equal(e.matches(`[${name}]`), false, name);
  }
  e.className = 'c';
  assert.equal(e.getAttribute('class'), 'c');
  assert.equal(e.matches('.c[class="c"]'), true);
  assert.equal(e.matches('.a'), false);
});

test('(+) the fake DOM has elements only in children and firstElementChild', () => {
  assert.equal(h('p', { text: 'x' }).children.length, 0);
  assert.equal(h('p', null, 'x').children.length, 0);
  assert.equal(h('p', null, 'x').firstElementChild, null);
  const i = h('i', null);
  const p = h('p', null, 'x', i, 'y');
  assert.deepEqual(p.children, [i]);
  assert.equal(p.firstElementChild, i);
  assert.equal(p.childNodes.length, 3);
});

test('(+) the fake DOM lets a click bubble until a handler stops it', () => {
  const seen = [];
  const button = h('button', null);
  const parent = h('div', { onclick: (e) => seen.push([e.target, e.currentTarget]) }, button);
  button.click();
  assert.deepEqual(seen, [[button, parent]]);
  button.addEventListener('click', (e) => e.stopPropagation());
  button.click();
  assert.equal(seen.length, 1);
  button.disabled = true;
  button.click();
  assert.equal(seen.length, 1);
});

test('(−) the fake DOM gives no focus to a disabled or a detached element', () => {
  const held = h('button', null);
  const other = h('button', null);
  document.body.append(held, other);
  held.focus();
  other.disabled = true;
  other.focus();
  h('button', null).focus();
  assert.equal(focus.el, held);
  other.disabled = false;
  other.focus();
  assert.equal(focus.el, other);
  held.remove();
  other.remove();
});

test('(+) the fake DOM leaves hidden children out of a name', () => {
  const word = h('span', { text: 'gone' });
  const button = h('button', null, 'Save', word);
  word.hidden = true;
  assert.equal(button.accName, 'Save');
  word.hidden = false;
  assert.equal(button.accName, 'Savegone');
});

test('(+) the fake DOM opens, cancels and closes a dialog as a browser does', async () => {
  const dialog = h('dialog', null);
  assert.throws(() => dialog.showModal(), /InvalidStateError/);
  document.body.append(dialog);
  const seen = [];
  const note = (event) => seen.push(event.type);
  dialog.addEventListener('cancel', note);
  dialog.addEventListener('close', note);
  dialog.close();
  dialog.showModal();
  assert.throws(() => dialog.showModal(), /InvalidStateError/);
  dialog.pressEscape();
  assert.equal(dialog.open, false);
  assert.deepEqual(seen, ['cancel'], 'the close event is not synchronous');
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(seen, ['cancel', 'close']);
  dialog.addEventListener('cancel', (event) => event.preventDefault());
  dialog.removeEventListener('close', note);
  dialog.showModal();
  dialog.pressEscape();
  assert.equal(dialog.open, true);
  dialog.close();
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(seen, ['cancel', 'close', 'cancel']);
  dialog.remove();
});

test('(+) the fake DOM knows tab order, connection, events, rects and namespaces', () => {
  assert.equal(h('button', null).tabIndex, 0);
  assert.equal(h('a', { href: '#/x' }).tabIndex, 0);
  assert.equal(h('div', { tabindex: -1 }).tabIndex, -1);
  const child = h('span', null);
  const parent = h('div', null, child);
  const seen = [];
  parent.addEventListener('keydown', (e) => seen.push(e.target));
  assert.equal(child.dispatchEvent({ type: 'keydown', bubbles: true }), true);
  assert.equal(child.dispatchEvent(new Event('keydown')), true);
  assert.deepEqual(seen, [child]);
  child.addEventListener('keydown', (e) => e.preventDefault());
  child.addEventListener('keydown', (e) => e.stopPropagation());
  assert.equal(child.dispatchEvent(new Event('keydown', { bubbles: true, cancelable: true })), false);
  assert.equal(seen.length, 1);
  assert.equal(child.isConnected, false);
  document.body.append(parent);
  assert.equal(child.isConnected, true);
  parent.remove();
  assert.equal(child.isConnected, false);
  assert.equal(child.getBoundingClientRect().width, 0);
  assert.equal(document.createElementNS('urn:x', 'svg').namespaceURI, 'urn:x');
  assert.equal(new El('p').namespaceURI, 'http://www.w3.org/1999/xhtml');
});
