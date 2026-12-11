// 0.6.0 (NAV): the one sidebar of the app tier, public/side.js, and its stylesheets (design-060-nav 1, 2.3, 2.8, 3.3, 3.5, 7.5).
// side.js runs here as a module on a small fake page (test/fake-dom.js plus the few element methods side.js asks for); the
// markup and the CSS are read as files. Synthetic names only.
import { test, describe, before, after, beforeEach, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { El, installDom, focus } from './fake-dom.js';

const PUBLIC = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public');
const read = (f) => fs.readFileSync(path.join(PUBLIC, f), 'utf8');
const code = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|\s)\/\/[^\n]*/g, '$1');
let loads = 0;
const load = () => import(`../public/side.js?t=${++loads}`);
const nav = () => import(`../public/nav.js?t=${++loads}`);

const ORIGIN = 'http://127.0.0.1:4100';
const KEY = '0123456789abcdef';
const KEY2 = 'fedcba9876543210';
const FULL_MEDIA = '(max-width: 900px)';
const SAVE_FAILED = 'Could not save the sidebar setting. The sidebar is back as it was.';
const TOO_NARROW = 'The window is too narrow for the full sidebar.';

/** An element with what side.js and nav.js ask of one: ids, the few selectors they use, contains, closest and href. */
class Node3 extends El {
  get id() { return this.attrs.id ?? ''; }

  contains(n) {
    for (let x = n; x; x = x.parent) if (x === this) return true;
    return false;
  }

  matchesSel(sel) {
    if (sel === 'kbd[data-mod]') return this.tag === 'kbd' && 'data-mod' in this.attrs;
    if (sel === '[data-nav]') return 'data-nav' in this.attrs;
    const fk = /^\[data-fk="([^"]+)"\]$/.exec(sel);
    if (fk) return this.attrs['data-fk'] === fk[1];
    throw new Error(`selector not in the rig: ${sel}`);
  }

  querySelectorAll(sel) { return this.all((n) => n instanceof Node3 && n.matchesSel(sel)); }

  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }

  closest(sel) {
    assert.equal(sel, 'a[href]');
    for (let n = this; n; n = n.parent) if (n.tag === 'a' && 'href' in n.attrs) return n;
    return null;
  }

  get href() { return new URL(this.attrs.href, globalThis.location.href).href; }
}

const el = (tag, attrs = {}, ...kids) => {
  const e = new Node3(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'text') e.textContent = v;
    else e.setAttribute(k, v);
  }
  e.append(...kids);
  return e;
};

/**
 * One page with the sidebar markup of index.html / session.html (the ids side.js reads), a window and a document. `media` is the
 * rail link's value as the server sent it; `narrow` is what matchMedia('(max-width: 900px)') answers.
 */
function page({ media = FULL_MEDIA, narrow = false, url = '/#dashboard', current = null } = {}) {
  const link = { id: 'side-rail', media };
  const tg = el('button', { type: 'button', class: 'btn ghost side-tg', id: 'side-tg', 'aria-controls': 'side', 'aria-expanded': 'true', 'aria-label': 'Sidebar' });
  const dash = el('a', { href: '#dashboard', 'data-nav': 'dashboard', title: 'Dashboard' }, el('span', { class: 'label', text: 'Dashboard' }), el('kbd', { 'data-mod': '1' }));
  const sett = el('a', { href: '#settings', 'data-nav': 'settings', title: 'Settings' }, el('span', { class: 'label', text: 'Settings' }), el('kbd', { 'data-mod': ',' }));
  if (current) (current === 'dashboard' ? dash : sett).setAttribute('aria-current', 'page');
  const add = el('button', { type: 'button', id: 'side-add' });
  const side = el('nav', { class: 'side', id: 'side' },
    el('div', { class: 'brand' }, el('b', { text: 'nika' }), el('span', { id: 'brand-ver' }), tg),
    el('div', { class: 'nav' }, dash, sett),
    el('div', { class: 'side-h' }, el('h2', { id: 'side-p', text: 'Projects' }), add),
    el('div', { class: 'side-hint', id: 'side-hint', hidden: '' }),
    el('ul', { class: 'side-projects', id: 'side-projects', 'aria-busy': 'true' }),
    el('div', { class: 'side-det', id: 'side-det', hidden: '' }, el('ul', { class: 'side-projects', id: 'side-detected' })),
    el('div', { class: 'side-foot' }, el('div', { class: 'env', id: 'env' })));
  const ids = (id) => (id === 'side-rail' ? link : side.all((n) => n.attrs.id === id)[0] ?? (side.attrs.id === id ? side : null));
  const listeners = { doc: {}, win: {} };
  const on = (bag) => (type, fn) => { (bag[type] ??= []).push(fn); };
  const items = new Map();
  const log = { set: [], removed: [], assigned: [] };
  let dialog = null;
  const doc = {
    getElementById: ids,
    querySelector(sel) {
      if (sel === 'dialog[open]') return dialog;
      const m = /^#side-detected li:nth-child\((\d+)\) a$/.exec(sel);
      if (m) return ids('side-detected').kids[Number(m[1]) - 1]?.all((n) => n.tag === 'a')[0] ?? null;
      throw new Error(`selector not in the rig: ${sel}`);
    },
    addEventListener: on(listeners.doc),
    get activeElement() { return focus.el; },
  };
  const loc = {
    href: new URL(url, ORIGIN).href,
    get pathname() { return new URL(this.href).pathname; },
    get search() { return new URL(this.href).search; },
    get hash() { return new URL(this.href).hash; },
    assign(u) { log.assigned.push(u); },
  };
  const win = {
    addEventListener: on(listeners.win),
    matchMedia: (q) => (q === FULL_MEDIA ? { matches: narrow, media: q } : null),
    sessionStorage: {
      getItem: (k) => (items.has(k) ? items.get(k) : null),
      setItem(k, v) { log.set.push([k, v]); items.set(k, String(v)); },
      removeItem(k) { log.removed.push(k); items.delete(k); },
    },
  };
  Object.assign(globalThis, { window: win, location: loc });
  const key = (k, more = {}) => {
    const e = { type: 'keydown', key: k, code: k === '\\' ? 'Backslash' : '', metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, repeat: false, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, ...more };
    for (const fn of listeners.doc.keydown ?? []) fn(e);
    return e;
  };
  /** A click as a browser dispatches it: the target and its ancestors, then the window; then the default action of a link. */
  const click = (target, more = {}) => {
    const e = { type: 'click', target, button: 0, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, ...more };
    for (let n = target; n; n = n.parent) for (const fn of n.listeners.click ?? []) fn(e);
    for (const fn of listeners.win.click ?? []) fn(e);
    const a = target.closest('a[href]');
    if (!e.defaultPrevented && a) loc.href = a.href; // the link's default action: the address changes
    return e;
  };
  const pageshow = async (persisted) => {
    for (const fn of listeners.win.pageshow ?? []) await fn({ type: 'pageshow', persisted });
  };
  return {
    link, tg, dash, sett, add, side, ids, doc, win, loc, items, log, key, click, pageshow, listeners,
    openDialog: () => { dialog = {}; },
  };
}

