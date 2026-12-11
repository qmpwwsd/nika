// public/nav.js (0.6.0, NAV, design-060-nav 4): Back through history. The pure checks; arrive, handOff, go, wireLinks and
// bindBack against a stubbed window, history, location and sessionStorage; the walkthroughs of design 4.11 with the real page
// code of app.js and session.js run on the real nav.js; and source checks. Fixtures are synthetic: names like web-shop, the
// repeated-digit ids of the test helpers, and example.com (a reserved domain) as the foreign origin.
import { test, describe, beforeEach, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
import { El, focus } from './fake-dom.js';
import { SID } from './helpers.js';
import { backHint, wantsHelp, wantsBack, isTextEntry, navKey } from '../public/shortcuts.js';

const PUBLIC = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public');
const read = (f) => fs.readFileSync(path.join(PUBLIC, f), 'utf8');
/** Source with // and block comments removed (a `//` right after `:` is a URL, not a comment). */
const code = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|\s)\/\/.*$/gm, '$1');
/** Source of the top-level function that starts with `head`, up to its closing brace at column 0. */
const fnOf = (src, head) => {
  const at = src.indexOf(head);
  assert.ok(at >= 0, `${head} exists`);
  return src.slice(at, src.indexOf('\n}\n', at) + 2);
};

// Every test gets its own instance of the module (a query string makes a new one), so `current` and the page's describer
// never leak from one test into the next; a browser has one instance per document.
let loads = 0;
const load = () => import(`../public/nav.js?t=${++loads}`);

const ORIGIN = 'http://127.0.0.1:4100';
const KEY = '0123456789abcdef';
const AG = 'a0000000000000001';
const SESS = `/session.html?session=${SID.busy}&pane=%2512&project=${KEY}`;
const SUBA = `/session.html?session=${SID.busy}&agent=${AG}&project=${KEY}`;
const WEB = { kind: 'project', name: 'web-shop' };
const HAND = 'nika.backHandOff';
const hand = (to, back = WEB, more = {}) => JSON.stringify({ nika: 1, to, back, ...more });
const plain = (v) => JSON.parse(JSON.stringify(v));

const GLOBALS = ['window', 'location', 'history', 'document'];
let saved;
beforeEach(() => { saved = Object.fromEntries(GLOBALS.map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)])); });
afterEach(() => {
  for (const k of GLOBALS) {
    if (saved[k]) Object.defineProperty(globalThis, k, saved[k]);
    else delete globalThis[k];
  }
});

/**
 * One page in one tab: `store` picks the sessionStorage variant ('ok', 'getter-throws', 'get-throws', 'set-throws', 'none').
 * The window's name is a getter/setter that counts every read and write, so a test can show nika never touches it.
 */
function rig({ url = '/#dashboard', state = null, length = 2, store = 'ok', winName = '' } = {}) {
  const items = new Map();
  const log = { assigned: [], replaced: [], back: 0, set: [], removed: [], nameReads: 0, nameWrites: 0 };
  const storage = {
    getItem(k) {
      if (store === 'get-throws') throw new DOMException('blocked', 'SecurityError');
      return items.has(k) ? items.get(k) : null;
    },
    setItem(k, v) {
      if (store === 'set-throws') throw new DOMException('full', 'QuotaExceededError');
      log.set.push([k, v]);
      items.set(k, String(v));
    },
    removeItem(k) { log.removed.push(k); items.delete(k); },
  };
  const win = { listeners: {}, addEventListener(type, fn) { (this.listeners[type] ??= []).push(fn); } };
  let nameValue = winName;
  Object.defineProperty(win, 'name', { get() { log.nameReads += 1; return nameValue; }, set(v) { log.nameWrites += 1; nameValue = v; } });
  if (store === 'getter-throws') Object.defineProperty(win, 'sessionStorage', { get() { throw new DOMException('blocked', 'SecurityError'); } });
  else if (store !== 'none') win.sessionStorage = storage;
  const loc = {
    href: new URL(url, ORIGIN).href,
    get pathname() { return new URL(this.href).pathname; },
    get search() { return new URL(this.href).search; },
    get hash() { return new URL(this.href).hash; },
    assign(u) { log.assigned.push(u); },
  };
  const hist = {
    state, length,
    replaceState(s, _t, u) {
      log.replaced.push([s, u]);
      this.state = s;
      if (u !== undefined) loc.href = new URL(u, loc.href).href;
    },
    back() { log.back += 1; },
  };
  const doc = { listeners: {}, addEventListener(type, fn) { (this.listeners[type] ??= []).push(fn); } };
  Object.assign(globalThis, { window: win, location: loc, history: hist, document: doc });
  return { items, log, win, loc, hist, doc };
}

/** An element with what nav.js asks of a link: closest('a[href]'), the resolved href, querySelector('span'). */
class Node2 extends El {
  closest(sel) {
    assert.equal(sel, 'a[href]');
    for (let n = this; n; n = n.parent) if (n.tag === 'a' && 'href' in n.attrs) return n;
    return null;
  }

  get href() { return new URL(this.attrs.href, globalThis.location.href).href; }

  set href(v) { this.attrs.href = String(v); }

  querySelector(sel) { return this.all((n) => n.tag === sel)[0] ?? null; }
}

/** A link with an icon and a label span, as the Back links and the sidebar rows are drawn. */
function mkLink(href, attrs = {}, label = 'label') {
  const a = new Node2('a');
  a.setAttribute('href', href);
  for (const [k, v] of Object.entries(attrs)) a.setAttribute(k, v);
  const svg = new Node2('svg');
  const span = new Node2('span', label);
  a.append(svg, span);
  return { a, span, svg };
}

/** A click as a browser dispatches it: the target and its ancestors, then the document, then the window (bubble phase). */
function click(target, r, more = {}) {
  const e = {
    type: 'click', target, button: 0, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, defaultPrevented: false,
    preventDefault() { this.defaultPrevented = true; }, ...more,
  };
  for (let n = target; n; n = n.parent) for (const fn of n.listeners.click ?? []) fn(e);
  for (const fn of r.doc.listeners.click ?? []) fn(e);
  for (const fn of r.win.listeners.click ?? []) fn(e);
  return e;
}

// ---- makeRef, readRef, refLabel, readEntry --------------------------------------------------------------------------------

describe('makeRef', () => {
  test('(+) each of the five kinds gives a ref with the cleaned name', async () => {
    const N = await load();
    assert.deepEqual([...N.BACK_KINDS], ['dashboard', 'settings', 'project', 'session', 'subagent']);
    for (const kind of N.BACK_KINDS) assert.deepEqual(N.makeRef(kind, 'web-shop'), { kind, name: 'web-shop' }, kind);
  });

  test('(+) a 200-character name is cut to 120 code points, the last one an ellipsis; astral characters count as one', async () => {
    const N = await load();
    const ref = N.makeRef('project', 'x'.repeat(200));
    assert.equal([...ref.name].length, 120);
    assert.equal(ref.name, `${'x'.repeat(119)}\u2026`);
    const astral = N.makeRef('session', '\u{1f600}'.repeat(130));
    assert.equal([...astral.name].length, 120);
    assert.equal(astral.name, `${'\u{1f600}'.repeat(119)}\u2026`);
    assert.deepEqual(N.makeRef('project', 'y'.repeat(120)), { kind: 'project', name: 'y'.repeat(120) }, '120 code points stay whole');
  });

  test('(+) every whitespace run becomes one space and the ends are trimmed', async () => {
    const N = await load();
    assert.deepEqual(N.makeRef('session', '  fix \t\n login  \u00a0 now '), { kind: 'session', name: 'fix login now' });
  });

  test('(-) an unknown kind, an empty name, a blank name or a name readRef refuses gives null', async () => {
    const N = await load();
    assert.equal(N.makeRef('home', 'web-shop'), null);
    assert.equal(N.makeRef('', 'web-shop'), null);
    assert.equal(N.makeRef('project', ''), null);
    assert.equal(N.makeRef('project', ' \t '), null);
    assert.equal(N.makeRef('project', 'web\u200bshop'), null, 'a zero-width space is not cleaned away, the ref is refused');
  });
});

describe('readRef', () => {
  test('(+) a valid ref passes as a new object', async () => {
    const N = await load();
    const raw = { kind: 'project', name: 'web-shop' };
    const ref = N.readRef(raw);
    assert.deepEqual(ref, raw);
    assert.notEqual(ref, raw);
    assert.deepEqual(N.readRef({ kind: 'session', name: 'y'.repeat(120) }), { kind: 'session', name: 'y'.repeat(120) });
    assert.deepEqual(N.readRef(JSON.parse('{"name":"web-shop","kind":"subagent"}')), { kind: 'subagent', name: 'web-shop' }, 'key order does not matter');
  });

  const refused = [
    ['an unknown kind', { kind: 'home', name: 'web-shop' }],
    ['a non-string name', { kind: 'project', name: 7 }],
    ['an empty name', { kind: 'project', name: '' }],
    ['121 code points', { kind: 'project', name: 'z'.repeat(121) }],
    ['121 astral code points', { kind: 'project', name: '\u{1f600}'.repeat(121) }],
    ['a leading space', { kind: 'project', name: ' web-shop' }],
    ['a trailing space', { kind: 'project', name: 'web-shop ' }],
    ['a double space', { kind: 'project', name: 'web  shop' }],
    ['a C0 control (U+0007)', { kind: 'project', name: 'web\u0007shop' }],
    ['a C1 control (U+0085)', { kind: 'project', name: 'web\u0085shop' }],
    ['a bidi override (U+202E)', { kind: 'project', name: 'web\u202eshop' }],
    ['a zero-width space (U+200B)', { kind: 'project', name: 'web\u200bshop' }],
    ['a byte order mark (U+FEFF)', { kind: 'project', name: 'web\ufeffshop' }],
    ['a soft hyphen (U+00AD)', { kind: 'project', name: 'web\u00adshop' }],
    ['an isolate (U+2066)', { kind: 'project', name: 'web\u2066shop' }],
    ['an annotation character (U+FFF9)', { kind: 'project', name: 'web\ufff9shop' }],
    // 0.6.0 (NAV): every other format character (\p{Cf}) too
    ['a tag character (U+E0041)', { kind: 'project', name: 'web\u{e0041}shop' }],
    ['an Arabic number sign (U+0600)', { kind: 'project', name: 'web\u0600shop' }],
    ['a musical format character (U+1D173)', { kind: 'project', name: 'web\u{1d173}shop' }],
    ['an extra key (href)', { kind: 'project', name: 'web-shop', href: '/#settings' }],
    ['a missing name', { kind: 'project' }],
    ['an array', ['project', 'web-shop']],
    ['null', null],
    ['a string', 'web-shop'],
    ['an own __proto__ key', JSON.parse('{"__proto__":{},"kind":"project","name":"web-shop"}')],
    ['an object with another prototype', Object.assign(Object.create({ evil: true }), { kind: 'project', name: 'web-shop' })],
  ];
  for (const [what, raw] of refused) {
    test(`(-) ${what} is refused`, async () => {
      const N = await load();
      assert.equal(N.readRef(raw), null);
    });
  }
});

describe('refLabel', () => {
  test('(+) dashboard and settings have their fixed words whatever the stored name; other kinds show the name', async () => {
    const N = await load();
    assert.equal(N.refLabel({ kind: 'dashboard', name: 'evil' }), 'Dashboard');
    assert.equal(N.refLabel({ kind: 'settings', name: 'evil' }), 'Settings');
    for (const kind of ['project', 'session', 'subagent']) assert.equal(N.refLabel({ kind, name: 'web-shop' }), 'web-shop', kind);
  });
});

describe('readEntry', () => {
  test('(+) { nika: 1, back: null } and { nika: 1, back: <ref> } pass', async () => {
    const N = await load();
    assert.deepEqual(N.readEntry({ nika: 1, back: null }), { back: null });
    assert.deepEqual(N.readEntry({ nika: 1, back: { ...WEB } }), { back: WEB });
  });

  test('(-) another version, a missing back, an extra key, a bad ref, a string or null give null', async () => {
    const N = await load();
    for (const state of [{ nika: 2, back: null }, { nika: 1 }, { nika: 1, back: null, to: '/' }, { nika: 1, back: { kind: 'home', name: 'x' } }, { nika: '1', back: null }, 'nika', null, undefined, [1, null]]) {
      assert.equal(N.readEntry(state), null, JSON.stringify(state));
    }
  });
});

// ---- nikaTarget ---------------------------------------------------------------------------------------------------------------

describe('nikaTarget', () => {
  const BASE = `${ORIGIN}/#dashboard`;

  test('(+) the index routes and the session page, absolute or relative, give path + search + hash', async () => {
    const N = await load();
    assert.equal(N.nikaTarget('/', BASE), '/');
    for (const hash of ['#dashboard', '#settings', '#add-project', `#project/${KEY}`]) {
      assert.equal(N.nikaTarget(`/${hash}`, BASE), `/${hash}`, hash);
      assert.equal(N.nikaTarget(hash, BASE), `/${hash}`, `${hash} relative to the index`);
    }
    assert.equal(N.nikaTarget(`session.html?session=${SID.busy}&pane=%2512&project=${KEY}`, BASE), SESS, 'relative to /');
    assert.equal(N.nikaTarget(SESS, BASE), SESS);
    assert.equal(N.nikaTarget(`${ORIGIN}${SESS}`, BASE), SESS, 'the same origin written out');
    assert.equal(N.nikaTarget('/session.html', BASE), '/session.html', 'the page checks its own parameters');
    assert.equal(N.nikaTarget('/#settings', `${ORIGIN}${SESS}`), '/#settings', 'from the session page');
  });

  test('(+) the base defaults to the current address', async () => {
    const N = await load();
    rig({ url: SESS });
    assert.equal(N.nikaTarget('/#settings'), '/#settings');
    assert.equal(N.nikaTarget('#settings'), null, 'a hash on session.html is an in-page anchor');
  });

  test('(-) another origin, an API or file path, a script or data address are refused', async () => {
    const N = await load();
    for (const href of ['https://example.com/', '//example.com/', '/api/agents', '/app.js', '/index.html', 'javascript:alert(1)', 'data:text/html,x', 'http://127.0.0.1:4101/', 'http://localhost:4100/', 'https://127.0.0.1:4100/', `https://example.com${SESS}`]) {
      assert.equal(N.nikaTarget(href, BASE), null, href);
    }
  });

  test('(-) in-page anchors and unknown routes are refused', async () => {
    const N = await load();
    for (const href of ['/#main', '/#project/XYZ', `/#project/${KEY}0`, '/#project/0123456789ABCDEF', '/?x#settings', '/?x', `${SESS}#sess-main`, '/session.html#composer', '/#', '/#dashboard/']) {
      const got = N.nikaTarget(href, BASE);
      if (href === '/#') assert.equal(got, '/', 'an empty fragment is the index itself');
      else assert.equal(got, null, href);
    }
  });

  test('(-) an address that does not parse, or a base that does not, gives null', async () => {
    const N = await load();
    assert.equal(N.nikaTarget('http://[', BASE), null);
    assert.equal(N.nikaTarget('/', 'not a url'), null);
    assert.equal(N.nikaTarget('/', 'about:blank'), null, 'an opaque origin is never nika');
  });

  // 0.6.0 (PSUX): a Settings page has its own address, #settings/<id>, for the listed ids only.
  test('(+) every listed Settings section is a nika address, absolute or relative', async () => {
    const N = await load();
    assert.deepEqual([...N.SETTINGS_SECTIONS], ['appearance', 'models', 'compact', 'rc', 'perm', 'panes', 'fit', 'attach', 'tpl', 'plugins', 'skills', 'market', 'mcp']);
    assert.ok(Object.isFrozen(N.SETTINGS_SECTIONS), 'the list cannot be changed by page code');
    for (const id of N.SETTINGS_SECTIONS) {
      assert.equal(N.nikaTarget(`/#settings/${id}`, BASE), `/#settings/${id}`, id);
      assert.equal(N.nikaTarget(`#settings/${id}`, BASE), `/#settings/${id}`, `${id} relative to the index`);
      assert.equal(N.nikaTarget(`/#settings/${id}`, `${ORIGIN}${SESS}`), `/#settings/${id}`, `${id} from the session page`);
    }
  });

  test('(-) an unknown id, a suffix, a case change, an encoded slash or an empty id is not a Settings address', async () => {
    const N = await load();
    assert.equal(N.nikaTarget('/#settings/plugins', BASE), '/#settings/plugins', 'the control: a listed id is accepted');
    for (const href of ['/#settings/', '/#settings/x', '/#settings/plugin', '/#settings/plugins/x', '/#settings/plugins?', '/#settings/plugins?x', '/#settings/Plugins', '/#Settings/plugins', '/#settings/PLUGINS', '/#settings%2Fplugins', '/#settings/plugins%2Fx', '/#settings/%70lugins', '/#settings/../plugins', '/#settings//plugins', '/#settings/plugins/', '/#settings/ plugins', '/#settingsplugins', '/#settings/s-plugins', '/?x#settings/plugins']) {
      assert.equal(N.nikaTarget(href, BASE), null, href);
    }
  });
});

// ---- readHandOff ------------------------------------------------------------------------------------------------------------