/** createSide's options for one page; every call is recorded. `saves` answers each save in turn (a function, a value or an Error). */
function opts(p, { kind = 'index', mac = false, pass = false, saves = [], loads: loadAnswers = [] } = {}) {
  const rec = { saves: [], notes: [], added: 0, detected: [], loads: 0 };
  const answer = async (list, fallback) => {
    const a = list.length ? list.shift() : fallback;
    const v = typeof a === 'function' ? await a() : a;
    if (v instanceof Error) throw v;
    return v;
  };
  const o = {
    doc: p.doc, mac, passthrough: () => pass,
    projectHref: kind === 'index' ? (k) => `#project/${k}` : (k) => `/#project/${k}`,
    detectedHref: kind === 'index' ? '#dashboard' : '/#dashboard',
    onDetected: kind === 'index' ? (r, e) => { e.preventDefault(); rec.detected.push(r.key); } : null,
    onAdd: () => { rec.added += 1; },
    notify: (m, k) => rec.notes.push([m, k]),
    save: (side) => { rec.saves.push(side); return answer(saves, { status: 200, body: { ui: { sidebar: side } } }); },
    load: () => { rec.loads += 1; return answer(loadAnswers, { status: 200, body: { ui: { sidebar: 'full' } } }); },
  };
  return { o, rec };
}

const settle = () => new Promise((r) => setImmediate(r));
/** A save whose answer the test gives later: `release(value)`. */
function deferred() {
  let release;
  const promise = new Promise((r) => { release = r; });
  return { fn: () => promise, release };
}