describe('readHandOff', () => {
  test('(+) a valid stored string for this address gives its ref', async () => {
    const N = await load();
    assert.deepEqual(N.readHandOff(hand(SESS), SESS), WEB);
    assert.deepEqual(N.readHandOff(hand('/#settings', { kind: 'dashboard', name: 'Dashboard' }), '/#settings'), { kind: 'dashboard', name: 'Dashboard' });
  });

  /** A valid hand-off of exactly `len` characters for its own (long) address. */
  const sized = (len) => {
    let to = `${SESS}&x=`;
    const raw = (t) => hand(t);
    to += 'y'.repeat(len - raw(to).length);
    assert.equal(raw(to).length, len);
    return { raw: raw(to), to };
  };

  test('(+) a value of exactly 1024 characters is read', async () => {
    const N = await load();
    const { raw, to } = sized(1024);
    assert.deepEqual(N.readHandOff(raw, to), WEB);
  });

  test('(-) each refusal gives null', async () => {
    const N = await load();
    const big = sized(1025);
    const cases = [
      ['null', null, SESS],
      ['not a string', { nika: 1, to: SESS, back: WEB }, SESS],
      ['1025 characters', big.raw, big.to],
      ['not starting with {', ` ${hand(SESS)}`, SESS],
      ['not JSON', '{nika:1}', SESS],
      ['an array', `[${hand(SESS)}]`, SESS],
      ['an extra key', hand(SESS, WEB, { href: '/#settings' }), SESS],
      ['a missing key', JSON.stringify({ nika: 1, to: SESS }), SESS],
      ['nika: 2', JSON.stringify({ nika: 2, to: SESS, back: WEB }), SESS],
      ['a non-string to', JSON.stringify({ nika: 1, to: 7, back: WEB }), SESS],
      ['another to', hand('/#settings'), SESS],
      ['a here that is null', hand(SESS), null],
      ['a back that readRef refuses', hand(SESS, { kind: 'project', name: 'web\u202eshop' }), SESS],
      ['a null back', hand(SESS, null), SESS],
    ];
    for (const [what, raw, here] of cases) assert.equal(N.readHandOff(raw, here), null, what);
  });
});

// ---- arrive ---------------------------------------------------------------------------------------------------------------

describe('arrive', () => {
  test('(+) a matching stored hand-off stamps { nika: 1, back }, returns the ref and leaves no key in the store', async () => {
    const N = await load();
    const r = rig({ url: SESS });
    r.items.set(HAND, hand(SESS));
    const ref = N.arrive();
    assert.deepEqual(ref, WEB);
    assert.deepEqual(r.hist.state, { nika: 1, back: WEB });
    assert.deepEqual(r.log.replaced, [[{ nika: 1, back: WEB }, undefined]], 'stamped in place, the address unchanged');
    assert.equal(r.items.has(HAND), false);
    assert.deepEqual(N.currentRef(), WEB);
  });

  test('(-) a stored hand-off for another address gives back: null and is removed too', async () => {
    const N = await load();
    const r = rig({ url: SESS });
    r.items.set(HAND, hand('/#settings'));
    assert.equal(N.arrive(), null);
    assert.deepEqual(r.hist.state, { nika: 1, back: null });
    assert.equal(r.items.has(HAND), false);
    assert.equal(N.currentRef(), null);
  });

  test('(-) an invalid stored hand-off is removed on arrival and gives the fallback, with no throw', async () => {
    const big = `{"nika":1,"to":"${SESS}","back":{"kind":"project","name":"web-shop"},"pad":"${'p'.repeat(1024)}"}`;
    for (const [what, raw] of [['not JSON', '{oops'], ['1025+ characters', big], ['a bad ref', hand(SESS, { kind: 'project', name: '' })]]) {
      const N = await load();
      const r = rig({ url: SESS });
      r.items.set(HAND, raw);
      assert.doesNotThrow(() => N.arrive(), what);
      assert.deepEqual(r.hist.state, { nika: 1, back: null }, what);
      assert.equal(r.items.has(HAND), false, what);
    }
  });

  test('(-) the key is gone after the first arrival, so a later new entry at the same address gets no stale ref', async () => {
    const N = await load();
    const r = rig({ url: SESS });
    r.items.set(HAND, hand(SESS));
    assert.deepEqual(N.arrive(), WEB);
    assert.deepEqual(N.arrive(), WEB, 'a second arrival on the same entry keeps the first stamp');
    assert.equal(r.log.replaced.length, 1, 'and does not stamp again');
    r.hist.state = null; // the same address again as a new entry (the tray, a typed address)
    assert.equal(N.arrive(), null);
    assert.deepEqual(r.hist.state, { nika: 1, back: null });
  });

  test('(+) an entry already stamped (a traversal or a reload) is returned as it is, never stamped again; a stored key is still removed', async () => {
    const N = await load();
    const r = rig({ url: SESS, state: { nika: 1, back: { ...WEB } } });
    r.items.set(HAND, hand(SESS, { kind: 'settings', name: 'Settings' }));
    assert.deepEqual(N.arrive(), WEB);
    assert.deepEqual(r.log.replaced, []);
    assert.equal(r.items.has(HAND), false);
    const s = rig({ url: SESS, state: { nika: 1, back: null } });
    s.items.set(HAND, hand(SESS));
    assert.equal(N.arrive(), null, 'a stamped null stays null');
    assert.equal(s.items.has(HAND), false);
  });

  test('(-) a state nika did not write is stamped over (it is not an entry of ours)', async () => {
    const N = await load();
    const r = rig({ url: SESS, state: { nika: 1, back: { kind: 'project', name: 'web\u202eshop' } } });
    r.items.set(HAND, hand(SESS));
    assert.deepEqual(N.arrive(), WEB);
    assert.deepEqual(r.hist.state, { nika: 1, back: WEB });
  });

  test('(-) a hand-off that exists only in the window name is ignored: the name is never read and never written', async () => {
    const N = await load();
    const r = rig({ url: SESS, winName: hand(SESS) });
    assert.equal(N.arrive(), null);
    assert.deepEqual(r.hist.state, { nika: 1, back: null });
    assert.equal(r.log.nameReads, 0);
    assert.equal(r.log.nameWrites, 0);
  });

  for (const store of ['getter-throws', 'get-throws', 'none']) {
    test(`(-) a sessionStorage that is unusable (${store}) gives the fallback, stamps back: null and does not throw`, async () => {
      const N = await load();
      const r = rig({ url: SESS, store });
      let ref;
      assert.doesNotThrow(() => { ref = N.arrive(); });
      assert.equal(ref, null);
      assert.deepEqual(r.hist.state, { nika: 1, back: null });
    });
  }

  test('(-) a replaceState that throws still gives the ref, with no throw', async () => {
    const N = await load();
    const r = rig({ url: SESS });
    r.items.set(HAND, hand(SESS));
    r.hist.replaceState = () => { throw new DOMException('too many', 'SecurityError'); };
    let ref;
    assert.doesNotThrow(() => { ref = N.arrive(); });
    assert.deepEqual(ref, WEB);
    assert.deepEqual(N.currentRef(), WEB);
  });

  test('(+) currentRef is null before any arrival', async () => {
    const N = await load();
    assert.equal(N.currentRef(), null);
  });
});

// ---- handOff, backAction, go -------------------------------------------------------------------------------------------------

describe('handOff', () => {
  test('(+) it writes exactly JSON.stringify({ nika: 1, to, back }) under the one key, with back from the page describer', async () => {
    const N = await load();
    const r = rig();
    N.setHere(() => N.makeRef('dashboard', 'Dashboard'));
    N.handOff(SESS);
    assert.deepEqual(r.log.set, [[HAND, JSON.stringify({ nika: 1, to: SESS, back: { kind: 'dashboard', name: 'Dashboard' } })]]);
  });

  test('(-) a describer that gives null, or no describer, writes nothing', async () => {
    const N = await load();
    const r = rig();
    N.handOff(SESS);
    N.setHere(() => null);
    N.handOff(SESS);
    N.setHere('not a function');
    N.handOff(SESS);
    assert.deepEqual(r.log.set, []);
  });

  test('(-) a setItem that throws (quota) or a store getter that throws: nothing written, no throw, and go() still navigates', async () => {
    for (const store of ['set-throws', 'getter-throws', 'none']) {
      const N = await load();
      const r = rig({ store });
      N.setHere(() => WEB);
      assert.doesNotThrow(() => N.handOff(SESS), store);
      assert.deepEqual(r.log.set, [], store);
      assert.doesNotThrow(() => N.go(SESS), store);
      assert.deepEqual(r.log.assigned, [SESS], store);
    }
  });

  test('(-) it never sets the window name', async () => {
    const N = await load();
    const r = rig({ winName: 'kept' });
    N.setHere(() => WEB);
    N.handOff(SESS);
    N.go(SESS);
    assert.equal(r.log.nameWrites, 0);
    assert.equal(r.log.nameReads, 0);
  });
});

describe('backAction', () => {
  test('(+) a valid ref with an earlier entry goes through history', async () => {
    const N = await load();
    assert.equal(N.backAction({ ref: WEB, length: 2 }), 'history');
    assert.equal(N.backAction({ ref: { kind: 'dashboard', name: 'Dashboard' }, length: 50 }), 'history');
  });

  test('(-) no ref, an invalid ref, a single entry or no length fall back', async () => {
    const N = await load();
    assert.equal(N.backAction({ ref: null, length: 5 }), 'fallback');
    assert.equal(N.backAction({ ref: { kind: 'project', name: '' }, length: 5 }), 'fallback');
    assert.equal(N.backAction({ ref: WEB, length: 1 }), 'fallback');
    assert.equal(N.backAction({ ref: WEB }), 'fallback');
    assert.equal(N.backAction({}), 'fallback');
  });
});

describe('go', () => {
  test('(+) a nika target hands off and assigns the checked address (path, search and hash), not the string as given', async () => {
    const N = await load();
    const r = rig({ url: '/#dashboard' });
    N.setHere(() => N.makeRef('dashboard', 'Dashboard'));
    N.go(`session.html?session=${SID.busy}&pane=%2512&project=${KEY}`);
    assert.deepEqual(r.log.set, [[HAND, hand(SESS, { kind: 'dashboard', name: 'Dashboard' })]]);
    assert.deepEqual(r.log.assigned, [SESS], '0.6.0 (NAV): the string nikaTarget checked');
    N.go('#settings');
    assert.deepEqual(r.log.assigned.at(-1), '/#settings', 'a hash route of index.html: a same-document push');
    assert.equal(JSON.parse(r.log.set.at(-1)[1]).to, '/#settings');
  });

  test('(+) 0.6.0 (NAV): from the session page, the sidebar\'s four targets hand off and assign as written', async () => {
    const N = await load();
    for (const to of ['/#dashboard', '/#settings', '/#add-project', `/#project/${KEY}`]) {
      const r = rig({ url: SESS });
      N.setHere(() => N.makeRef('session', 'build-7'));
      N.go(to);
      assert.deepEqual(r.log.assigned, [to], to);
      assert.equal(JSON.parse(r.log.set.at(-1)[1]).to, to, to);
    }
  });

  test('(-) a foreign or non-page target neither hands off nor assigns', async () => {
    const N = await load();
    const r = rig();
    N.setHere(() => WEB);
    for (const href of ['https://example.com/', '/api/agents', 'javascript:alert(1)', '/#main']) N.go(href);
    assert.deepEqual(r.log.set, []);
    assert.deepEqual(r.log.assigned, []);
  });

  test('(-) the address the page is on already: nothing happens', async () => {
    const N = await load();
    const r = rig({ url: '/#settings' });
    N.setHere(() => WEB);
    N.go('#settings');
    N.go('/#settings');
    assert.deepEqual(r.log.set, []);
    assert.deepEqual(r.log.assigned, []);
  });
});

// ---- wireLinks ----------------------------------------------------------------------------------------------------------------

describe('wireLinks', () => {
  const setup = async (url = '/#dashboard') => {
    const N = await load();
    const r = rig({ url });
    N.setHere(() => N.makeRef('dashboard', 'Dashboard'));
    N.wireLinks(r.win);
    return { N, r };
  };

  test('(+) a plain left click on a sidebar link hands off (the click on its label bubbles to the link)', async () => {
    const { r } = await setup();
    const { span } = mkLink('#settings');
    const e = click(span, r);
    assert.equal(e.defaultPrevented, false, 'the navigation is left to the browser');
    assert.deepEqual(r.log.set, [[HAND, hand('/#settings', { kind: 'dashboard', name: 'Dashboard' })]]);
    assert.deepEqual(r.log.assigned, []);
  });

  test('(+) a session link and a subagent link hand off with their full address', async () => {
    const { r } = await setup();
    click(mkLink(`session.html?session=${SID.busy}&pane=%2512&project=${KEY}`).a, r);
    click(mkLink(`session.html?session=${SID.busy}&agent=${AG}&project=${KEY}`).a, r);
    assert.deepEqual(r.log.set.map(([, v]) => JSON.parse(v).to), [SESS, SUBA]);
  });

  test('(-) each of these does not hand off', async () => {
    const { r } = await setup();
    const cases = [
      ['defaultPrevented', mkLink('#settings').a, { defaultPrevented: true }],
      ['a middle button', mkLink('#settings').a, { button: 1 }],
      ['no button field', mkLink('#settings').a, { button: undefined }],
      ['Command', mkLink('#settings').a, { metaKey: true }],
      ['Ctrl', mkLink('#settings').a, { ctrlKey: true }],
      ['Shift', mkLink('#settings').a, { shiftKey: true }],
      ['Alt', mkLink('#settings').a, { altKey: true }],
      ['data-nav-up', mkLink('#settings', { 'data-nav-up': '' }).a, {}],
      ['download', mkLink('#settings', { download: '' }).a, {}],
      ['target _blank', mkLink('#settings', { target: '_blank' }).a, {}],
      ['a named target', mkLink('#settings', { target: 'other' }).a, {}],
      ['a foreign href', mkLink('https://example.com/').a, {}],
      ['the claude.ai link', mkLink('https://claude.ai/code/session_abc', { target: '_blank', rel: 'noopener' }).a, {}],
      ['the skip link', mkLink('#main').a, {}],
      ['the page it is on', mkLink('#dashboard').a, {}],
      ['not a link', new Node2('button'), {}],
      ['an anchor with no href', new Node2('a'), {}],
    ];
    for (const [what, target, more] of cases) {
      click(target, r, more);
      assert.deepEqual(r.log.set, [], what);
    }
    click(mkLink('#settings', { target: '_self' }).a, r);
    assert.equal(r.log.set.length, 1, 'target="_self" is this tab');
  });

  test('(-) a click cancelled by a document-level handler registered after wireLinks does not hand off', async () => {
    const { r } = await setup();
    r.doc.addEventListener('click', (e) => e.preventDefault());
    click(mkLink('#settings').a, r);
    assert.deepEqual(r.log.set, []);
  });

  test('(-) a click cancelled by the link\'s own handler (a Detected row, on Settings) does not hand off', async () => {
    const { r } = await setup('/#settings');
    const { a } = mkLink('#dashboard');
    a.addEventListener('click', (e) => e.preventDefault());
    click(a, r);
    assert.deepEqual(r.log.set, []);
  });
});

// ---- bindBack -----------------------------------------------------------------------------------------------------------------

describe('bindBack', () => {
  const setup = async ({ state = { nika: 1, back: { ...WEB } }, length = 2, fallbackLabel } = {}) => {
    const N = await load();
    const r = rig({ url: SESS, state, length });
    N.arrive();
    const link = mkLink('/#dashboard', { id: 'back', 'data-nav-up': '' }, 'Dashboard');
    const labels = [];
    const back = N.bindBack(link.a, { onLabel: (l) => labels.push(l), ...(fallbackLabel === undefined ? {} : { fallbackLabel }) });
    return { N, r, link, labels, back };
  };

  test('(+) with a ref and an earlier entry, a click calls preventDefault and history.back()', async () => {
    const { r, link } = await setup();
    const e = click(link.a, r);
    assert.equal(e.defaultPrevented, true);
    assert.equal(r.log.back, 1);
  });

  test('(+) paint() sets the label to the ref name with textContent (markup shows as characters) and calls onLabel with it', async () => {
    const { r, link, labels, back } = await setup({ state: { nika: 1, back: { kind: 'project', name: '<b>x</b>' } } });
    back.paint();
    assert.equal(link.span.textContent, '<b>x</b>');
    assert.deepEqual(link.span.kids, []);
    assert.deepEqual(labels, ['<b>x</b>']);
    assert.equal(r.log.back, 0);
  });

  test('(-) without a ref: no preventDefault and no history.back(); without fallbackLabel the label is untouched and onLabel is not called', async () => {
    const { r, link, labels, back } = await setup({ state: { nika: 1, back: null } });
    const e = click(link.a, r);
    assert.equal(e.defaultPrevented, false, 'the browser follows the fallback href');
    assert.equal(r.log.back, 0);
    back.paint();
    assert.equal(link.span.textContent, 'Dashboard');
    assert.deepEqual(labels, []);
  });

  test('(-) a ref but no earlier entry (history.length 1): the fallback', async () => {
    const { r, link } = await setup({ length: 1 });
    assert.equal(click(link.a, r).defaultPrevented, false);
    assert.equal(r.log.back, 0);
  });

  test('(+) without a ref but with fallbackLabel "Dashboard", paint() shows Dashboard and names it to onLabel', async () => {
    const { link, labels, back } = await setup({ state: { nika: 1, back: null }, fallbackLabel: 'Dashboard' });
    link.span.textContent = 'stale';
    back.paint();
    assert.equal(link.span.textContent, 'Dashboard');
    assert.deepEqual(labels, ['Dashboard']);
  });

  test('(+) the ref is read at click time: after bindBack, a new arrival with no ref makes the next click a fallback', async () => {
    const { N, r, link } = await setup();
    r.hist.state = null; // a same-document push with no hand-off (index.html arrives again on every hashchange)
    assert.equal(N.arrive(), null);
    const e = click(link.a, r);
    assert.equal(e.defaultPrevented, false);
    assert.equal(r.log.back, 0);
  });

  test('(+) the ref is read at paint time too: a later arrival with a ref repaints from it', async () => {
    const { N, r, link, labels, back } = await setup({ state: { nika: 1, back: null }, fallbackLabel: 'Dashboard' });
    back.paint();
    r.hist.state = { nika: 1, back: { kind: 'session', name: 'fix-login' } };
    N.arrive();
    back.paint();
    assert.equal(link.span.textContent, 'fix-login');
    assert.deepEqual(labels, ['Dashboard', 'fix-login']);
  });

  test('(-) a Command-click, a Ctrl-click, a Shift-click, an Alt-click or a middle click is left to the browser', async () => {
    const { r, link } = await setup();
    for (const more of [{ metaKey: true }, { ctrlKey: true }, { shiftKey: true }, { altKey: true }, { button: 1 }]) {
      const e = click(link.a, r, more);
      assert.equal(e.defaultPrevented, false, JSON.stringify(more));
    }
    assert.equal(r.log.back, 0);
  });

  test('(+) kinds dashboard and settings show Dashboard and Settings whatever their stored name', async () => {
    for (const kind of ['dashboard', 'settings']) {
      const { link, labels, back } = await setup({ state: { nika: 1, back: { kind, name: 'evil name' } } });
      back.paint();
      const word = kind === 'dashboard' ? 'Dashboard' : 'Settings';
      assert.equal(link.span.textContent, word);
      assert.deepEqual(labels, [word]);
    }
  });
});