const GLOBALS = ['window', 'location', 'document', 'Node', 'CSS'];
let saved;
let restoreDom;
beforeEach(() => {
  saved = Object.fromEntries(GLOBALS.map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
  restoreDom = installDom({ createElement: (tag) => new Node3(tag), createTextNode: (t) => new Node3('#text', t), createElementNS: (ns, tag) => new Node3(tag) });
  globalThis.CSS = { escape: (s) => String(s) };
  focus.el = null;
});
afterEach(() => {
  restoreDom();
  for (const k of GLOBALS) {
    if (saved[k]) Object.defineProperty(globalThis, k, saved[k]);
    else delete globalThis[k];
  }
});

const PROJECTS = [{ key: KEY, name: 'web-shop', dir: '/work/web-shop' }, { key: KEY2, name: 'fix-login', dir: '/work/fix-login' }];
const group = (key, label, root, project, counts) => ({ key, label, root, project, counts: { attn: 0, idle: 0, busy: 0, ended: 0, live: 0, ...counts } });
const GROUPS = [
  group(KEY, 'web-shop', '/work/web-shop', PROJECTS[0], { attn: 2, live: 3 }),
  group(KEY2, 'fix-login', '/work/fix-login', PROJECTS[1], { live: 1 }),
  group('d0', 'orbit-app', '/other/orbit-app', null, { attn: 1, live: 2 }),
];
const ME = { tmux: true, claude: false, version: '0.6.0' };
const rowLinks = (p, id) => p.ids(id).kids.map((li) => li.all((n) => n.tag === 'a')[0]);

// ---- the module --------------------------------------------------------------------------------------------------------------

describe('side.js: the module', () => {
  test('(+) importing it touches nothing: no document, no window at import', async () => {
    delete globalThis.window;
    delete globalThis.document;
    const m = await load();
    assert.equal(typeof m.createSide, 'function');
    assert.equal(typeof m.sideLink, 'function');
  });

  test('(+) it imports h and icon, DETECTED_MAX and sidebarModel, wantsSideToggle, sideHint and CMD, and nothing else', () => {
    const src = code(read('side.js'));
    const imports = [...src.matchAll(/^import \{([^}]*)\} from '([^']+)';$/gm)].map((m) => [m[2], m[1].split(',').map((s) => s.trim()).filter(Boolean).sort()]);
    assert.deepEqual(imports, [
      ['./dom.js', ['h', 'icon']],
      ['./dash-model.js', ['DETECTED_MAX', 'sidebarModel']],
      ['./shortcuts.js', ['CMD', 'sideHint', 'wantsSideToggle']],
    ]);
    assert.equal(/^import\b/m.test(src.replace(/^import \{[^}]*\} from '[^']+';$/gm, '')), false, 'no other import');
  });

  test('(-) ASCII only, no HTML-parsing sink, no inline style, no window.name, no storage of its own', () => {
    const raw = read('side.js');
    assert.doesNotMatch(raw, /[^\x09\x0a\x20-\x7e]/);
    const src = code(raw);
    assert.doesNotMatch(src, new RegExp(['inner', 'HTML|outer', 'HTML|insertAdjacent', 'HTML'].join(''), 'i'));
    assert.doesNotMatch(src, /style\s*[:=.]|setAttribute\(\s*'style'/);
    assert.doesNotMatch(src, /window\.name|\bname\s*=/);
    assert.doesNotMatch(src, /localStorage|sessionStorage|indexedDB|document\.cookie/);
    assert.doesNotMatch(src, /\bfetch\(|\/api\//, 'the page passes save and load in; side.js asks the server nothing itself');
  });
});

// ---- render: the rows, per page ---------------------------------------------------------------------------------------------

describe('side.js render: the rows and hrefs per page', () => {
  test('(+) index: project rows link to #project/<key>, the current one has aria-current="page", Detected rows run onDetected', async () => {
    const { createSide } = await load();
    const p = page();
    const { o, rec } = opts(p);
    const side = createSide(o);
    side.render({ projects: PROJECTS, groups: GROUPS, me: ME, current: KEY2 });
    const rows = rowLinks(p, 'side-projects');
    assert.deepEqual(rows.map((a) => a.attrs.href), [`#project/${KEY}`, `#project/${KEY2}`]);
    assert.deepEqual(rows.map((a) => a.attrs['aria-current'] ?? null), [null, 'page']);
    assert.deepEqual(rows.map((a) => a.attrs['data-fk']), [`side:${KEY}`, `side:${KEY2}`]);
    const [det] = rowLinks(p, 'side-detected');
    assert.equal(det.attrs.href, '#dashboard');
    assert.equal(det.attrs.title, 'Show orbit-app on the dashboard, needs you: 1');
    const e = p.click(det);
    assert.equal(e.defaultPrevented, true);
    assert.deepEqual(rec.detected, ['d0']);
  });

  test('(+) session: project rows link to /#project/<key>; Detected rows are /#dashboard links with no click handler of their own', async () => {
    const { createSide } = await load();
    const p = page({ url: `/session.html?session=x` });
    const { o } = opts(p, { kind: 'session' });
    createSide(o).render({ projects: PROJECTS, groups: GROUPS, me: ME, current: '' });
    assert.deepEqual(rowLinks(p, 'side-projects').map((a) => a.attrs.href), [`/#project/${KEY}`, `/#project/${KEY2}`]);
    const [det] = rowLinks(p, 'side-detected');
    assert.equal(det.attrs.href, '/#dashboard');
    assert.equal(det.listeners.click, undefined, 'the link is followed');
  });

  test('(-) session: no row has aria-current', async () => {
    const { createSide } = await load();
    const p = page();
    const { o } = opts(p, { kind: 'session' });
    createSide(o).render({ projects: PROJECTS, groups: GROUPS, me: ME, current: '' });
    for (const a of [...rowLinks(p, 'side-projects'), ...rowLinks(p, 'side-detected')]) assert.equal(a.attrs['aria-current'], undefined);
  });

  test('(+) the header + and each Detected + call onAdd() with no argument', async () => {
    const { createSide } = await load();
    const p = page();
    const { o, rec } = opts(p);
    let args = null;
    o.onAdd = (...a) => { args = a; rec.added += 1; };
    createSide(o).render({ projects: PROJECTS, groups: GROUPS, me: ME, current: '' });
    p.add.click();
    const plus = p.ids('side-detected').kids[0].all((n) => n.tag === 'button')[0];
    assert.equal(plus.attrs.title, 'Add orbit-app as a project');
    plus.click();
    assert.equal(rec.added, 2);
    assert.deepEqual(args, []);
  });

  test('(+) loading: aria-busy stays true while projects is null, then false for an array, also an empty one, which shows the hint', async () => {
    const { createSide } = await load();
    const p = page();
    const side = createSide(opts(p).o);
    const list = p.ids('side-projects');
    side.render({ projects: null, groups: [], me: null, current: '' });
    assert.equal(list.attrs['aria-busy'], 'true');
    assert.equal(p.ids('side-hint').hidden, true, 'no hint while loading');
    assert.equal(list.hidden, false);
    side.render({ projects: [], groups: [], me: null, current: '' });
    assert.equal(list.attrs['aria-busy'], 'false');
    assert.equal(p.ids('side-hint').hidden, false, 'the "No projects yet" hint');
    assert.equal(list.hidden, true);
    side.render({ projects: PROJECTS, groups: GROUPS, me: ME, current: '' });
    assert.equal(list.attrs['aria-busy'], 'false');
    assert.equal(p.ids('side-hint').hidden, true);
    assert.equal(list.hidden, false);
    assert.equal(p.ids('side-det').hidden, false);
  });

  test('(-) the same model twice draws once; (+) a change of count, name, me or Detected redraws', async () => {
    const { createSide } = await load();
    const p = page();
    const side = createSide(opts(p).o);
    const list = p.ids('side-projects');
    let draws = 0;
    const replace = list.replaceChildren.bind(list);
    list.replaceChildren = (...n) => { draws += 1; replace(...n); };
    const args = { projects: PROJECTS, groups: GROUPS, me: ME, current: '' };
    side.render(args);
    side.render({ ...args });
    assert.equal(draws, 1);
    const more = (counts) => GROUPS.map((g, i) => (i === 0 ? { ...g, counts: { ...g.counts, ...counts } } : g));
    side.render({ ...args, groups: more({ attn: 3 }) });
    assert.equal(draws, 2, 'a count');
    side.render({ ...args, groups: more({ attn: 3 }), projects: [{ ...PROJECTS[0], name: 'web-shop-2' }, PROJECTS[1]] });
    assert.equal(draws, 3, 'a name');
    side.render({ ...args, groups: more({ attn: 3 }), projects: [{ ...PROJECTS[0], name: 'web-shop-2' }, PROJECTS[1]], me: { ...ME, claude: true } });
    assert.equal(draws, 4, 'me');
    side.render({ ...args, groups: [...more({ attn: 3 }), group('d1', 'lamp-api', '/other/lamp-api', null, { live: 1 })], projects: [{ ...PROJECTS[0], name: 'web-shop-2' }, PROJECTS[1]], me: { ...ME, claude: true } });
    assert.equal(draws, 5, 'Detected');
  });

  test('(+) the version and the environment dots come from me; nothing without an answer', async () => {
    const { createSide } = await load();
    const p = page();
    const side = createSide(opts(p).o);
    side.render({ projects: [], groups: [], me: ME, current: '' });
    assert.equal(p.ids('brand-ver').textContent, '0.6');
    const [tmux, claude, ver] = p.ids('env').kids;
    assert.deepEqual([tmux.textContent, tmux.attrs.title, tmux.className], ['tmux ready', 'tmux ready', 'env-ok']);
    assert.deepEqual([claude.textContent, claude.attrs.title, claude.className], ['claude missing', 'claude missing', 'env-bad']);
    assert.equal(ver.textContent, 'nika 0.6.0 \u00b7 app');
    assert.equal(ver.attrs.title, undefined, 'the version line is text with no dot: no title');
    side.render({ projects: [], groups: [], me: { tmux: false, claude: true, version: '0.6.0' }, current: '' });
    const [t2, c2] = p.ids('env').kids;
    assert.deepEqual([t2.attrs.title, c2.attrs.title], ['tmux missing', 'claude ready']);
    side.render({ projects: [], groups: [], me: null, current: '' });
    assert.equal(p.ids('env').kids.length, 0);
    assert.equal(p.ids('brand-ver').textContent, '');
  });
});

// ---- the Detected list (migrated from test/dash-model.test.js, F1b: same assertions on side.js) ---------------------------------

describe('side.js render: the Detected list shows 8 rows, then an "N more" button (F1b)', () => {
  const rig = async (n, { me = null } = {}) => {
    const { createSide } = await load();
    const p = page();
    const groups = Array.from({ length: n }, (_, i) => group(`d${String(i).padStart(2, '0')}`, `repo-${String(i).padStart(2, '0')}`, `/r/${i}`, null, { live: n - i }));
    const side = createSide(opts(p).o);
    side.render({ projects: [], groups, me, current: '' });
    return { p, side };
  };
  const lis = (r) => r.p.ids('side-detected').kids;
  const moreBtn = (r) => lis(r).flatMap((li) => li.all((x) => x.tag === 'button')).find((x) => x.attrs['data-fk'] === 'det-more');

  test('(+) 11 detected repositories: 8 rows with their Add buttons, then one button that counts the other 3', async () => {
    const r = await rig(11);
    assert.equal(lis(r).filter((li) => li.className === 'has-act').length, 8);
    assert.equal(lis(r).length, 9);
    assert.equal(lis(r)[8].className, 'side-more');
    assert.equal(moreBtn(r).textContent, '3 more');
    assert.equal(moreBtn(r).attrs['aria-label'], 'Show 3 more detected repositories');
    assert.equal(r.p.ids('side-det').hidden, false);
  });

  test('(+) one hidden repository: the label says "repository", in the singular', async () => {
    const r = await rig(9);
    assert.equal(moreBtn(r).textContent, '1 more');
    assert.equal(moreBtn(r).attrs['aria-label'], 'Show 1 more detected repository');
  });

  test('(+) pressing it shows the rest, drops the button and puts focus on the first row that was behind it', async () => {
    const r = await rig(11);
    moreBtn(r).click();
    assert.equal(lis(r).filter((li) => li.className === 'has-act').length, 11);
    assert.equal(moreBtn(r), undefined);
    assert.equal(focus.el, lis(r)[8].all((n) => n.tag === 'a')[0]);
    assert.equal(focus.el.attrs['data-fk'], 'det:d08');
  });

  test('(+) once expanded, it stays expanded across redraws', async () => {
    const r = await rig(11);
    moreBtn(r).click();
    r.side.render({ projects: [{ key: KEY, name: 'web-shop', dir: '/work/web-shop' }], groups: Array.from({ length: 11 }, (_, i) => group(`d${String(i).padStart(2, '0')}`, `repo-${String(i).padStart(2, '0')}`, `/r/${i}`, null, { live: 11 - i })), me: null, current: '' });
    assert.equal(lis(r).length, 11);
    assert.equal(moreBtn(r), undefined);
  });

  test('(-) 8 or fewer detected repositories: no button; none at all: the Detected block is hidden', async () => {
    const r = await rig(8);
    assert.equal(lis(r).length, 8);
    assert.equal(moreBtn(r), undefined);
    const none = await rig(0);
    assert.equal(none.p.ids('side-det').hidden, true);
  });

  test('(+) a redraw keeps focus on the row it was on, by its data-fk', async () => {
    const { createSide } = await load();
    const p = page();
    const side = createSide(opts(p).o);
    side.render({ projects: PROJECTS, groups: GROUPS, me: ME, current: '' });
    focus.el = rowLinks(p, 'side-projects')[1];
    side.render({ projects: PROJECTS, groups: GROUPS.map((g) => ({ ...g, counts: { ...g.counts, live: 5 } })), me: ME, current: '' });
    const now = rowLinks(p, 'side-projects')[1];
    assert.notEqual(now, null);
    assert.equal(focus.el, now, 'the new node with the same data-fk');
  });
});

// ---- the rail titles (migrated from test/tooltips.test.js: a row's title is its accessible name, count included) ---------------

describe('side.js render: a row\'s title is its accessible name, count included (the rail shows only the badge)', () => {
  const rail = async ({ projects = [], detected = [] }) => {
    const { createSide } = await load();
    const p = page();
    const regs = projects.map((x, i) => ({ key: `p${i}`, name: x.name, dir: `/work/${x.name}` }));
    const groups = [
      ...projects.map((x, i) => group(`p${i}`, x.name, regs[i].dir, regs[i], { attn: x.attn, live: x.live })),
      ...detected.map((d, i) => group(`d${i}`, d.name, `/other/${d.name}`, null, { attn: d.attn, live: d.live })),
    ];
    createSide(opts(p).o).render({ projects: regs, groups, me: null, current: '' });
    return { p, projects: rowLinks(p, 'side-projects'), detected: rowLinks(p, 'side-detected') };
  };

  test('(+) a project that needs you: "name, needs you: N", the words the link is read with', async () => {
    const [a] = (await rail({ projects: [{ name: 'acme-api', attn: 2, live: 3 }] })).projects;
    assert.equal(a.attrs.title, 'acme-api, needs you: 2');
    assert.equal(a.attrs.title, a.accName);
  });

  test('(+) a project with live agents and nobody waiting: "name, live agents: N"', async () => {
    const [a] = (await rail({ projects: [{ name: 'web-shop', attn: 0, live: 1 }] })).projects;
    assert.equal(a.attrs.title, 'web-shop, live agents: 1');
    assert.equal(a.attrs.title, a.accName);
  });

  test('(-) a project with no count has just its name, and no count text of any kind', async () => {
    const [a] = (await rail({ projects: [{ name: 'demo-api', attn: 0, live: 0 }] })).projects;
    assert.equal(a.attrs.title, 'demo-api');
    assert.equal(a.attrs.title, a.accName);
    assert.doesNotMatch(a.attrs.title, /needs you|live agents|:|\d/);
  });

  test('(+) each row of a mixed list gets its own title, and keeps its href and focus key', async () => {
    const r = await rail({ projects: [{ name: 'acme-api', attn: 1, live: 1 }, { name: 'web-shop', attn: 0, live: 4 }, { name: 'demo-api', attn: 0, live: 0 }] });
    assert.deepEqual(r.projects.map((a) => a.attrs.title), ['acme-api, needs you: 1', 'web-shop, live agents: 4', 'demo-api']);
    assert.deepEqual(r.projects.map((a) => a.attrs['data-fk']), ['side:p0', 'side:p1', 'side:p2']);
    assert.deepEqual(r.projects.map((a) => a.attrs.href), ['#project/p0', '#project/p1', '#project/p2']);
  });

  test('(+) a Detected row keeps "Show ... on the dashboard" and adds the count the same way', async () => {
    const r = await rail({ detected: [{ name: 'orbit-app', attn: 1, live: 2 }, { name: 'lamp-api', attn: 0, live: 3 }] });
    const [needs, live] = r.detected;
    assert.equal(needs.attrs.title, 'Show orbit-app on the dashboard, needs you: 1');
    assert.equal(live.attrs.title, 'Show lamp-api on the dashboard, live agents: 3');
    assert.equal(needs.attrs.title, `Show ${'orbit-app'} on the dashboard${needs.accName.slice('orbit-app'.length)}`, 'the tail is what the link is read with');
  });

  test('(-) a Detected row without waiting agents does not say "needs you"; its Add button keeps its own title', async () => {
    const r = await rail({ detected: [{ name: 'lamp-api', attn: 0, live: 3 }] });
    assert.doesNotMatch(r.detected[0].attrs.title, /needs you/);
    const add = r.p.ids('side-detected').kids[0].all((n) => n.tag === 'button')[0];
    assert.equal(add.attrs.title, 'Add lamp-api as a project');
    assert.equal(add.attrs['aria-label'], add.attrs.title);
  });
});

// ---- the toggle -------------------------------------------------------------------------------------------------------------

describe('side.js: the Full / Rail toggle', () => {
  test('(+) the first state comes from the rail link\'s media: all is rail, anything else full', async () => {
    const { createSide } = await load();
    for (const [media, want] of [['all', 'rail'], [FULL_MEDIA, 'full'], ['', 'full'], ['print', 'full']]) {
      const p = page({ media });
      assert.equal(createSide(opts(p).o).side(), want, media);
    }
  });

  test('(+) each state paints aria-expanded, title and aria-keyshortcuts, on macOS and elsewhere', async () => {
    const { createSide } = await load();
    const cases = [
      ['all', true, 'false', 'Sidebar: Rail. Expand it (\u2318\\)', 'Meta+Backslash'],
      ['all', false, 'false', 'Sidebar: Rail. Expand it (Ctrl+\\)', 'Control+Backslash'],
      [FULL_MEDIA, true, 'true', 'Sidebar: Full. Collapse it (\u2318\\)', 'Meta+Backslash'],
      [FULL_MEDIA, false, 'true', 'Sidebar: Full. Collapse it (Ctrl+\\)', 'Control+Backslash'],
    ];
    for (const [media, mac, expanded, title, keys] of cases) {
      const p = page({ media });
      createSide(opts(p, { mac }).o);
      assert.equal(p.tg.attrs['aria-expanded'], expanded, `${media} ${mac}`);
      assert.equal(p.tg.title, title);
      assert.equal(p.tg.attrs['aria-keyshortcuts'], keys);
      assert.equal(p.link.media, media === 'all' ? 'all' : FULL_MEDIA, 'nothing else changes at creation');
    }
  });

  test('(+) a click flips the link\'s media between all and (max-width: 900px), and the toggle\'s state with it', async () => {
    const { createSide } = await load();
    const p = page();
    const side = createSide(opts(p).o);
    p.tg.click();
    assert.equal(p.link.media, 'all');
    assert.equal(p.tg.attrs['aria-expanded'], 'false');
    assert.equal(side.side(), 'rail');
    await settle();
    p.tg.click();
    assert.equal(p.link.media, FULL_MEDIA);
    assert.equal(p.tg.attrs['aria-expanded'], 'true');
    assert.equal(p.tg.title, 'Sidebar: Full. Collapse it (Ctrl+\\)');
    assert.equal(side.side(), 'full');
  });

  test('(-) at 900 px and below toggle() changes nothing, sends nothing and says why, as an info message', async () => {
    const { createSide } = await load();
    for (const media of [FULL_MEDIA, 'all']) {
      const p = page({ narrow: true, media });
      const { o, rec } = opts(p);
      const side = createSide(o);
      const before = side.side();
      side.toggle();
      p.tg.click();
      p.key('\\', { ctrlKey: true });
      await settle();
      assert.equal(side.side(), before);
      assert.equal(p.link.media, media);
      assert.deepEqual(rec.saves, []);
      assert.deepEqual(rec.notes, [[TOO_NARROW, 'info'], [TOO_NARROW, 'info'], [TOO_NARROW, 'info']]);
    }
  });

  test('(-) nothing is saved at load, on a set() or on a pageshow: only a toggle saves', async () => {
    const { createSide } = await load();
    const p = page({ media: 'all' });
    const { o, rec } = opts(p, { loads: [{ status: 200, body: { ui: { sidebar: 'full' } } }] });
    const side = createSide(o);
    side.render({ projects: PROJECTS, groups: GROUPS, me: ME, current: '' });
    side.set('full');
    await p.pageshow(true);
    await settle();
    assert.deepEqual(rec.saves, []);
  });
});

// ---- the save queue ---------------------------------------------------------------------------------------------------------

describe('side.js: the save queue', () => {
  test('(+) one save per change, with the state as its only argument; the confirmed answer keeps the view', async () => {
    const { createSide } = await load();
    const p = page();
    const { o, rec } = opts(p);
    const side = createSide(o);
    side.toggle();
    await settle();
    assert.deepEqual(rec.saves, ['rail']);
    side.toggle();
    await settle();
    assert.deepEqual(rec.saves, ['rail', 'full']);
    assert.equal(side.side(), 'full');
    assert.deepEqual(rec.notes, []);
  });

  test('(+) both pages save exactly { ui: { sidebar } } through PUT /api/app/settings and load GET /api/app/settings', () => {
    const project = code(read('project.js'));
    const session = code(read('session.js'));
    assert.match(project, /save: \(side\) => appFetch\('\/api\/app\/settings', \{ method: 'PUT', json: \{ ui: \{ sidebar: side \} \} \}\)/);
    assert.match(project, /load: \(\) => appFetch\('\/api\/app\/settings'\)/);
    assert.match(session, /save: \(side\) => call\('\/api\/app\/settings', \{ method: 'PUT', json: \{ ui: \{ sidebar: side \} \} \}\)/);
    assert.match(session, /load: \(\) => call\('\/api\/app\/settings'\)/);
  });

  test('(-) Settings\' own Save names its ui keys and leaves sidebar out, so a Save after a toggle never writes an old state back (the store merges ui)', () => {
    const settings = code(read('settings.js'));
    assert.equal(settings.split("'/api/app/settings', { method: 'PUT'").length - 1, 1, 'one settings PUT in settings.js');
    assert.match(settings, /json: formValue\(\) \}\)/);
    const uis = settings.match(/\bui: \{[^}]*\}/g);
    assert.deepEqual(uis, ["ui: { theme: radio('theme'), singleKeyShortcuts: $('#set-singlekey').checked }"]);
    assert.doesNotMatch(settings, /sidebar|state\.settings\.ui|\.\.\.s\.ui|\.\.\.state\.settings/);
  });

  test('(+) three fast clicks send at most two saves and end on the last state', async () => {
    const { createSide } = await load();
    const p = page();
    const first = deferred();
    const { o, rec } = opts(p, { saves: [first.fn] });
    const side = createSide(o);
    side.toggle();
    side.toggle();
    side.toggle();
    assert.equal(side.side(), 'rail');
    assert.equal(rec.saves.length, 1, 'one at a time');
    first.release({ status: 200, body: { ui: { sidebar: 'rail' } } });
    await settle();
    await settle();
    assert.ok(rec.saves.length <= 2);
    assert.equal(side.side(), 'rail');
    assert.equal(p.link.media, 'all');
    assert.deepEqual(rec.notes, []);
  });

  test('(+) two fast clicks: the second state is sent once the first answer is in', async () => {
    const { createSide } = await load();
    const p = page();
    const first = deferred();
    const { o, rec } = opts(p, { saves: [first.fn] });
    const side = createSide(o);
    side.toggle();
    side.toggle();
    first.release({ status: 200, body: { ui: { sidebar: 'rail' } } });
    await settle();
    await settle();
    assert.deepEqual(rec.saves, ['rail', 'full']);
    assert.equal(side.side(), 'full');
    assert.equal(p.link.media, FULL_MEDIA);
  });

  for (const [what, answer] of [
    ['a 400', { status: 400, body: { error: 'invalid' } }],
    ['a 500', { status: 500, body: null }],
    ['a thrown fetch', new Error('network')],
    ['a 200 that names another state', { status: 200, body: { ui: { sidebar: 'full' } } }],
    ['a 200 with no ui', { status: 200, body: {} }],
  ]) {
    test(`(-) ${what} reverts the view to the confirmed state, says so once, and drops the waiting value`, async () => {
      const { createSide } = await load();
      const p = page();
      const first = deferred();
      const { o, rec } = opts(p, { saves: [first.fn] });
      const side = createSide(o);
      side.toggle(); // rail, in flight
      side.toggle(); // full, waiting
      side.toggle(); // rail, waiting
      first.release(answer);
      await settle();
      await settle();
      await settle();
      assert.equal(side.side(), 'full', 'back to the confirmed state');
      assert.equal(p.link.media, FULL_MEDIA);
      assert.equal(p.tg.attrs['aria-expanded'], 'true');
      assert.deepEqual(rec.notes, [[SAVE_FAILED, 'error']]);
      assert.deepEqual(rec.saves, ['rail'], 'the waiting value is dropped, not sent');
      side.set('rail');
      assert.equal(side.side(), 'rail', 'set() works again: nothing is in flight or waiting');
    });
  }

  test('(+) after a failure the next toggle saves again', async () => {
    const { createSide } = await load();
    const p = page();
    const { o, rec } = opts(p, { saves: [{ status: 500, body: null }] });
    const side = createSide(o);
    side.toggle();
    await settle();
    assert.equal(side.side(), 'full');
    side.toggle();
    await settle();
    assert.deepEqual(rec.saves, ['rail', 'rail']);
    assert.equal(side.side(), 'rail');
    assert.equal(rec.notes.length, 1);
  });
});

// ---- set() and pageshow -------------------------------------------------------------------------------------------------------

describe('side.js: set() and the back/forward cache', () => {
  test('(+) set() applies full or rail while idle, and paints it', async () => {
    const { createSide } = await load();
    const p = page();
    const side = createSide(opts(p).o);
    side.set('rail');
    assert.equal(side.side(), 'rail');
    assert.equal(p.link.media, 'all');
    assert.equal(p.tg.attrs['aria-expanded'], 'false');
    side.set('full');
    assert.equal(p.link.media, FULL_MEDIA);
  });

  test('(-) set() is ignored for anything else, and while a save is in flight or waiting', async () => {
    const { createSide } = await load();
    const p = page();
    const first = deferred();
    const { o } = opts(p, { saves: [first.fn] });
    const side = createSide(o);
    for (const bad of ['wide', 'Rail', '', null, undefined, 1, {}]) side.set(bad);
    assert.equal(side.side(), 'full');
    assert.equal(p.link.media, FULL_MEDIA);
    side.toggle(); // rail in flight
    side.set('full');
    assert.equal(side.side(), 'rail', 'in flight');
    side.toggle(); // full waiting
    side.set('rail');
    assert.equal(side.side(), 'full', 'waiting');
    first.release({ status: 200, body: { ui: { sidebar: 'rail' } } });
    await settle();
    await settle();
    side.set('rail');
    assert.equal(side.side(), 'rail', 'idle again');
  });

  test('(+) a page brought back from the cache loads the setting and applies it; a fresh pageshow loads nothing', async () => {
    const { createSide } = await load();
    const p = page();
    const { o, rec } = opts(p, { loads: [{ status: 200, body: { ui: { sidebar: 'rail' } } }] });
    const side = createSide(o);
    await p.pageshow(false);
    assert.equal(rec.loads, 0);
    await p.pageshow(true);
    await settle();
    assert.equal(rec.loads, 1);
    assert.equal(side.side(), 'rail');
    assert.equal(p.link.media, 'all');
  });

  test('(-) a failed or garbage load on pageshow changes nothing', async () => {
    const { createSide } = await load();
    for (const answer of [{ status: 500, body: null }, new Error('network'), { status: 200, body: { ui: { sidebar: 'wide' } } }, { status: 200, body: null }]) {
      const p = page();
      const { o } = opts(p, { loads: [answer] });
      const side = createSide(o);
      await p.pageshow(true);
      await settle();
      assert.equal(side.side(), 'full');
      assert.equal(p.link.media, FULL_MEDIA);
    }
  });
});

// ---- keys and the nav links ---------------------------------------------------------------------------------------------------

describe('side.js: Mod+\\ and the nav links', () => {
  test('(+) Mod+\\ toggles on both platforms, by key and by code, and prevents the default', async () => {
    const { createSide } = await load();
    for (const [mac, mod] of [[true, { metaKey: true }], [false, { ctrlKey: true }]]) {
      for (const k of [{ key: '\\' }, { key: '|', code: 'Backslash' }, { key: '\\', code: 'IntlBackslash' }]) {
        const p = page();
        const side = createSide(opts(p, { mac }).o);
        const e = p.key(k.key, { ...mod, ...(k.code ? { code: k.code } : {}) });
        assert.equal(e.defaultPrevented, true, JSON.stringify(k));
        assert.equal(side.side(), 'rail', JSON.stringify(k));
      }
    }
  });

  test('(-) a held Mod+\\ is consumed but toggles nothing', async () => {
    const { createSide } = await load();
    const p = page();
    const side = createSide(opts(p).o);
    const e = p.key('\\', { ctrlKey: true, repeat: true });
    assert.equal(e.defaultPrevented, true);
    assert.equal(side.side(), 'full');
  });

  test('(-) Mod+\\ does nothing over a dialog, in passthrough off macOS, with Alt or Shift, or with the other platform\'s key', async () => {
    const { createSide } = await load();
    const cases = [
      [{ mac: false }, { ctrlKey: true }, (p) => p.openDialog()],
      [{ mac: false, pass: true }, { ctrlKey: true }],
      [{ mac: false }, { ctrlKey: true, altKey: true }],
      [{ mac: false }, { ctrlKey: true, shiftKey: true }],
      [{ mac: false }, { metaKey: true }],
      [{ mac: true }, { ctrlKey: true }],
      [{ mac: true }, { metaKey: true }, (p) => p.openDialog()],
    ];
    for (const [o2, mod, before] of cases) {
      const p = page();
      const side = createSide(opts(p, o2).o);
      before?.(p);
      const e = p.key('\\', mod);
      assert.equal(e.defaultPrevented, false, JSON.stringify([o2, mod]));
      assert.equal(side.side(), 'full');
    }
  });

  test('(+) Mod+\\ works in passthrough on macOS, where the Command key stays the app\'s', async () => {
    const { createSide } = await load();
    const p = page();
    const side = createSide(opts(p, { mac: true, pass: true }).o);
    p.key('\\', { metaKey: true });
    assert.equal(side.side(), 'rail');
  });

  test('(+) the nav links get their platform key hints: the kbd text and aria-keyshortcuts', async () => {
    const { createSide } = await load();
    const p = page();
    createSide(opts(p, { mac: true }).o);
    assert.deepEqual(p.side.querySelectorAll('kbd[data-mod]').map((k) => k.textContent), ['\u23181', '\u2318,']);
    assert.deepEqual([p.dash.attrs['aria-keyshortcuts'], p.sett.attrs['aria-keyshortcuts']], ['Meta+1', 'Meta+,']);
    const q = page();
    createSide(opts(q).o);
    assert.deepEqual(q.side.querySelectorAll('kbd[data-mod]').map((k) => k.textContent), ['Ctrl+1', 'Ctrl+,']);
    assert.deepEqual([q.dash.attrs['aria-keyshortcuts'], q.sett.attrs['aria-keyshortcuts']], ['Control+1', 'Control+,']);
  });

  // the PS-UX seam: the link of the page the user is on does nothing on a plain click, so it adds no entry
  test('(+) a plain click on the current nav link changes neither the address nor the stored hand-off (wireLinks installed)', async () => {
    const { createSide } = await load();
    const n = await nav();
    for (const [url, current, which] of [['/', 'dashboard', 'dash'], ['/#settings', 'settings', 'sett']]) {
      const p = page({ url, current });
      n.setHere(() => n.makeRef('dashboard', 'Dashboard'));
      n.wireLinks(p.win);
      createSide(opts(p).o);
      const before = p.loc.href;
      const e = p.click(p[which]);
      assert.equal(e.defaultPrevented, true, url);
      assert.equal(p.loc.href, before, `${url}: the hash is unchanged`);
      assert.deepEqual(p.log.set, [], `${url}: no hand-off`);
      assert.equal(p.items.size, 0);
    }
  });

  test('(-) the same link while it is not current navigates and hands off; a modified click on the current one is left to the browser', async () => {
    const { createSide } = await load();
    const n = await nav();
    const p = page({ url: '/#dashboard', current: 'dashboard' });
    n.setHere(() => n.makeRef('dashboard', 'Dashboard'));
    n.wireLinks(p.win);
    createSide(opts(p).o);
    const e = p.click(p.sett);
    assert.equal(e.defaultPrevented, false);
    assert.equal(p.loc.hash, '#settings');
    assert.equal(p.log.set.length, 1);
    assert.deepEqual(JSON.parse(p.log.set[0][1]), { nika: 1, to: '/#settings', back: { kind: 'dashboard', name: 'Dashboard' } });
    const q = page({ url: '/#settings', current: 'settings' });
    createSide(opts(q).o);
    for (const more of [{ metaKey: true }, { ctrlKey: true }, { shiftKey: true }, { altKey: true }, { button: 1 }]) {
      assert.equal(q.click(q.sett, more).defaultPrevented, false, JSON.stringify(more));
    }
  });
});

// ---- the stylesheets ----------------------------------------------------------------------------------------------------------

describe('side.css and side-rail.css', () => {
  const SIDE = read('side.css');
  const RAIL = read('side-rail.css');
  const APP = read('app.css');
  const rule = (css, sel) => new RegExp(`(?:^|\\n)${sel.replace(/[.[\]()*+>]/g, '\\$&')} \\{([^}]*)\\}`).exec(css)?.[1] ?? null;

  test('(+) tokens only: no hex colour, rgb( or color-mix(, and no :has(', () => {
    for (const [name, css] of [['side.css', SIDE], ['side-rail.css', RAIL]]) {
      assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(|color-mix\(/i, name);
      assert.doesNotMatch(css, /:has\(/, name);
      assert.doesNotMatch(css, /[^\x09\x0a\x20-\x7e]/, `${name} is ASCII`);
    }
  });

  test('(+) side-rail.css holds every moved rail selector at top level, and the rail width on :root', () => {
    assert.doesNotMatch(RAIL, /@media/, 'the link\'s media does that job');
    assert.match(RAIL, /(?:^|\n):root \{ --side-w: var\(--side-rail\); \}/);
    for (const sel of ['.side .label', '.side .side-h h2', '.side .side-sub', '.side .side-hint', '.brand > b', '.brand > span', '.nav kbd', '.side-foot .long']) assert.ok(RAIL.includes(sel), sel);
    assert.match(RAIL, /\.side-projects li\.has-act \.btn \{ display: none; \}/);
    for (const sel of ['.side-h', '.nav a, .side-projects a', '.side-projects .cnt', '.side-more .btn', '.side-det', '.side-projects .cnt:not([data-s="attn"])', '.side-foot', '.side-foot > .btn']) assert.ok(rule(RAIL, sel) !== null, sel);
    assert.doesNotMatch(RAIL, /\.brand b\b|\.brand span\b/, 'child combinators only, so they never reach into the toggle');
  });

  test('(+) the toggle: a square icon button at the end of the brand row, hidden at 900 px; each state keeps its own icon', () => {
    assert.match(rule(SIDE, '.side-tg'), /^ margin-left: auto; width: var\(--h-ctl\); padding: 0; $/);
    assert.equal(rule(SIDE, '.side-tg .tg-rail'), ' display: none; ');
    assert.match(SIDE, /@media \(max-width: 900px\) \{ \.side-tg \{ display: none; \} \}/);
    assert.equal(rule(RAIL, '.side-tg .tg-full'), ' display: none; ');
    assert.equal(rule(RAIL, '.side-tg .tg-rail'), ' display: inline; ');
    assert.match(RAIL, /\.brand \{ flex-direction: column; gap: 6px; \}/);
    assert.equal(rule(RAIL, '.side-tg'), ' margin-left: 0; ');
  });

  test('(+) 0.6.0 (LC): the button itself carries the state colour: Full is the accent set, Rail muted with a dashed border; both selectors outrank .btn.ghost', () => {
    assert.equal(rule(SIDE, '.btn.side-tg'), ' color: var(--accent); background: var(--accent-soft); border-color: var(--accent-line); ');
    assert.equal(rule(RAIL, '.btn.side-tg'), ' color: var(--text-muted); background: transparent; border: 1px dashed var(--line-strong); ');
    assert.match(rule(APP, '.onoff-st[data-on="true"]'), /color: var\(--accent\); background: var\(--accent-soft\); border-color: var\(--accent-line\);/, 'the chip colours these copy');
    assert.match(rule(APP, '.onoff-st[data-on="false"]'), /color: var\(--text-muted\); border: 1px dashed var\(--line-strong\);/);
  });

  test('(\u2212) 0.6.0 (LC): neither stylesheet keeps a chip rule for the toggle', () => {
    for (const [name, css] of [['side.css', SIDE], ['side-rail.css', RAIL]]) assert.doesNotMatch(css, /\.side-tg \.onoff/, name);
  });

  test('(+) side.css starts with the four scoped base rules, with the values of app.css', () => {
    assert.match(SIDE, /\.side \.ic \{ width: 16px; height: 16px; stroke-width: 1\.5; \}/);
    assert.match(APP, /\n\.ic \{ width: 16px; height: 16px;[^}]*stroke-width: 1\.5;/);
    assert.match(SIDE, /\.side \.btn \{ font-size: var\(--fs-body\); \}/);
    assert.match(APP, /font-size: var\(--fs-body\); font-weight: 500;/);
    assert.match(SIDE, /\.side \.btn\.icon \{ width: var\(--h-ctl\); \}/);
    assert.match(APP, /\n\.btn\.icon \{ width: var\(--h-ctl\); padding: 0; \}/);
    const kbd = '{ font: var(--fs-cap)/1 var(--mono); padding: 2px 5px; border: 1px solid var(--line-strong); border-bottom-width: 2px; border-radius: var(--r-sm); color: var(--text-muted); background: var(--surface); }';
    assert.ok(SIDE.includes(`.side kbd ${kbd}`));
    assert.ok(APP.includes(`\nkbd ${kbd}`));
  });

  test('(+) side.css holds the moved sidebar rules; .side sizes itself in a flex row too; .brand > span, not .brand span', () => {
    assert.match(rule(SIDE, '.side'), /display: flex; flex-direction: column; min-height: 0; background: var\(--bg-alt\); border-right: 1px solid var\(--line\);/);
    assert.match(rule(SIDE, '.side'), /flex: none; width: var\(--side-w\);/);
    for (const sel of ['.brand', '.brand .logo', '.brand .logo circle:first-child', '.brand b', '.brand > span', '.nav', '.nav a, .side-projects a', '.nav kbd', '.side-h', '.side-h h2', '.side-projects', '.side-projects .label', '.side-hint', '.side-det', '.side-sub', '.side-projects li.has-act', '.side-more .btn', '.mono-av', '.cnt', '.cnt[data-s="attn"]', '.side-foot', '.side-foot .env', '.side-foot > .btn', '.env-ok::before, .env-bad::before', '.env-bad', '.env-bad::before']) assert.ok(rule(SIDE, sel) !== null, sel);
    assert.equal(rule(SIDE, '.brand span'), null);
    assert.match(rule(SIDE, '.side-sub'), /color: var\(--text-muted\)/);
    assert.match(rule(SIDE, '.side-hint'), /color: var\(--text-muted\)/);
  });

  test('(-) app.css has no sidebar rule left, keeps the browser tier\'s header logo, and its 900 px block keeps only the other rules', () => {
    assert.doesNotMatch(APP, /(?:^|\n|, )\.(side|brand|nav|side-[a-z]+|mono-av|cnt|env-ok|env-bad)(?![\w-])[^{\n]*\{/);
    assert.match(APP, /\n\.brand-inline \.logo \{ width: 20px; height: 20px; fill: none; stroke: var\(--text\); stroke-width: 2; \}/);
    assert.match(APP, /\n\.brand-inline \.logo circle:first-child \{ fill: var\(--text\); \}/);
    assert.match(APP, /\n\.brand-inline \{ display: inline-flex;/);
    const block = /@media \(max-width: 900px\) \{\n([\s\S]*?)\n\}/.exec(APP)[1];
    const sels = block.split('\n').map((l) => l.trim().split(' {')[0]);
    assert.deepEqual(sels, ['.grp-actions .btn .lbl', '.grp-actions .btn', '.search', '.grid2, .seg-cards', '.rules-body', '.files']);
    // 0.6.0 (PSUX): the Settings pages switch to their menu on the width of their own column (container setmain), not of the window
    assert.doesNotMatch(block, /\.set-(?:grid|index|secmenu)\b/);
    assert.match(APP, /\n\.app \{ display: grid; grid-template-columns: var\(--side-w\) minmax\(0, 1fr\); height: 100vh; \}/);
  });

  test('(-) the header + (#side-add) is never hidden by the rail; the Detected row link stays', () => {
    assert.doesNotMatch(RAIL, /#side-add|\.side-h[^{,]*\{[^}]*display:\s*none/);
    assert.doesNotMatch(RAIL, /\.side-projects li\.has-act a[^{]*\{[^}]*display:\s*none/);
  });
});

// ---- the markup of both pages -----------------------------------------------------------------------------------------------

describe('the sidebar markup on index.html and session.html', () => {
  const PAGES = [['index.html', read('index.html'), ''], ['session.html', read('session.html'), '/']];
  const navOf = (html) => /<nav\b[^>]*\bclass="side"[^>]*>[\s\S]*?<\/nav>/.exec(html)?.[0] ?? '';

  test('(+) the nav is #side, data-app-only, labelled Main; the toggle has its name, state, title naming the state and the action, and both icons', () => {
    for (const [name, html] of PAGES) {
      const n = navOf(html);
      assert.match(n, /^<nav class="side" id="side" aria-label="Main" data-app-only>/, name);
      const tg = /<button\b[^>]*\bid="side-tg"[^>]*>([\s\S]*?)<\/button>/.exec(n);
      assert.ok(tg, `${name}: #side-tg`);
      const open = tg[0].slice(0, tg[0].indexOf('>') + 1);
      for (const a of ['type="button"', 'class="btn ghost side-tg"', 'aria-controls="side"', 'aria-expanded="true"', 'aria-label="Sidebar"', 'aria-keyshortcuts="Control+Backslash"', 'title="Sidebar: Full. Collapse it (Ctrl+\\)"']) assert.ok(open.includes(a), `${name}: ${a}`);
      assert.match(tg[1], /<svg class="ic tg-full" aria-hidden="true"><use href="#i-side-full"\/><\/svg>/);
      assert.match(tg[1], /<svg class="ic tg-rail" aria-hidden="true"><use href="#i-side-rail"\/><\/svg>/);
      // 0.6.0 (LC): no word on screen in either state: the button holds its two aria-hidden icons and nothing else
      assert.equal(tg[1], '<svg class="ic tg-full" aria-hidden="true"><use href="#i-side-full"/></svg><svg class="ic tg-rail" aria-hidden="true"><use href="#i-side-rail"/></svg>', name);
      assert.ok(n.indexOf('id="brand-ver"') < n.indexOf('id="side-tg"'), `${name}: after the version`);
      assert.match(n, /<ul class="side-projects" id="side-projects" aria-labelledby="side-p" aria-busy="true"><\/ul>/, `${name}: busy until loaded`);
    }
  });

  test('(+) the sprite of both pages has both toggle symbols, and the symbols the sidebar draws', () => {
    for (const [name, html] of PAGES) {
      assert.ok(html.includes('<symbol id="i-side-full" viewBox="0 0 16 16"><rect x="1.5" y="2.5" width="13" height="11" rx="1.5"/><path d="M6 2.5v11M11 6l-2 2 2 2"/></symbol>'), name);
      assert.ok(html.includes('<symbol id="i-side-rail" viewBox="0 0 16 16"><rect x="1.5" y="2.5" width="13" height="11" rx="1.5"/><path d="M4 2.5v11M8.5 6l2 2-2 2"/></symbol>'), name);
      for (const id of ['i-logo', 'i-grid', 'i-gear', 'i-plus']) assert.equal(html.split(`<symbol id="${id}"`).length - 1, 1, `${name}: ${id} once`);
    }
    const sym = (html, id) => new RegExp(`<symbol id="${id}"[^>]*>[\\s\\S]*?</symbol>`).exec(html)[0];
    for (const id of ['i-logo', 'i-grid', 'i-plus']) assert.equal(sym(PAGES[1][1], id), sym(PAGES[0][1], id), `${id} copied byte for byte`);
  });

  test('(+) side.css, then side-rail.css as the last stylesheet, with the rail media and id', () => {
    for (const [name, html] of PAGES) {
      const links = [...html.matchAll(/<link rel="stylesheet"[^>]*>/g)].map((m) => m[0]);
      assert.equal(links.at(-1), `<link rel="stylesheet" href="${name === 'index.html' ? '/' : ''}side-rail.css" media="(max-width: 900px)" id="side-rail">`, name);
      assert.equal(links.at(-2), `<link rel="stylesheet" href="${name === 'index.html' ? '/' : ''}side.css">`, name);
    }
  });

  test('(+) the nav links: dashboard and Settings with their kbd hints; on session.html they lead to the dashboard page', () => {
    const [[, index], [, session]] = PAGES;
    assert.match(navOf(index), /<a href="#dashboard" data-nav="dashboard" title="Dashboard">[\s\S]*?<kbd data-mod="1"><\/kbd><\/a>/);
    assert.match(navOf(index), /<a href="#settings" data-nav="settings" title="Settings">[\s\S]*?<kbd data-mod=","><\/kbd><\/a>/);
    assert.match(navOf(session), /<a href="\/#dashboard" data-nav="dashboard" title="Dashboard">[\s\S]*?<kbd data-mod="1"><\/kbd><\/a>/);
    assert.match(navOf(session), /<a href="\/#settings" data-nav="settings" title="Settings">[\s\S]*?<kbd data-mod=","><\/kbd><\/a>/);
  });

  test('(+) session.html: the same ids as index.html, and a foot with only the environment', () => {
    const [[, index], [, session]] = PAGES;
    for (const id of ['side-p', 'side-add', 'side-hint', 'side-projects', 'side-det', 'side-d', 'side-detected', 'brand-ver', 'env', 'side-tg']) {
      assert.equal(navOf(session).split(`id="${id}"`).length - 1, 1, id);
      assert.equal(navOf(index).split(`id="${id}"`).length - 1, 1, id);
    }
    const foot = /<div class="side-foot">([\s\S]*?)<\/div>\n?\s*<\/nav>/.exec(navOf(session))?.[1] ?? '';
    assert.equal(foot.trim(), '<div class="env" id="env" aria-label="Environment"></div>');
    assert.doesNotMatch(navOf(session), /data-kbd-open/);
  });

  test('(+) session.html: the sidebar sits beside the session column, which holds the bar, the notice, the where-list and main', () => {
    const [, [, session]] = PAGES;
    const body = session.slice(session.indexOf('<body'));
    const order = ['<div class="mode-frame"', '<a class="skip"', '<svg class="sprite"', '<div class="sess-app">', '<nav class="side" id="side"', '<div class="sess-col" id="sess-col">', '<header class="bar" id="bar">', 'id="notice"', 'id="sess-where"', '<main id="sess-main"', '</main>', '<dialog id="end-dlg"', '<div class="toasts"'];
    const at = order.map((s) => body.indexOf(s));
    for (const [i, s] of order.entries()) assert.ok(at[i] >= 0, s);
    assert.deepEqual([...at].sort((a, b) => a - b), at, 'in this order');
    assert.match(body, /<\/main>\n<\/div>\n<\/div>\n/, 'main closes the column, then the shell');
  });
});