// ---- wireSkipLinks (0.6.0 (NAV)) --------------------------------------------------------------------------------------------

describe('wireSkipLinks', () => {
  const SKIP_SEL = 'a.skip[href^="#"]';
  /** A document as nav.js asks of it: the skip links (querySelectorAll) and their targets (getElementById). */
  function skipDoc() {
    const main = new Node2('main');
    main.setAttribute('tabindex', '-1');
    main.tabIndex = -1;
    const box = new Node2('textarea');
    box.tabIndex = 0; // a text box takes focus without a tabindex
    const div = new Node2('div');
    div.tabIndex = -1; // no tabindex attribute: it cannot take focus
    const ids = { 'sess-main': main, composer: box, plain: div };
    const links = ['#sess-main', '#composer', '#plain', '#gone'].map((h) => mkLink(h, { class: 'skip' }).a);
    const asked = [];
    const doc = {
      querySelectorAll(sel) { asked.push(sel); return links; },
      getElementById: (id) => ids[id] ?? null,
    };
    return { doc, links, main, box, div, asked };
  }

  test('(+) a plain click (Enter on a link is one too) prevents the default and focuses the target: no address change, no history call', async () => {
    const N = await load();
    const r = rig({ url: SESS, state: { nika: 1, back: { ...WEB } }, length: 3 });
    const s = skipDoc();
    N.wireSkipLinks(s.doc);
    assert.deepEqual(s.asked, [SKIP_SEL], 'only the skip links with a fragment href');
    for (const [i, target, more] of [[0, s.main, {}], [1, s.box, { detail: 0 }]]) {
      focus.el = null;
      const e = click(s.links[i], r, more);
      assert.equal(e.defaultPrevented, true, `link ${i}`);
      assert.equal(focus.el, target, `link ${i}`);
    }
    assert.equal(r.loc.href, `${ORIGIN}${SESS}`);
    assert.equal(r.hist.length, 3);
    assert.deepEqual(plain(r.hist.state), { nika: 1, back: WEB });
    assert.deepEqual([r.log.assigned, r.log.replaced, r.log.back, r.log.set, r.log.removed], [[], [], 0, [], []]);
  });

  test('(+) a target that cannot take focus gets tabindex="-1" first; a target that can (its own tabindex, or a text box) keeps its attributes', async () => {
    const N = await load();
    const r = rig({ url: SESS });
    const s = skipDoc();
    N.wireSkipLinks(s.doc);
    const writes = [];
    for (const el of [s.main, s.box]) {
      const set = el.setAttribute.bind(el);
      el.setAttribute = (k, v) => { writes.push([el.tag, k, v]); set(k, v); };
    }
    focus.el = null;
    click(s.links[2], r);
    assert.equal(s.div.getAttribute('tabindex'), '-1');
    assert.equal(focus.el, s.div);
    click(s.links[0], r);
    click(s.links[1], r);
    assert.deepEqual(writes, [], 'no attribute is written on a target that can take focus');
    assert.deepEqual(s.main.attrs, { tabindex: '-1' });
    assert.deepEqual(s.box.attrs, {});
  });

  test('(-) a Command-click, a Ctrl-click, a Shift-click, an Alt-click or a middle click is left to the browser: no preventDefault, no focus', async () => {
    const N = await load();
    const r = rig({ url: SESS });
    const s = skipDoc();
    N.wireSkipLinks(s.doc);
    for (const more of [{ metaKey: true }, { ctrlKey: true }, { shiftKey: true }, { altKey: true }, { button: 1 }]) {
      focus.el = null;
      const e = click(s.links[0], r, more);
      assert.equal(e.defaultPrevented, false, JSON.stringify(more));
      assert.equal(focus.el, null, JSON.stringify(more));
    }
    assert.deepEqual(s.div.attrs, {});
  });

  test('(-) a skip link whose target is missing still adds no entry, and nothing is focused', async () => {
    const N = await load();
    const r = rig({ url: SESS });
    const s = skipDoc();
    N.wireSkipLinks(s.doc);
    focus.el = null;
    const e = click(s.links[3], r);
    assert.equal(e.defaultPrevented, true);
    assert.equal(focus.el, null);
  });

  test('(-) no skip links: nothing is wired and nothing throws', async () => {
    const N = await load();
    const asked = [];
    assert.doesNotThrow(() => N.wireSkipLinks({ querySelectorAll: (sel) => { asked.push(sel); return []; }, getElementById: () => null }));
    assert.deepEqual(asked, [SKIP_SEL]);
  });
});

// ---- source checks --------------------------------------------------------------------------------------------------------------

describe('nav.js source', () => {
  test('(-) no DOM sink, no network: no innerHTML, insertAdjacentHTML, eval, new Function, fetch( or appFetch', () => {
    const src = code(read('nav.js'));
    const sinks = [['inner' + 'HTML', /inner\s*HTML/], ['outer' + 'HTML', /outer\s*HTML/], ['insertAdjacent' + 'HTML', /insertAdjacent\s*HTML/], ['ev' + 'al', /\beval\s*\(/], ['new Func' + 'tion', /new\s+Function\b/], ['fetch(', /\bfetch\s*\(/], ['appFetch', /appFetch/], ['XMLHttp' + 'Request', /XMLHttpRequest/]];
    for (const [name, re] of sinks) assert.doesNotMatch(src, re, name);
  });

  test('(-) no script under public/ contains the text of the window name property (never read, never written)', () => {
    const needle = ['window', 'name'].join('.');
    const files = fs.readdirSync(PUBLIC).filter((f) => f.endsWith('.js'));
    assert.ok(files.includes('nav.js'));
    for (const f of files) assert.equal(read(f).includes(needle), false, f);
  });

  test('(+) every getItem, setItem and removeItem call in nav.js names HAND_KEY, and nav.js has no localStorage', () => {
    const src = code(read('nav.js'));
    const calls = [...src.matchAll(/\.(getItem|setItem|removeItem)\(([^,)]*)/g)];
    assert.deepEqual(calls.map((m) => m[1]).sort(), ['getItem', 'removeItem', 'setItem']);
    for (const m of calls) assert.equal(m[2].trim(), 'HAND_KEY', m[0]);
    assert.doesNotMatch(src, /localStorage/);
    assert.match(src, /export const HAND_KEY = 'nika\.backHandOff';/);
  });

  test('(+) ASCII only: every special character is an escape', () => {
    const bytes = fs.readFileSync(path.join(PUBLIC, 'nav.js'));
    assert.equal(bytes.every((b) => b < 0x80), true);
  });

  test('(-) no side effects at import: the top level only declares (no call, no listener, no storage or history access)', () => {
    const top = code(read('nav.js')).split('\n').filter((l) => /^\S/.test(l));
    for (const line of top) assert.match(line, /^(export (const|function|let)|const|let|function|\}|\/\/|import\b)/, line);
  });

  test('(+) arrive() is the one of design 4.3: read and remove inside one try, check the entry, then the hand-off, then stamp', () => {
    const arrive = fnOf(code(read('nav.js')), 'export function arrive(');
    const order = ['window.sessionStorage', '.getItem(HAND_KEY)', '.removeItem(HAND_KEY)', 'readEntry(history.state)', 'readHandOff(raw, nikaTarget(location.href))', "history.replaceState({ nika: 1, back }, '')"];
    let at = -1;
    for (const part of order) {
      const i = arrive.indexOf(part);
      assert.ok(i > at, part);
      at = i;
    }
    assert.ok(arrive.indexOf('} catch') > arrive.indexOf('.removeItem(HAND_KEY)'), 'the removal is inside the try');
  });
});

// ---- the walkthroughs of design 4.11, with the real page code -----------------------------------------------------------------

describe('design 4.11 walkthroughs: app.js and session.js page code on the real nav.js, in one fake tab', () => {
  const APP = read('app.js');
  const SESSION = read('session.js');
  const NAMES = { [SID.busy]: 'fix-login', project: 'web-shop' };

  /** One document: its own window (listeners, the tab's sessionStorage) and document (listeners, title). */
  function newDoc(kind, tab) {
    const wl = {};
    const dl = {};
    const doc = {
      kind,
      skips: [], // the page's skip links and the elements they name (set by indexDoc and sessionDoc)
      ids: {},
      window: { sessionStorage: tab.storage, addEventListener(type, fn) { (wl[type] ??= []).push(fn); } },
      document: {
        title: '',
        addEventListener(type, fn) { (dl[type] ??= []).push(fn); },
        querySelectorAll(sel) { assert.equal(sel, 'a.skip[href^="#"]'); return doc.skips; },
        getElementById: (id) => doc.ids[id] ?? null,
      },
      fire(type, more = {}) { const e = { type, ...more }; for (const fn of wl[type] ?? []) fn(e); return e; },
      /** A click: the target and its ancestors, the document, the window; the default action (follow the link) is the tab's. */
      click(target, more = {}) {
        const e = { type: 'click', target, button: 0, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, ...more };
        for (let n = target; n; n = n.parent) for (const fn of n.listeners.click ?? []) fn(e);
        for (const fn of dl.click ?? []) fn(e);
        for (const fn of wl.click ?? []) fn(e);
        return e;
      },
      key(key, more = {}) {
        const e = { key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, target: { tagName: 'BODY' }, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, ...more };
        for (const fn of dl.keydown ?? []) fn(e);
        return e;
      },
    };
    return doc;
  }

  /** index.html: parseRoute, route, hereIndex, wireNav, singleKey and initKeys of app.js, booted as app.js boots them. */
  async function indexDoc(tab) {
    const N = await load();
    const doc = newDoc('index', tab);
    const back = mkLink('#dashboard', { 'data-nav-up': '' }, 'Dashboard');
    const h1 = new Node2('h1');
    const main = new Node2('main'); // index.html: <a class="skip" href="#main">, <main id="main" tabindex="-1">
    main.setAttribute('tabindex', '-1');
    main.tabIndex = -1;
    doc.skips = [mkLink('#main', { class: 'skip' }, 'Skip to content').a];
    // 0.6.0 (PSUX): the Settings pages index.html has (market and mcp are listed for later pages and have none yet)
    const built = ['appearance', 'models', 'compact', 'rc', 'perm', 'panes', 'fit', 'attach', 'tpl', 'plugins', 'skills'];
    doc.ids = { main, ...Object.fromEntries(built.map((sec) => [`s-${sec}`, new Node2('section')])) };
    doc.shown = []; // the Settings page each route() handed to settings.js
    const ctx = {
      ...N, isApp: true, MAC: false, backHint, wantsHelp, wantsBack, isTextEntry, navKey, openKbd() {},
      state: { route: { name: 'dashboard' }, projects: [{ key: KEY, name: NAMES.project }], settings: null },
      hooks: { enterSettings: (sec) => doc.shown.push(sec) }, render() {}, $$: () => [],
      $: (sel) => (sel === '[data-screen="project"] a.back' ? back.a : sel === '#proj-h' ? h1 : / h1$/.test(sel) ? { focus() {} } : null),
      window: doc.window, document: doc.document, location: tab.location, history: tab.history, projBack: null,
    };
    const heads = ['function parseRoute(', 'function route(', 'function hereIndex(', 'function wireNav(', 'function singleKey(', 'function initKeys('];
    const api = vm.runInNewContext(`${heads.map((x) => fnOf(APP, x)).join('\n')}\n({ route, wireNav, initKeys })`, ctx);
    doc.boot = () => {
      doc.window.addEventListener('hashchange', () => api.route());
      api.wireNav();
      api.initKeys();
      api.route(true);
    };
    Object.assign(doc, { N, ctx, back, links: [] });
    return doc;
  }

  /** session.html: setBackHref, setBack, applyBackLabel, subBack and wireBack of session.js, then the first poll's label writers. */
  async function sessionDoc(tab, { poll = NAMES } = {}) {
    const N = await load();
    const doc = newDoc('session', tab);
    const q = new URL(tab.location.href).searchParams;
    const SUB = q.has('agent');
    const sessionId = q.get('session');
    const projectKey = q.get('project');
    const back = mkLink('/#dashboard', { id: 'back', 'data-nav-up': '' }, 'Dashboard');
    const h1 = new Node2('h1', SUB ? 'Subagent' : 'Session');
    // session.html: "Skip to content" (#sess-main, a main with tabindex -1) and "Skip to message input" (#composer, a textarea)
    const main = new Node2('main');
    main.setAttribute('tabindex', '-1');
    main.tabIndex = -1;
    const composer = new Node2('textarea');
    composer.tabIndex = 0;
    doc.skips = [mkLink('#sess-main', { class: 'skip' }, 'Skip to content').a, mkLink('#composer', { class: 'skip skip-2' }, 'Skip to message input').a];
    doc.ids = { 'sess-main': main, composer };
    const els = { back: back.a, proj: back.span, 'sess-h': h1 };
    const ctx = {
      ...N, BACK: { ref: null }, SUB, sessionId, projectKey, PANE_ID: /^%\d{1,6}$/, MAC: false, backHint,
      $: (id) => els[id] ?? null, window: doc.window, document: doc.document, location: tab.location, history: tab.history,
    };
    const heads = ['function setBackHref(', 'function setBack(', 'function applyBackLabel(', 'function subBack(', 'function wireBack('];
    const api = vm.runInNewContext(`${heads.map((x) => fnOf(SESSION, x)).join('\n')}\n({ setBackHref, setBack, applyBackLabel, subBack, wireBack })`, ctx);
    doc.boot = () => {
      api.setBackHref(projectKey ? `/#project/${projectKey}` : '/#dashboard');
      api.setBack('Dashboard');
      api.wireBack();
      // the first poll (applyAgent): the name of the session, then the Back label writers
      if (SUB) {
        h1.textContent = 'a subagent';
        api.subBack({ name: poll[sessionId], live: true, pane: { id: '%12' } });
      } else {
        h1.textContent = poll[sessionId];
        api.applyBackLabel({ label: poll.project });
      }
    };
    Object.assign(doc, { N, ctx, back, h1 });
    return doc;
  }

  /**
   * One tab: its session history ({ url, state, doc } entries), its sessionStorage and the documents. index.html is one document
   * across its hash entries; each session.html entry is its own. A navigation the page asks for runs after the page code returns
   * (settle). A traversal to another document restores it from the back/forward cache (WKWebView, spike "Surprising" 1: pageshow
   * with persisted true, no script re-runs), or, with restore: 'reload', loads it again (Chromium, "Surprising" 2).
   */
  class Tab {
    constructor({ restore = 'bfcache' } = {}) {
      this.restore = restore;
      this.entries = [];
      this.i = -1;
      this.items = new Map();
      this.pending = null;
      const tab = this;
      const cur = () => new URL(tab.entries[tab.i].url);
      this.location = {
        get href() { return tab.entries[tab.i].url; },
        set href(u) { tab.pending = { url: new URL(u, tab.entries[tab.i].url).href }; },
        get pathname() { return cur().pathname; },
        get search() { return cur().search; },
        get hash() { return cur().hash; },
        set hash(v) { tab.pending = { url: new URL(`#${String(v).replace(/^#/, '')}`, tab.entries[tab.i].url).href }; },
        assign(u) { tab.pending = { url: new URL(u, tab.entries[tab.i].url).href }; },
      };
      this.history = {
        get state() { return tab.entries[tab.i].state; },
        get length() { return tab.entries.length; },
        replaceState(s, _t, u) {
          const e = tab.entries[tab.i];
          e.state = s;
          if (u !== undefined) e.url = new URL(u, e.url).href;
        },
        back() { tab.pending = { back: true }; },
        forward() { tab.pending = { forward: true }; }, // 0.6.0 (PSUX): the walkthrough of Settings pages goes forward again
      };
      this.storage = {
        getItem: (k) => (tab.items.has(k) ? tab.items.get(k) : null),
        setItem: (k, v) => { tab.items.set(k, String(v)); },
        removeItem: (k) => { tab.items.delete(k); },
      };
    }

    get doc() { return this.entries[this.i]?.doc ?? null; }

    get here() { const u = new URL(this.location.href); return u.pathname + u.search + u.hash; }

    show(doc) { Object.assign(globalThis, { window: doc.window, document: doc.document, location: this.location, history: this.history }); }

    async boot(entry) {
      entry.doc = new URL(entry.url).pathname === '/session.html' ? await sessionDoc(this) : await indexDoc(this);
      this.show(entry.doc);
      entry.doc.boot();
    }

    /** A new document with nothing of the page before it: a fresh launch, a typed address or the tray's w.navigate(url). */
    async load(url) {
      this.entries.length = this.i + 1;
      this.entries.push({ url: new URL(url, ORIGIN).href, state: null, doc: null });
      this.i += 1;
      await this.boot(this.entries[this.i]);
    }

    async settle() {
      while (this.pending) {
        const p = this.pending;
        this.pending = null;
        if (p.back || p.forward) {
          const from = this.doc;
          this.i += p.forward ? 1 : -1;
          const e = this.entries[this.i];
          if (e.doc === from) from.fire('hashchange');
          else if (this.restore === 'reload') await this.boot(e);
          else {
            this.show(e.doc);
            e.doc.fire('pageshow', { persisted: true });
          }
          continue;
        }
        const to = new URL(p.url);
        const now = new URL(this.location.href);
        // the same path and search: index.html's hash routes, or a fragment on a session page, is the same document
        const sameDoc = to.pathname === now.pathname && to.search === now.search && (this.doc.kind === 'index' ? to.pathname === '/' : to.hash !== '');
        if (sameDoc) {
          if (to.hash === now.hash) continue; // the same address: no new entry
          this.entries.length = this.i + 1;
          this.entries.push({ url: to.href, state: null, doc: this.doc });
          this.i += 1;
          this.doc.fire('hashchange');
          continue;
        }
        await this.load(to.href);
      }
    }

    /** A user's click on a link of the current document, and the link's default action unless a handler cancelled it. */
    async click(a, more) {
      const e = this.doc.click(a, more);
      if (!e.defaultPrevented) this.pending = { url: a.href };
      await this.settle();
      return e;
    }
  }

  for (const restore of ['bfcache', 'reload']) {
    test(`(+) 1 (${restore}): dashboard -> row -> session -> Back: the row hands off {dashboard}, the label says Dashboard, Back is history.back() to /#dashboard with its stamp`, async () => {
      const tab = new Tab({ restore });
      await tab.load('/#dashboard');
      assert.deepEqual(plain(tab.history.state), { nika: 1, back: null });
      tab.doc.ctx.go(`session.html?session=${SID.busy}&pane=%2512&project=${KEY}`); // app.js rowEl: the row click
      await tab.settle();
      assert.equal(tab.here, SESS);
      assert.deepEqual(plain(tab.history.state), { nika: 1, back: { kind: 'dashboard', name: 'Dashboard' } });
      const sess = tab.doc;
      assert.equal(sess.back.span.textContent, 'Dashboard', 'the hand-off label, not the project the poll names');
      assert.equal(sess.back.a.title, `Back to Dashboard (Alt+\u2190)`);
      assert.equal(tab.items.has(HAND), false);
      const e = await tab.click(sess.back.a);
      assert.equal(e.defaultPrevented, true, 'history.back(), not the fallback link');
      assert.equal(tab.here, '/#dashboard');
      assert.equal(tab.i, 0);
      assert.deepEqual(plain(tab.history.state), { nika: 1, back: null }, 'the stamp is intact');
    });

    test(`(+) 2 (${restore}): project -> session -> Settings -> Mod+[ -> Mod+[: back to the session labelled web-shop, then to the project page`, async () => {
      const tab = new Tab({ restore });
      await tab.load(`/#project/${KEY}`);
      const proj = tab.doc;
      assert.equal(proj.back.span.textContent, 'Dashboard', 'a fresh project page: the fallback label');
      const row = mkLink(`session.html?session=${SID.busy}&pane=%2512&project=${KEY}`);
      await tab.click(row.a); // a link on the project page (the session rows of its agents)
      assert.deepEqual(plain(tab.history.state), { nika: 1, back: WEB });
      assert.equal(tab.doc.back.span.textContent, 'web-shop');
      // Settings from the session page: "Change in Settings" (shortcuts.js) runs go('/#settings'); the session sidebar is NAV-2
      tab.doc.ctx.go('/#settings');
      await tab.settle();
      assert.equal(tab.here, '/#settings/appearance', '0.6.0 (PSUX): bare #settings is shown as Appearance under its own address');
      assert.deepEqual(plain(tab.history.state), { nika: 1, back: { kind: 'session', name: 'fix-login' } });
      const set = tab.doc.key('ArrowLeft', { altKey: true });
      assert.equal(set.defaultPrevented, true);
      await tab.settle();
      assert.equal(tab.here, SESS, 'Mod+[ on Settings went back to the session');
      assert.equal(tab.doc.back.span.textContent, 'web-shop', 'that entry\'s stamp still names the project');
      assert.deepEqual(plain(tab.history.state), { nika: 1, back: WEB });
      await tab.click(tab.doc.back.a); // Mod+[ on the session page clicks #back (onPageKey)
      assert.equal(tab.here, `/#project/${KEY}`);
      assert.equal(tab.i, 0);
      assert.equal(tab.doc.back.span.textContent, 'Dashboard');
    });
  }

  test('(+) 3: fresh launch -> toast "Open session" (plain location.href) -> Back: no hand-off, today\'s label, the fallback to the project, then the Dashboard fallback', async () => {
    const tab = new Tab();
    await tab.load(`/#project/${KEY}`);
    tab.doc.ctx.location.href = `session.html?session=${SID.busy}&pane=%2512&project=${KEY}`; // project.js toast action
    await tab.settle();
    assert.deepEqual(plain(tab.history.state), { nika: 1, back: null });
    assert.equal(tab.doc.back.span.textContent, 'web-shop', 'applyBackLabel: today\'s label');
    assert.equal(tab.doc.back.a.title, `Back to web-shop (Alt+\u2190)`);
    const e = await tab.click(tab.doc.back.a);
    assert.equal(e.defaultPrevented, false, 'the fallback link');
    assert.equal(tab.here, `/#project/${KEY}`);
    assert.equal(tab.i, 2, 'a new entry, not a traversal');
    assert.deepEqual(plain(tab.history.state), { nika: 1, back: null });
    assert.equal(tab.doc.back.span.textContent, 'Dashboard');
    await tab.click(tab.doc.back.a);
    assert.equal(tab.here, '/#dashboard');
    assert.equal(tab.i, 3);
  });

  test('(+) 4: the tray opens web-shop while a session page shows: no hand-off (a stale key is removed), Dashboard label, Back goes to #dashboard, not to the session', async () => {
    const tab = new Tab();
    await tab.load(SESS);
    tab.items.set(HAND, hand(`/#project/${KEY}`, { kind: 'session', name: 'stale' }).replace('"nika":1', '"nika":1,"x":0'));
    await tab.load(`/#project/${KEY}`); // lib.rs w.navigate(url): a new document, no page code on the way out
    assert.equal(tab.items.has(HAND), false);
    assert.deepEqual(plain(tab.history.state), { nika: 1, back: null });
    assert.equal(tab.doc.back.span.textContent, 'Dashboard');
    const e = await tab.click(tab.doc.back.a);
    assert.equal(e.defaultPrevented, false);
    assert.equal(tab.here, '/#dashboard');
    assert.equal(tab.i, 2);
  });

  test('(+) 5: subagent from its session -> Back is history.back() to the parent window; from a stale link, the fallback to the parent window with the parent\'s name', async () => {
    const tab = new Tab();
    await tab.load(SESS);
    const parent = tab.doc;
    assert.equal(parent.h1.textContent, 'fix-login');
    await tab.click(mkLink(`session.html?session=${SID.busy}&agent=${AG}&project=${KEY}`).a); // dash-model.js subagentHref
    assert.equal(tab.here, SUBA);
    assert.deepEqual(plain(tab.history.state), { nika: 1, back: { kind: 'session', name: 'fix-login' } });
    assert.equal(tab.doc.back.span.textContent, 'fix-login');
    assert.equal(new URL(tab.doc.back.a.href).pathname, '/session.html', 'subBack still sets the fallback to the parent window');
    await tab.click(tab.doc.back.a);
    assert.equal(tab.doc, parent);
    assert.equal(tab.i, 0);

    const stale = new Tab();
    await stale.load(SUBA);
    assert.deepEqual(plain(stale.history.state), { nika: 1, back: null });
    assert.equal(stale.doc.back.span.textContent, 'fix-login', 'subBack: the parent\'s name');
    const e = await stale.click(stale.doc.back.a);
    assert.equal(e.defaultPrevented, false);
    assert.equal(stale.here, SESS, 'the parent\'s window, with its live pane and the project');
    assert.deepEqual(plain(stale.history.state), { nika: 1, back: null });
  });

  test('(+) 5b: in the subagent view the history label is not overwritten by the poll (subBack keeps only the href)', async () => {
    const tab = new Tab();
    await tab.load(SESS);
    tab.doc.ctx.go(`session.html?session=${SID.busy}&agent=${AG}&project=${KEY}`);
    await tab.settle();
    // the poll after the hand-off names the parent differently: the history label stays as the user saw it
    const sub = tab.doc;
    assert.equal(sub.back.span.textContent, 'fix-login');
    sub.ctx.subBack({ name: 'renamed-later', live: false });
    assert.equal(sub.back.span.textContent, 'fix-login');
    assert.equal(sub.back.a.href, `${ORIGIN}/session.html?session=${SID.busy}&project=${KEY}`, 'the fallback follows the parent, now without a pane');
  });

  // -- 0.6.0 (NAV): skip links add no history entry; the session page arrives again on a fragment entry
  const ROW = `session.html?session=${SID.busy}&pane=%2512&project=${KEY}`;
  const seen = (tab) => ({ here: tab.here, length: tab.history.length, state: plain(tab.history.state) });

  for (const restore of ['bfcache', 'reload']) {
    test(`(+) 6 (${restore}): project -> Start -> session -> each skip link -> Back: focus moves, the address, history.length and the stamp stay, and one Back press is history.back() to the project under the same label`, async () => {
      const tab = new Tab({ restore });
      await tab.load(`/#project/${KEY}`);
      tab.doc.ctx.go(ROW); // project.js Start / Resume: the session window through go()
      await tab.settle();
      const sess = tab.doc;
      assert.equal(sess.back.span.textContent, 'web-shop');
      const before = seen(tab);
      assert.deepEqual(before.state, { nika: 1, back: WEB });
      for (const [i, id] of [[0, 'sess-main'], [1, 'composer']]) {
        focus.el = null;
        const e = await tab.click(sess.skips[i]);
        assert.equal(e.defaultPrevented, true, id);
        assert.equal(focus.el, sess.ids[id], id);
        assert.equal(tab.doc, sess, id);
        assert.deepEqual(seen(tab), before, `${id}: no new entry`);
      }
      assert.deepEqual(plain(sess.ctx.BACK.ref), WEB);
      assert.equal(sess.back.span.textContent, 'web-shop');
      assert.equal(sess.back.a.title, 'Back to web-shop (Alt+\u2190)');
      const e = await tab.click(sess.back.a);
      assert.equal(e.defaultPrevented, true, 'history.back(), at the first press');
      assert.equal(tab.here, `/#project/${KEY}`);
      assert.equal(tab.i, 0);
    });
  }

  // 0.6.0 (PSUX, design-060-psux 1.3): settings.js switches a page with history.replaceState(history.state, '', '#settings/<id>')
  // (pinned by test/settings-pages.test.js); here that call is made by hand, to walk Back, Forward and reload over it.
  for (const restore of ['bfcache', 'reload']) {
    test(`(+) 8 (${restore}): dashboard -> Mod+, -> two page switches -> Mod+[ leaves Settings in one press; Forward and reload come back to the last page shown`, async () => {
      const tab = new Tab({ restore });
      await tab.load('/#dashboard');
      tab.doc.key(',', { ctrlKey: true });
      await tab.settle();
      assert.equal(tab.here, '/#settings/appearance', 'bare #settings is Appearance under its own address');
      assert.deepEqual(plain(tab.history.state), { nika: 1, back: { kind: 'dashboard', name: 'Dashboard' } });
      const length = tab.history.length;
      for (const sec of ['models', 'plugins']) tab.history.replaceState(tab.history.state, '', `#settings/${sec}`);
      assert.deepEqual([tab.here, tab.history.length], ['/#settings/plugins', length], 'a switch adds no entry');
      assert.deepEqual(plain(tab.history.state), { nika: 1, back: { kind: 'dashboard', name: 'Dashboard' } }, 'and keeps the stamp');
      const e = tab.doc.key('ArrowLeft', { altKey: true });
      assert.equal(e.defaultPrevented, true);
      await tab.settle();
      assert.equal(tab.here, '/#dashboard', 'one Back press leaves Settings');
      assert.equal(tab.doc.ctx.state.route.name, 'dashboard');
      tab.history.forward();
      await tab.settle();
      assert.equal(tab.here, '/#settings/plugins', 'Forward: the entry carries the last page shown');
      assert.deepEqual(plain(tab.doc.ctx.state.route), { name: 'settings', sec: 'plugins' });
      assert.equal(tab.doc.shown.at(-1), 'plugins');
      await tab.boot(tab.entries[tab.i]); // a reload (Cmd+R) of this entry
      assert.equal(tab.here, '/#settings/plugins', 'reload: the page comes back from the address');
      assert.deepEqual(plain(tab.doc.ctx.state.route), { name: 'settings', sec: 'plugins' });
      assert.deepEqual(tab.doc.shown, ['plugins']);
      assert.deepEqual(plain(tab.history.state), { nika: 1, back: { kind: 'dashboard', name: 'Dashboard' } });
    });
  }

  test('(\u2212) 8: a page address from another nika page (a project link to #settings/plugins) is one new entry whose Back returns there; an unknown one is not followed', async () => {
    const tab = new Tab();
    await tab.load(`/#project/${KEY}`);
    const length = tab.history.length;
    await tab.click(mkLink('#settings/plugins').a);
    assert.deepEqual([tab.here, tab.history.length], ['/#settings/plugins', length + 1]);
    assert.deepEqual(plain(tab.history.state), { nika: 1, back: WEB }, 'wireLinks handed the project over');
    assert.equal(tab.doc.shown.at(-1), 'plugins');
    tab.doc.key('ArrowLeft', { altKey: true });
    await tab.settle();
    assert.equal(tab.here, `/#project/${KEY}`);
    const before = tab.history.length;
    tab.doc.ctx.go('#settings/nope');
    await tab.settle();
    assert.deepEqual([tab.here, tab.history.length], [`/#project/${KEY}`, before], 'go() refuses an id that is not listed');
  });

  test('(+) 7: index.html: the skip link on Settings and on the project page keeps that screen (no entry, no fall to the dashboard) and focuses main', async () => {
    const tab = new Tab();
    for (const [at, name] of [['/#settings', 'settings'], [`/#project/${KEY}`, 'project']]) {
      await tab.load(at);
      const doc = tab.doc;
      const before = seen(tab);
      focus.el = null;
      const e = await tab.click(doc.skips[0]);
      assert.equal(e.defaultPrevented, true, at);
      assert.equal(focus.el, doc.ids.main, at);
      assert.equal(tab.doc, doc, at);
      assert.equal(doc.ctx.state.route.name, name, at);
      assert.deepEqual(seen(tab), before, `${at}: no new entry`);
    }
  });

  /** dashboard -> row -> session (stamped { dashboard }), then a fragment entry made by hand (as if typed), with no stamp. */
  async function fragmentEntry() {
    const tab = new Tab();
    await tab.load('/#dashboard');
    tab.doc.ctx.go(ROW);
    await tab.settle();
    const sess = tab.doc;
    assert.deepEqual(plain(sess.ctx.BACK.ref), { kind: 'dashboard', name: 'Dashboard' });
    assert.equal(sess.back.span.textContent, 'Dashboard');
    tab.location.assign('#note');
    await tab.settle();
    assert.equal(tab.doc, sess, 'a fragment: the same document');
    assert.equal(tab.i, 2);
    return { tab, sess };
  }

  test('(+) 8: after a fragment entry with no stamp, the session page has no ref, and Back is the fallback link (no preventDefault, no history.back())', async () => {
    const { tab, sess } = await fragmentEntry();
    assert.equal(sess.ctx.BACK.ref, null, 'arrived again on hashchange: the new entry has no stamp of its own');
    assert.deepEqual(plain(tab.history.state), { nika: 1, back: null });
    const e = await tab.click(sess.back.a);
    assert.equal(e.defaultPrevented, false);
    assert.equal(tab.here, `/#project/${KEY}`, 'the fallback href');
    assert.equal(tab.i, 3, 'a new entry, not a traversal');
  });

  test('(+) 8b: a traversal back from that fragment entry to the stamped entry restores BACK.ref and its label', async () => {
    const { tab, sess } = await fragmentEntry();
    sess.ctx.applyBackLabel({ label: 'web-shop' }); // the next poll writes today's label on the entry without a ref
    assert.equal(sess.back.span.textContent, 'web-shop');
    tab.history.back();
    await tab.settle();
    assert.equal(tab.i, 1);
    assert.equal(tab.doc, sess);
    assert.deepEqual(plain(sess.ctx.BACK.ref), { kind: 'dashboard', name: 'Dashboard' });
    assert.equal(sess.back.span.textContent, 'Dashboard');
    assert.equal(sess.back.a.title, 'Back to Dashboard (Alt+\u2190)');
    const e = await tab.click(sess.back.a);
    assert.equal(e.defaultPrevented, true, 'history.back() again');
    assert.equal(tab.here, '/#dashboard');
  });
});
