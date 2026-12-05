// 0.6.0 (PSUX): Settings as separate pages (design-060-psux 1). The real settings.js runs in a vm against the real Settings markup of
// index.html, parsed into a small DOM (tag, attributes, parent and children, closest, a selector subset), so a field is on the page it
// is on in the markup. history, location and document are recorded. Fixtures are synthetic. The copy strings are written out here on
// purpose: the tests must not read them back from the code under test.
import { test, describe, before, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
import { El, installDom, focus } from './fake-dom.js';
import { h, icon, capMenuHeight, clearMenuPlacement } from '../public/dom.js';
import { CUSTOM, MODEL_ID, MODEL_HINT, fillModelSelect } from '../public/models-ui.js';
import { compactPreview } from '../public/ctx.js';
import { menuEl, RX } from '../public/ui.js';
import { SETTINGS_SECTIONS } from '../public/nav.js';

const PUBLIC = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public');
const read = (f) => fs.readFileSync(path.join(PUBLIC, f), 'utf8');
const code = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|\s)\/\/.*$/gm, '$1');
const HTML = read('index.html');
const CSS = read('app.css').replace(/\/\*[\s\S]*?\*\//g, '');
const plain = (v) => JSON.parse(JSON.stringify(v));
const settle = () => new Promise((r) => setImmediate(r));

let restore;
before(() => { restore = installDom(); });
after(() => restore());

// The pages index.html has, in page order, with the label the section list shows (market and mcp are later pages: no section yet)
const PAGES = [
  ['appearance', 'Appearance'], ['models', 'Models'], ['compact', 'Auto-compact'], ['rc', 'Remote Control'], ['perm', 'Permission mode'],
  ['panes', 'Panes and limits'], ['fit', 'Session window'], ['attach', 'Attachments'], ['tpl', 'Rules template'], ['plugins', 'Plugins'], ['skills', 'Skills'],
];
const LABEL = Object.fromEntries(PAGES);
const GROUPS = [[null, ['appearance']], ['Agents', ['models', 'compact', 'rc', 'perm', 'panes']], ['Sessions', ['fit', 'attach']], ['Projects', ['tpl', 'plugins', 'skills']]];
const INTRO = 'Defaults for every project. Each pick is saved at once and reaches a project when you apply rules there.';
const TITLE = (label) => `${label} \u00b7 Settings \u00b7 nika`;

// ---- a small DOM parsed from index.html ----------------------------------------------------------------------------------------------

const VOID = new Set(['input', 'br', 'img', 'meta', 'link', 'hr', 'use', 'path', 'circle', 'rect', 'line', 'polyline', 'source']);
const ENT = { amp: '&', lt: '<', gt: '>', quot: '"', times: '\u00d7', middot: '\u00b7', rsaquo: '\u203a', hellip: '\u2026', nbsp: '\u00a0', rarr: '\u2192', larr: '\u2190' };
const decode = (s) => s.replace(/&(#\d+|[a-z]+);/g, (m, e) => (e[0] === '#' ? String.fromCharCode(Number(e.slice(1))) : ENT[e] ?? m));

class D extends El {
  constructor(tag, attrs = {}) {
    super(tag);
    this.attrs = { ...attrs };
    this.className = attrs.class ?? '';
    this.hidden = 'hidden' in attrs;
    this.disabled = 'disabled' in attrs;
    this.checked = 'checked' in attrs;
    let value = attrs.value ?? ''; // a field's value is always a string, whatever is assigned to it
    Object.defineProperty(this, 'value', { get: () => value, set: (v) => { value = String(v); }, enumerable: true, configurable: true });
    if ('min' in attrs) this.min = attrs.min;
    if ('max' in attrs) this.max = attrs.max;
    this.type = attrs.type ?? (tag === 'input' ? 'text' : undefined);
    this.tabIndex = 'tabindex' in attrs ? Number(attrs.tabindex) : 0;
    this.scrollTop = 0;
  }

  get id() { return this.attrs.id ?? ''; }

  get firstElementChild() { return this.kids.find((k) => k.tag !== '#text') ?? null; }

  closest(sel) {
    for (let n = this; n && n.tag !== '#root'; n = n.parent) if (matches(n, sel)) return n;
    return null;
  }

  focus(opts) { focus.el = this; this.focusOpts = opts ?? null; }

  /** Bubbles from this node up to the root, as a DOM event does. */
  fire(type, extra = {}) {
    const e = { type, target: this, button: 0, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.stopped = true; }, ...extra };
    for (let n = this; n && !e.stopped; n = n.parent) for (const fn of n.listeners[type] ?? []) fn({ ...e, currentTarget: n, preventDefault: () => { e.defaultPrevented = true; }, stopPropagation: () => { e.stopped = true; } });
    return e;
  }

  dispatchEvent(e) { this.fire(e.type); }
}

function parse(html) {
  const root = new D('#root');
  let cur = root;
  const re = /<!--[\s\S]*?-->|<!doctype[^>]*>|<\/([a-zA-Z0-9-]+)\s*>|<([a-zA-Z][a-zA-Z0-9-]*)((?:\s+[^\s=>/]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+))?)*)\s*(\/?)>|([^<]+)/gi;
  for (const m of html.matchAll(re)) {
    if (m[1]) {
      let n = cur;
      while (n && n.tag !== m[1].toLowerCase()) n = n.parent;
      if (n) cur = n.parent;
    } else if (m[2]) {
      const attrs = {};
      for (const a of m[3].matchAll(/([^\s=>/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g)) attrs[a[1]] = decode(a[2] ?? a[3] ?? a[4] ?? '');
      const el = new D(m[2].toLowerCase(), attrs);
      cur.append(el);
      if (!m[4] && !VOID.has(el.tag)) cur = el;
    } else if (m[5] !== undefined && m[5].trim()) cur.append(new El('#text', decode(m[5])));
  }
  return root;
}

const classesOf = (n) => [...new Set(`${n.className ?? ''} ${n.attrs?.class ?? ''}`.split(/\s+/).filter(Boolean))];
const attrOf = (n, k) => (k === 'hidden' ? (n.hidden ? '' : null) : k === 'disabled' ? (n.disabled ? '' : null) : n.attrs?.[k] ?? null);

function compound(s) {
  const c = { tag: null, id: null, classes: [], attrs: [], pseudo: [] };
  const re = /^([a-z][a-z0-9]*)|#([\w-]+)|\.([\w-]+)|\[([\w-]+)(?:(\^?=)"([^"]*)")?\]|:(not\(\[hidden\]\)|not\(:disabled\)|checked)/g;
  let m;
  let at = 0;
  while ((m = re.exec(s)) && m.index === at) {
    at = re.lastIndex;
    if (m[1]) c.tag = m[1];
    else if (m[2]) c.id = m[2];
    else if (m[3]) c.classes.push(m[3]);
    else if (m[4]) c.attrs.push({ k: m[4], op: m[5] ?? null, v: m[6] });
    else c.pseudo.push(m[7]);
  }
  assert.equal(at, s.length, `the rig understands the selector part ${JSON.stringify(s)}`);
  return c;
}

function matchOne(n, c) {
  if (!n || n.tag === '#text' || n.tag === '#root') return false;
  if (c.tag && n.tag !== c.tag) return false;
  if (c.id && attrOf(n, 'id') !== c.id) return false;
  const cls = classesOf(n);
  if (!c.classes.every((k) => cls.includes(k))) return false;
  for (const a of c.attrs) {
    const v = attrOf(n, a.k);
    if (v === null || (a.op === '=' && v !== a.v) || (a.op === '^=' && !v.startsWith(a.v))) return false;
  }
  for (const p of c.pseudo) {
    if ((p === 'checked' && !n.checked) || (p === 'not([hidden])' && n.hidden) || (p === 'not(:disabled)' && n.disabled)) return false;
  }
  return true;
}

function matches(n, sel) {
  return sel.split(',').some((one) => {
    const parts = one.trim().split(/\s+/).map(compound);
    if (!matchOne(n, parts.at(-1))) return false;
    let i = parts.length - 2;
    for (let p = n.parent; p && i >= 0; p = p.parent) if (matchOne(p, parts[i])) i -= 1;
    return i < 0;
  });
}

const query = (root, sel) => root.all((n) => n.tag !== '#text' && matches(n, sel));
const hidden = (n) => { for (let p = n; p; p = p.parent) if (p.hidden) return true; return false; };

// ---- the rig ------------------------------------------------------------------------------------------------------------------------

// The Settings screen's own markup, from its opening tag to the end of its footer bar's section (each rig parses it afresh)
const SCREEN = (() => {
  const at = HTML.indexOf('<section class="screen" data-screen="settings"');
  return HTML.slice(at, HTML.indexOf('</section>', HTML.indexOf('<footer class="savebar"', at)) + '</section>'.length);
})();

const BASE = {
  ui: { theme: 'system', singleKeyShortcuts: true }, models: { orchestrator: 'opus', reasoner: 'opus', builder: 'claude-sonnet-5-5', scout: 'haiku' },
  remoteControl: { enabled: false, prefix: '' }, permissionMode: 'default', panePlacement: 'beside', limits: { maxAgents: 3 }, fit: { mode: 'auto' },
  attachments: { keepDays: 7 }, rules: { localTemplate: null }, perProject: {}, compaction: { enabled: true, pct: 80, window: 400000 },
};
const STAMP = { nika: 1, back: { kind: 'dashboard', name: 'Dashboard' } };

function rig({ put = { status: 200 }, settings = BASE } = {}) {
  const doc = parse(SCREEN);
  const byId = (id) => doc.all((n) => n.attrs?.id === id)[0] ?? null;
  query(doc, 'section[data-screen="settings"]')[0].hidden = false; // route() shows the screen before it calls enterSettings
  const log = { ids: [], replaced: [], pushed: [], hashSet: [], assigned: [], calls: [], toasts: [], announced: [] };
  const STATE = { ...STAMP };
  const history = {
    get state() { return STATE; },
    replaceState(s, _t, u) { log.replaced.push([s, u]); },
    pushState(s, _t, u) { log.pushed.push([s, u]); },
    back() { log.pushed.push(['back']); },
  };
  const location = { get hash() { return '#settings/appearance'; }, set hash(v) { log.hashSet.push(v); }, assign(u) { log.assigned.push(u); }, set href(u) { log.assigned.push(u); } };
  const document = {
    title: 'Settings \u00b7 nika', getElementById: (id) => { log.ids.push(id); return byId(id); },
    addEventListener: (type, fn) => doc.addEventListener(type, fn), // 0.6.0 (LC): an event fired on any node of the markup bubbles here
    get activeElement() { return focus.el; }, // 0.6.0 (LC): the element the last focus() was called on
  };
  const timers = []; // 0.6.0 (LC): setTimeout is held here and run by tick()
  const $ = (s, r = doc) => query(r, s)[0] ?? null;
  const $$ = (s, r = doc) => query(r, s);
  const state = { settings: structuredClone(settings), models: [{ id: 'claude-sonnet-5-5', label: 'Sonnet 5.5', group: 'latest' }, { id: 'opus', label: 'Opus', group: 'alias' }, { id: 'haiku', label: 'Haiku', group: 'alias' }], projects: [] };
  const hooks = {};
  const ctx = {
    h, icon, capMenuHeight, menuEl, $, $$, state, hooks, SETTINGS_SECTIONS, CUSTOM, MODEL_ID, MODEL_HINT, fillModelSelect, compactPreview, RX,
    JSON, Number, Promise, Object, Array, Set, Map, Math, String, Boolean,
    Event: class { constructor(type) { this.type = type; } },
    document, history, location,
    toast: (m) => log.toasts.push(m), announce: (m) => log.announced.push(m), errText: (r) => r?.body?.message ?? 'x',
    setTimeout: (fn) => timers.push(fn),
    fieldError: (input, msg) => { // as ui.js: the field's own error line, by its id
      input.setAttribute('aria-invalid', msg ? 'true' : 'false');
      const err = byId(`${input.id}-err`);
      if (err) { err.textContent = msg; err.hidden = !msg; }
    },
    syncRadioCards: (root) => { for (const card of $$('.radio-card', root)) card.dataset.on = String($('input', card).checked); },
    setBusy: (b, on, label) => { b.disabled = on; b.busy = on ? label : null; },
    applyTheme: () => {}, render: () => {},
    loadSettings: async () => ({ status: 200 }), loadModels: async () => ({ status: 200 }),
    createPanel: () => ({}), loadPanel: async () => null, // the Plugins and Skills lists are PSUX-2's, not under test here
    appFetch: async (url, opts = {}) => {
      const method = opts.method ?? 'GET';
      log.calls.push({ method, url, json: opts.json === undefined ? undefined : plain(opts.json) });
      if (method === 'GET' && url === '/api/app/templates') return { status: 200, body: { templates: [] } };
      if (method === 'PUT' && url === '/api/app/settings') return { status: put.status, body: put.body ?? { ...state.settings, ...opts.json } };
      throw new Error(`unexpected request ${method} ${url}`);
    },
  };
  const src = code(read('settings.js')).replace(/^import[\s\S]*?from '[^']+';$/gm, '').replace(/^export /gm, '');
  vm.runInNewContext(`${src}\n`, ctx);
  const el = (id) => byId(id);
  const link = (sec) => $$('.set-index a[data-sec]').find((a) => a.dataset.sec === sec);
  const shown = () => PAGES.map(([sec]) => sec).filter((sec) => !el(`s-${sec}`).hidden);
  const form = () => el('set-form');
  const r = {
    doc, ctx, log, hooks, el, link, shown, form, $, $$, document, state,
    enter: (sec = 'appearance') => hooks.enterSettings(sec),
    /** A field's value, then the event the browser fires for it on the form (input for typing, change for a pick). */
    type: (id, v) => { el(id).value = v; el(id).fire('input'); },
    check: (id, on) => { el(id).checked = on; el(id).fire('change'); },
    pick: (name, v) => { const all = $$(`input[name="${name}"]`); for (const x of all) x.checked = x.value === v; all.find((x) => x.checked).fire('change'); },
    submit: () => form().fire('submit'),
    bar: () => el('set-bar'),
    where: () => el('set-where'),
    /** The marker on a list link: the icon, the sr-only words and the title. */
    mark: (sec) => {
      const a = link(sec);
      const svg = a.all((n) => n.tag === 'svg')[0] ?? null;
      return { icon: svg?.all((n) => n.tag === 'use')[0]?.attrs.href ?? null, k: svg?.attrs['data-k'] ?? null, sr: a.all((n) => classesOf(n).includes('sr-only')).map((n) => n.textContent).join(''), title: a.attrs.title ?? null };
    },
    menuBtn: () => $('#set-secmenu [data-menu-btn]'),
    menuItems: () => $$('#set-secmenu .menu li'),
    tick: () => { for (const fn of timers.splice(0)) fn(); },
  };
  return r;
}

const marked = (r) => PAGES.map(([sec]) => sec).filter((sec) => r.mark(sec).icon !== null);

/** A refused Save (a bad Name prefix, a bad limit), the prefix then corrected but not left: "rc" shown, both pages "Needs a fix". */
async function corrected() {
  const r = rig();
  await r.enter('rc');
  r.check('set-rc', true);
  r.type('set-rc-prefix', 'Bad Prefix');
  r.type('set-max', '99');
  r.submit();
  await settle();
  r.type('set-rc-prefix', 'good');
  assert.deepEqual([r.shown(), r.mark('rc').k, r.mark('panes').k], [['rc'], 'err', 'err']);
  return r;
}
/** The focus leaves the prefix, as a press elsewhere does between its mousedown and its click: change, then blur. */
const leavePrefix = (r) => { r.el('set-rc-prefix').fire('change'); r.el('set-rc-prefix').fire('blur'); };

// ---- the markup -------------------------------------------------------------------------------------------------------------------

describe('index.html: the Settings pages (design-060-psux 1.1, 1.3)', () => {
  const doc = parse(HTML);
  const $ = (s, r = doc) => query(r, s)[0] ?? null;
  const $$ = (s, r = doc) => query(r, s);
  const screen = $('section[data-screen="settings"]');

  test('(+) the section list: one nav, a ul per group with its p.set-grp label, one link per page in page order with its own address', () => {
    const nav = $$('nav.set-index', screen);
    assert.equal(nav.length, 1);
    assert.equal(nav[0].attrs['aria-label'], 'Settings sections');
    const uls = $$('ul', nav[0]);
    assert.equal(uls.length, GROUPS.length);
    GROUPS.forEach(([label, ids], i) => {
      const ul = uls[i];
      if (label === null) assert.equal(ul.attrs['aria-labelledby'], undefined, 'Appearance stands alone, with no label');
      else {
        const p = $(`#${ul.attrs['aria-labelledby']}`);
        assert.equal(p.tag, 'p', `${label}: a p, not a heading, so the outline stays h1 then h2`);
        assert.deepEqual([classesOf(p), p.textContent], [['set-grp'], label]);
        assert.equal(nav[0].kids.indexOf(p), nav[0].kids.indexOf(ul) - 1, `${label}: the label sits right before its list`);
      }
      const links = $$('a', ul);
      assert.deepEqual(links.map((a) => a.dataset.sec), ids, label ?? 'first group');
      for (const a of links) {
        assert.equal(a.attrs.href, `#settings/${a.dataset.sec}`);
        assert.deepEqual(a.kids.map((k) => k.tag), ['span'], `${a.dataset.sec}: the label in one span, nothing else in the markup`);
        assert.equal(a.textContent, LABEL[a.dataset.sec]);
        assert.equal(a.parent.tag, 'li');
      }
    });
    assert.deepEqual($$('a[data-sec]', nav[0]).map((a) => a.dataset.sec), PAGES.map(([sec]) => sec));
  });

  test('(\u2212) 0.6.0 (LC): a group header is only its words: no link, button, tabindex, role or listener, so it takes no focus and no press', () => {
    const heads = $$('.set-grp', screen);
    assert.equal(heads.length, GROUPS.filter(([label]) => label !== null).length);
    for (const p of heads) {
      assert.equal(p.tag, 'p', p.textContent);
      assert.deepEqual(Object.keys(p.attrs).sort(), ['class', 'id'], p.textContent);
      assert.deepEqual(p.kids.map((k) => k.tag), ['#text'], p.textContent);
      assert.equal(p.closest('a'), null);
      assert.equal(p.closest('ul'), null);
    }
    assert.doesNotMatch(code(read('settings.js')), /set-grp/, 'the page script wires nothing on a header');
  });

  test('(+) every page link names a listed id whose section exists with its h2, labelled as the link is; (\u2212) no data-jump, no link to a page that does not exist yet', () => {
    for (const [sec, label] of PAGES) {
      assert.ok(SETTINGS_SECTIONS.includes(sec), sec);
      const s = $(`#s-${sec}`);
      assert.equal(s.tag, 'section');
      assert.equal(s.attrs['aria-labelledby'], `s-${sec}-h`);
      assert.equal($(`#s-${sec}-h`).textContent, label);
      assert.equal(s.hidden, false, `${sec}: no hidden attribute in the markup; settings.js shows one page`);
    }
    assert.doesNotMatch(HTML, /data-jump=/);
    for (const sec of ['market', 'mcp']) {
      assert.equal($(`#s-${sec}`), null);
      assert.equal($(`a[data-sec="${sec}"]`), null);
    }
    assert.equal($$('.set-index h2, .set-index h3, .set-index h4', screen).length, 0);
  });

  test('(+) the Save bar is the screen\'s footer: outside .scroll, last child of the Settings screen, Save submits the form by its form attribute; (\u2212) none in the form', () => {
    const bar = $('#set-bar');
    assert.equal(bar.tag, 'footer');
    assert.deepEqual(classesOf(bar), ['savebar']);
    assert.equal(bar.hidden, true);
    assert.equal(bar.parent, screen);
    assert.equal(screen.kids.filter((k) => k.tag !== '#text').at(-1), bar);
    assert.equal(bar.closest('.scroll'), null);
    assert.equal(bar.closest('form'), null);
    const save = $('#set-save');
    assert.deepEqual([save.attrs.type, save.attrs.form, save.textContent], ['submit', 'set-form', 'Save changes']);
    assert.equal($('#set-discard').attrs.type, 'button');
    assert.equal($('#set-where').parent, bar);
    assert.equal($$('.savebar', $('#set-form')).length, 0);
  });

  test('(+) the narrow menu\'s host is the first child of the page column, before the form; the scroll area has its id', () => {
    const host = $('#set-secmenu');
    assert.deepEqual(classesOf(host), ['set-secmenu']);
    assert.equal(host.kids.length, 0, 'empty in the markup; settings.js draws it');
    const column = host.parent;
    assert.equal(column.parent, $('.set-grid'));
    assert.deepEqual(column.kids.filter((k) => k.tag !== '#text').map((k) => k.attrs.id ?? k.tag), ['set-secmenu', 'set-form', 's-plugins', 's-skills']);
    assert.deepEqual(classesOf($('#set-scroll')), ['scroll']);
    assert.equal($('#set-scroll').parent, screen);
  });

  test('(+) the Plugins and Skills pages carry the new intro line; (\u2212) the old one is gone', () => {
    for (const sec of ['plugins', 'skills']) {
      const ps = $$('p', $(`#s-${sec}`));
      assert.deepEqual(ps.map((p) => p.textContent), [INTRO], sec);
    }
    assert.doesNotMatch(HTML, /Saved as soon as you pick\./);
  });
});

// ---- app.css --------------------------------------------------------------------------------------------------------------------

describe('app.css: the Settings pages (design-060-psux 1.5) and the narrow menu', () => {
  const rule = (src, sel) => {
    const esc = sel.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    return new RegExp(`(?:^|\\n|\\})\\s*${esc} \\{([^}]*)\\}`).exec(src)?.[1] ?? null;
  };
  const block = (src, head) => {
    const at = src.indexOf(head);
    if (at < 0) return null;
    let depth = 0;
    for (let i = src.indexOf('{', at); i < src.length; i += 1) {
      if (src[i] === '{') depth += 1;
      if (src[i] === '}' && (depth -= 1) === 0) return src.slice(src.indexOf('{', at) + 1, i);
    }
    return null;
  };
  const top = CSS.replace(/@(?:media|container)[^{]*\{(?:[^{}]*\{[^}]*\})*[^{}]*\}/g, '');

  test('(+) a 160 px list beside a column of at most 760 px; list items, groups and the current item as designed', () => {
    assert.match(rule(top, '.set-grid'), /grid-template-columns: 160px minmax\(0, 760px\);/);
    assert.match(rule(top, '.set-index'), /position: sticky; top: 16px;/);
    assert.match(rule(top, '.set-index ul'), /list-style: none; margin: 0; padding: 0;/);
    assert.match(rule(top, '.set-index a'), /color: var\(--text-muted\);[^]*padding: 4px 8px 4px 11px;[^]*min-height: 28px;/);
    assert.match(rule(top, '.set-index a:hover'), /color: var\(--text\); background: var\(--surface-3\);/);
    assert.match(rule(top, '.set-index a[aria-current="page"]'), /color: var\(--text\); font-weight: 600; box-shadow: inset 3px 0 0 var\(--accent\);/);
    assert.match(rule(top, '.set-grp'), /font-size: var\(--fs-small\); font-weight: 600;[^]*color: var\(--text\);/);
  });

  test('(+) 0.6.0 (LC): a group header reads as a header: --text, 600, normal case, --sp-4 above it, its words at the left edge; its items stay muted and not bold', () => {
    assert.equal(rule(top, '.set-grp'), ' margin: var(--sp-4) 0 2px; padding: 0 8px 0 0; font-size: var(--fs-small); font-weight: 600; letter-spacing: 0.02em; color: var(--text); ');
    assert.match(rule(top, '.set-index a'), /color: var\(--text-muted\);/);
    assert.doesNotMatch(rule(top, '.set-index a'), /font-weight/, 'only the current item is bold');
  });

  test('(\u2212) 0.6.0 (LC): the header never looks like an item: no hover or focus rule, no link, button or item look in any rule that names it', () => {
    const rules = [...CSS.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter((m) => /\.set-grp\b/.test(m[1]));
    assert.equal(rules.length, 1, 'one rule');
    for (const [, sel, decl] of rules) {
      assert.doesNotMatch(sel, /:(?:hover|focus|active)/, sel);
      assert.doesNotMatch(decl, /cursor|background|text-decoration|text-transform|box-shadow|border|min-height/, sel);
    }
  });

  test('(+) 0.6.0 (LC): each group hangs right of a 1 px --line-strong guide line; the current item\'s 3 px accent bar sits on that line, and Appearance keeps its bar at the same x', () => {
    assert.match(rule(top, '.set-index ul'), /margin: 0; padding: 0;/, 'every list starts at the same x');
    assert.equal(rule(top, '.set-index ul[aria-labelledby]'), ' border-left: 1px solid var(--line-strong); ');
    assert.equal(rule(top, '.set-index ul[aria-labelledby] a'), ' padding-left: 10px; ', '1 px line + 10 px: the item text stays at the 11 px of Appearance');
    assert.equal(rule(top, '.set-index ul[aria-labelledby] a[aria-current="page"]'), ' margin-left: -1px; padding-left: 11px; ', 'the bar covers the line, the text does not move');
    assert.match(rule(top, '.set-index a[aria-current="page"]'), /box-shadow: inset 3px 0 0 var\(--accent\);/);
    assert.doesNotMatch(rule(top, '.set-index a'), /margin-left/);
  });

  test('(+) 0.6.0 (LC): the narrow menu shows its groups the same way: the header in --text with space above, the group\'s items indented on a guide line', () => {
    assert.equal(rule(top, '.set-secmenu .menu li.menu-head'), ' margin-top: var(--sp-4); color: var(--text); ');
    assert.equal(rule(top, '.set-secmenu .menu li.menu-head ~ li:not(.menu-head)'), ' margin-left: 10px; border-left: 1px solid var(--line-strong); ', 'the line at the header\'s text, which is padded 10 px');
    assert.match(rule(top, '.menu li.menu-head'), /padding: 0 10px; font-size: var\(--fs-small\); font-weight: 600;/);
  });

  test('(\u2212) 0.6.0 (LC): the shared menu heading rule is unchanged: only the Section menu\'s is restyled', () => {
    assert.match(rule(top, '.menu li.menu-head'), /^ margin: 6px 0 2px; padding: 0 10px; font-size: var\(--fs-small\); font-weight: 600; letter-spacing: 0\.02em; color: var\(--text-muted\); $/);
    assert.equal(rule(top, '.menu li.menu-head ~ li:not(.menu-head)'), null);
  });

  test('(+) each marker has its own colour token next to its icon and words: Unsaved --accent, Needs a fix --danger; (\u2212) never the same colour', () => {
    assert.match(rule(top, '.set-mark'), /color: var\(--accent\);/);
    assert.match(rule(top, '.set-mark[data-k="err"]'), /color: var\(--danger\);/);
    assert.match(rule(top, '.set-mk'), /color: var\(--accent\);/);
    assert.match(rule(top, '.set-mk[data-k="err"]'), /color: var\(--danger\);/);
  });

  test('(+) 0.6.0 (PSUX): a press on a marker\'s icon lands on its link: .set-mark takes no pointer events, so swapping the icon cannot lose that click', () => {
    assert.match(rule(top, '.set-mark'), /pointer-events: none;/);
  });

  test('(\u2212) 0.6.0 (PSUX): the list link and the menu\'s marker still take presses: only the link\'s icon does not', () => {
    for (const sel of ['.set-index a', '.set-mk', '.set-mk .ic']) assert.doesNotMatch(rule(top, sel), /pointer-events/, sel);
  });

  test('(+) the footer bar sits under the scroll area (not sticky over it) and wraps; the Settings scroll area is the container the menu rule measures', () => {
    assert.match(rule(top, '.savebar'), /^ display: flex; flex-wrap: wrap;/);
    assert.doesNotMatch(rule(top, '.savebar'), /sticky|box-shadow/, 'the bar is outside .scroll: nothing to stick over');
    assert.match(rule(top, '#set-scroll'), /container: setmain \/ inline-size;/);
  });

  test('(+) 0.6.0 (PSUX): below a focused field the Settings scroll area keeps only the focus ring\'s reach: #set-scroll, scroll-padding-bottom var(--sp-1)', () => {
    assert.match(rule(top, '#set-scroll'), /scroll-padding-bottom: var\(--sp-1\);/);
  });

  test('(\u2212) 0.6.0 (PSUX): the other screens\' scroll areas keep 64 px: .scroll is unchanged', () => {
    assert.match(rule(top, '.scroll'), /scroll-padding-bottom: 64px;/);
  });

  test('(+) the narrow menu\'s button stays inside its column: it may wrap its words and markers (a 320 px window, 400 % zoom); (\u2212) other value menus keep one line', () => {
    assert.match(rule(top, '.set-secmenu .menu-wrap'), /max-width: 100%;/);
    const btn = rule(top, '.set-secmenu .menu-val');
    assert.match(btn, /max-width: 100%;/);
    assert.match(btn, /white-space: normal;/);
    assert.match(btn, /flex-wrap: wrap;/);
    assert.doesNotMatch(rule(top, '.menu-val'), /white-space|flex-wrap/, 'the shared .menu-val rule is unchanged');
    assert.doesNotMatch(rule(top, '.btn'), /white-space: normal/, 'buttons elsewhere keep one line');
  });

  test('(+) 0.6.0 (LC): the Section menu scrolls inside its own height and keeps a focus ring\'s reach at its edges; (\u2212) other menus are unchanged', () => {
    const own = rule(top, '.set-secmenu .menu');
    assert.ok(own, 'a rule for this menu alone');
    assert.match(own, /overflow-y: auto;/);
    // 5 px at both edges: a focus ring reaches 4 px outside its item, and a zoomed page rounds by part of a pixel
    assert.match(own, /(^|;)\s*padding-block: 5px;/);
    assert.match(own, /scroll-padding-block: 5px;/);
    assert.doesNotMatch(rule(top, '.menu'), /overflow|max-height|scroll-padding/);
  });

  test('(+) below a 520 px Settings column the list leaves the side and the menu shows; (\u2212) the menu is hidden at 520 px and up, and no @media rule hides or stacks the list', () => {
    assert.match(rule(top, '.set-secmenu'), /display: none;/);
    const narrow = block(CSS, '@container setmain (max-width: 32.4375rem)');
    assert.ok(narrow, 'one container rule, by the column\'s own width');
    assert.match(rule(narrow, '.set-grid'), /grid-template-columns: minmax\(0, 1fr\);/);
    assert.match(rule(narrow, '.set-index'), /display: none;/);
    assert.match(rule(narrow, '.set-secmenu'), /display: block;/);
    assert.equal(CSS.split('@container setmain').length - 1, 1);
    for (const m of CSS.matchAll(/@media[^{]*\{/g)) {
      const body = block(CSS, m[0]);
      assert.doesNotMatch(body, /\.set-grid|\.set-index|\.set-secmenu/, m[0]);
    }
  });
});

// ---- settings.js: one page at a time -------------------------------------------------------------------------------------------------

describe('settings.js: one page shown, the switch, the title and the focus (design-060-psux 1.3, 1.4)', () => {
  test('(+) entering shows only the page the route names, before any await: the list marks it current and the title names it', () => {
    for (const [sec, label] of PAGES) {
      const r = rig();
      r.enter(sec); // not awaited: the page is shown at once
      assert.deepEqual(r.shown(), [sec], sec);
      assert.deepEqual(r.$$('.set-index a[aria-current="page"]').map((a) => a.dataset.sec), [sec], sec);
      assert.equal(r.document.title, TITLE(label), sec);
    }
  });

  test('(\u2212) entering with an id that is not a listed page shows Appearance and never looks the id up', () => {
    for (const bad of ['x', 's-models', 'models"]', 'market', 'Plugins', '']) {
      const r = rig();
      r.enter(bad);
      assert.deepEqual(r.shown(), ['appearance'], bad);
      const listed = SETTINGS_SECTIONS.flatMap((sec) => [`s-${sec}`, `s-${sec}-h`]);
      assert.deepEqual(r.log.ids.filter((id) => !listed.includes(id) && !/^set-|^ps-set-|^sg-/.test(id)), [], `${bad}: ${JSON.stringify(r.log.ids)}`);
    }
  });

  test('(+) a plain click on a list link: replaceState(history.state, \'\', #settings/<id>), that page shown, the title, the h2 focused without a scroll, the scroll area back at the top', async () => {
    const r = rig();
    await r.enter('appearance');
    r.el('set-scroll').scrollTop = 420;
    for (const [sec, label] of PAGES.slice(1)) {
      const e = r.link(sec).fire('click');
      assert.equal(e.defaultPrevented, true, sec);
      assert.equal(r.log.replaced.at(-1)[0], r.ctx.history.state, `${sec}: the same state object (the Back stamp stays)`);
      assert.equal(r.log.replaced.at(-1)[1], `#settings/${sec}`);
      assert.deepEqual(r.shown(), [sec]);
      assert.equal(r.document.title, TITLE(label));
      const head = r.el(`s-${sec}-h`);
      assert.equal(focus.el, head, `${sec}: focus on its h2`);
      assert.deepEqual(plain(head.focusOpts), { preventScroll: true });
      assert.equal(head.tabIndex, -1);
      assert.equal(r.el('set-scroll').scrollTop, 0);
    }
    assert.deepEqual([r.log.pushed, r.log.hashSet, r.log.assigned], [[], [], []], 'no new entry, no hash change, no navigation');
  });

  test('(\u2212) a middle or modifier click is left to the browser: nothing switched, nothing replaced', async () => {
    const r = rig();
    await r.enter('appearance');
    for (const extra of [{ button: 1 }, { metaKey: true }, { ctrlKey: true }, { shiftKey: true }, { altKey: true }]) {
      const e = r.link('models').fire('click', extra);
      assert.equal(e.defaultPrevented, false, JSON.stringify(extra));
    }
    assert.deepEqual(r.shown(), ['appearance']);
    assert.deepEqual(r.log.replaced, []);
  });

  test('(+) unsaved typed edits survive a switch: every form page stays in the one form, only hidden', async () => {
    const r = rig();
    await r.enter('panes');
    r.type('set-max', '5');
    r.link('models').fire('click');
    assert.equal(r.el('set-max').value, '5');
    assert.equal(r.el('set-max').closest('form'), r.form());
    assert.equal(r.bar().hidden, false);
  });

  test('(+) a replaceState that throws (WebKit limits how often an address may be replaced) still switches the page, with its title and focus', async () => {
    const r = rig();
    await r.enter('appearance');
    let tried = 0;
    r.ctx.history.replaceState = () => { tried += 1; throw new Error('too many calls'); };
    r.link('models').fire('click');
    assert.equal(tried, 1);
    assert.deepEqual(r.shown(), ['models']);
    assert.equal(r.document.title, TITLE('Models'));
    assert.equal(focus.el, r.el('s-models-h'));
  });

  test('(\u2212) a switch to an id that is not a listed page with a section changes nothing: nothing replaced, the page and its title stay', async () => {
    const r = rig();
    await r.enter('panes');
    for (const bad of ['market', 's-models', 'models"]', '']) r.hooks.showSettingsSection(bad);
    assert.deepEqual(r.log.replaced, []);
    assert.deepEqual(r.shown(), ['panes']);
    assert.equal(r.document.title, TITLE('Panes and limits'));
    r.hooks.showSettingsSection('models'); // the control: a listed page does switch
    assert.deepEqual([r.log.replaced.map(([, u]) => u), r.shown()], [['#settings/models'], ['models']]);
  });
});

describe('settings.js: the footer bar names the pages with unsaved edits, and the markers (design-060-psux 1.1, 1.3)', () => {
  test('(+) one page: "Unsaved changes in Panes and limits", the name a button that switches to it', async () => {
    const r = rig();
    await r.enter('panes');
    r.type('set-max', '5');
    assert.equal(r.bar().hidden, false);
    assert.equal(r.where().textContent, 'Unsaved changes in Panes and limits');
    const names = r.$$('button', r.where());
    assert.deepEqual(names.map((b) => [classesOf(b).join(' '), b.attrs.type, b.textContent]), [['btn link', 'button', 'Panes and limits']]);
    r.link('appearance').fire('click');
    names[0].fire('click');
    assert.deepEqual(r.shown(), ['panes']);
    assert.equal(r.log.replaced.at(-1)[1], '#settings/panes');
    assert.equal(focus.el, r.el('s-panes-h'));
  });

  test('(+) two pages: "<A> and <B>"; three or more: the first two and "and <n> more", in page order', async () => {
    const r = rig();
    await r.enter('appearance');
    r.type('set-keep-days', '9');
    r.type('set-max', '5');
    assert.equal(r.where().textContent, 'Unsaved changes in Panes and limits and Attachments');
    assert.deepEqual(r.$$('button', r.where()).map((b) => b.textContent), ['Panes and limits', 'Attachments']);
    r.check('set-singlekey', false);
    assert.equal(r.where().textContent, 'Unsaved changes in Appearance, Panes and limits and 1 more');
    r.pick('fit', 'off');
    r.check('set-rc', true);
    assert.equal(r.where().textContent, 'Unsaved changes in Appearance, Remote Control and 3 more');
    assert.deepEqual(r.$$('button', r.where()).map((b) => b.textContent), ['Appearance', 'Remote Control']);
  });

  test('(\u2212) the bar names no page while nothing differs, and a change made back hides it again', async () => {
    const r = rig();
    await r.enter('appearance');
    assert.equal(r.bar().hidden, true);
    assert.equal(r.where().textContent, '');
    r.type('set-max', '5');
    r.type('set-max', '3');
    assert.equal(r.bar().hidden, true);
    assert.equal(r.where().textContent, '');
    assert.deepEqual(marked(r), []);
  });

  test('(+) every form page is named by its own fields: each part of the form maps to the page it sits on', async () => {
    const edits = [
      ['appearance', (r) => r.pick('theme', 'dark')], ['models', (r) => { r.el('set-model-builder').value = 'opus'; r.el('set-model-builder').fire('change'); }],
      ['compact', (r) => r.type('set-compact-pct', '70')], ['rc', (r) => r.type('set-rc-prefix', 'shop')], ['perm', (r) => r.pick('perm', 'plan')],
      ['panes', (r) => r.pick('place', 'under-last')], ['fit', (r) => r.pick('fit', 'fill')], ['attach', (r) => r.type('set-keep-days', '3')],
    ];
    for (const [sec, edit] of edits) {
      const r = rig();
      await r.enter('skills');
      edit(r);
      assert.deepEqual(marked(r), [sec], sec);
      assert.equal(r.where().textContent, `Unsaved changes in ${LABEL[sec]}`, sec);
    }
  });

  test('(+) the Unsaved marker: i-m-edits, ", unsaved changes" for a screen reader, the title "Unsaved changes"; (\u2212) no other link has one', async () => {
    const r = rig();
    await r.enter('appearance');
    r.type('set-max', '5');
    assert.deepEqual(r.mark('panes'), { icon: '#i-m-edits', k: null, sr: ', unsaved changes', title: 'Unsaved changes' });
    for (const [sec] of PAGES.filter(([s]) => s !== 'panes')) assert.deepEqual(r.mark(sec), { icon: null, k: null, sr: '', title: null }, sec);
    assert.equal(r.link('panes').firstElementChild.textContent, 'Panes and limits', 'the label stays first');
    const svg = r.link('panes').all((n) => n.tag === 'svg')[0];
    assert.equal(svg.attrs['aria-hidden'], 'true');
    assert.deepEqual(svg.attrs.class.split(' ').sort(), ['ic', 'set-mark']);
  });

  test('(+) 0.6.0 (PSUX): leaving an edited field (change, then blur) draws neither the bar\'s page names nor an unchanged list marker again, so the press that took the focus still clicks', async () => {
    const r = rig();
    await r.enter('compact');
    r.type('set-max', '5');
    r.type('set-compact-pct', '70');
    const nodes = () => [...r.$$('button', r.where()), ...r.link('compact').kids, ...r.link('panes').kids];
    const before = nodes();
    const drawn = [];
    for (const [name, node] of [['bar', r.where()], ['compact link', r.link('compact')], ['panes link', r.link('panes')]]) {
      const real = node.replaceChildren;
      node.replaceChildren = (...kids) => { drawn.push(name); real.apply(node, kids); };
    }
    r.el('set-compact-pct').fire('change'); // a press elsewhere takes the focus: the browser fires change, then blur
    r.el('set-compact-pct').fire('blur');
    assert.deepEqual(drawn, [], 'a node removed or put back between mousedown and mouseup gets no click');
    const after = nodes();
    assert.equal(after.length, before.length);
    after.forEach((n, i) => assert.equal(n, before[i]));
    before[1].fire('click'); // the bar's "Panes and limits"
    assert.deepEqual(r.shown(), ['panes']);
  });

  test('(\u2212) 0.6.0 (PSUX): a change of the pages is still drawn: the "and <n> more" count alone, and the same edit again after Discard', async () => {
    const r = rig();
    await r.enter('appearance');
    r.check('set-singlekey', false);
    r.type('set-max', '5');
    r.type('set-keep-days', '9');
    assert.equal(r.where().textContent, 'Unsaved changes in Appearance, Panes and limits and 1 more');
    r.pick('fit', 'off');
    assert.equal(r.where().textContent, 'Unsaved changes in Appearance, Panes and limits and 2 more', 'only the count changed');
    r.el('set-discard').fire('click');
    assert.deepEqual([r.where().textContent, marked(r)], ['', []]);
    r.type('set-max', '5');
    assert.deepEqual([r.where().textContent, marked(r)], ['Unsaved changes in Panes and limits', ['panes']]);
  });

  test('(+) 0.6.0 (PSUX): after a refused Save, leaving a corrected field swaps only the marker after the link\'s label, so a press on the page\'s own link still clicks', async () => {
    const r = await corrected();
    const a = r.link('rc');
    const label = a.firstElementChild;
    const drawn = [];
    for (const [name, node, method] of [['link', a, 'replaceChildren'], ['label', label, 'remove']]) {
      const real = node[method];
      node[method] = (...args) => { drawn.push(name); real.apply(node, args); };
    }
    leavePrefix(r);
    assert.deepEqual(drawn, [], 'a label removed or put back between mousedown and mouseup gets no click');
    assert.equal(a.firstElementChild, label);
    assert.deepEqual(r.mark('rc'), { icon: '#i-m-edits', k: null, sr: ', unsaved changes', title: 'Unsaved changes' });
    assert.equal(a.kids.length, 3, 'the label, the words for a screen reader and the icon: the old marker is gone');
    const before = r.log.replaced.length;
    label.fire('click');
    assert.deepEqual([r.log.replaced.length - before, r.log.replaced.at(-1)[1]], [1, '#settings/rc']);
    assert.equal(focus.el, r.el('s-rc-h'));
  });

  test('(+) the bar shows on every page, Plugins and Skills too, and Save is reachable there (Mod+Enter clicks it on any page)', async () => {
    const r = rig();
    await r.enter('panes');
    r.type('set-max', '5');
    for (const sec of ['plugins', 'skills', 'tpl']) {
      r.link(sec).fire('click');
      assert.equal(hidden(r.el('set-save')), false, sec);
      assert.equal(r.el('set-save').attrs.form, 'set-form');
    }
    const app = code(read('app.js'));
    assert.match(app, /state\.route\.name === 'settings' && !\$\('#set-bar'\)\.hidden \? \$\('#set-save'\)/, 'Mod+Enter: the same check on every page');
  });

  test('(+) Discard and a successful Save clear the bar and every marker', async () => {
    const r = rig();
    await r.enter('appearance');
    r.type('set-max', '5');
    r.el('set-discard').fire('click');
    assert.deepEqual([r.bar().hidden, marked(r), r.where().textContent], [true, [], '']);
    r.type('set-max', '6');
    r.submit();
    await settle();
    assert.deepEqual([r.bar().hidden, marked(r)], [true, []]);
    assert.deepEqual(r.log.toasts, ['Settings saved']);
  });
});

describe('settings.js: Save with errors goes to the first bad field\'s page (design-060-psux 1.3)', () => {
  test('(+) a bad field on two hidden pages: the first one in page order is shown through replaceState, both are marked "Needs a fix", the summary names them, the field has focus', async () => {
    const r = rig();
    await r.enter('appearance');
    r.type('set-keep-days', '99');
    r.type('set-max', '12');
    r.submit();
    await settle();
    assert.deepEqual(r.shown(), ['panes']);
    assert.equal(r.log.replaced.at(-1)[0], r.ctx.history.state);
    assert.equal(r.log.replaced.at(-1)[1], '#settings/panes');
    assert.equal(r.document.title, TITLE('Panes and limits'));
    assert.equal(focus.el, r.el('set-max'), 'the first bad field, not the heading');
    assert.deepEqual(r.mark('panes'), { icon: '#i-warn', k: 'err', sr: ', needs a fix', title: 'Needs a fix' });
    assert.deepEqual(r.mark('attach'), { icon: '#i-warn', k: 'err', sr: ', needs a fix', title: 'Needs a fix' });
    assert.deepEqual(marked(r), ['panes', 'attach'], 'Needs a fix replaces Unsaved');
    assert.equal(r.el('set-sum').hidden, false);
    assert.equal(r.el('set-sum-text').textContent, '2 fields need a fix before saving: 1 on Panes and limits, 1 on Attachments.');
    assert.equal(hidden(r.el('set-sum')), false, 'the summary shows above the page');
    assert.equal(r.log.calls.filter((c) => c.method === 'PUT').length, 0);
  });

  test('(+) one page: "1 field needs a fix before saving, on the <page> page."; two fields there: "2 fields need ..."', async () => {
    const r = rig();
    await r.enter('skills');
    r.type('set-max', '12');
    r.submit();
    await settle();
    assert.equal(r.el('set-sum-text').textContent, '1 field needs a fix before saving, on the Panes and limits page.');
    const m = rig();
    await m.enter('appearance');
    for (const role of ['builder', 'scout']) {
      m.el(`set-model-${role}`).value = CUSTOM;
      m.el(`set-model-${role}`).fire('change');
      m.type(`set-model-${role}-custom`, 'Not An Id');
    }
    m.submit();
    await settle();
    assert.equal(m.el('set-sum-text').textContent, '2 fields need a fix before saving, on the Models page.');
    assert.deepEqual(m.shown(), ['models']);
    assert.equal(focus.el, m.el('set-model-builder-custom'));
  });

  test('(\u2212) a valid Save shows no marker, does not switch and replaces nothing; a fixed field drops its page\'s "Needs a fix"', async () => {
    const r = rig();
    await r.enter('appearance');
    r.type('set-max', '5');
    r.submit();
    await settle();
    assert.deepEqual([r.shown(), marked(r), r.log.replaced], [['appearance'], [], []]);
    const f = rig();
    await f.enter('appearance');
    f.type('set-keep-days', '99');
    f.type('set-max', '12');
    f.submit();
    await settle();
    f.ctx.fieldError(f.el('set-keep-days'), ''); // as the field's own check does once its value is valid
    f.type('set-keep-days', '9');
    assert.deepEqual(f.mark('attach'), { icon: '#i-m-edits', k: null, sr: ', unsaved changes', title: 'Unsaved changes' }, 'back to Unsaved: its edit is still not saved');
    assert.equal(f.mark('panes').k, 'err');
  });
});

describe('settings.js: the narrow "Section: <name>" menu (owner, answer-PSUX2-F item 2)', () => {
  test('(+) one menuEl: the button shows "Section: <page>", the groups stay as labels, one item per page, the current one marked; no item is a link', async () => {
    const r = rig();
    await r.enter('models');
    const btn = r.menuBtn();
    assert.ok(btn, 'a menu button in #set-secmenu');
    assert.equal(r.$$('#set-secmenu [data-menu-btn]').length, 1);
    assert.equal(btn.attrs['aria-label'], 'Section: Models');
    assert.match(btn.textContent, /^Section: Models$/);
    assert.equal(btn.attrs['aria-expanded'], 'false');
    const items = r.menuItems();
    const heads = items.filter((li) => classesOf(li).includes('menu-head'));
    assert.deepEqual(heads.map((li) => li.textContent), ['Agents', 'Sessions', 'Projects']);
    const order = items.map((li) => (classesOf(li).includes('menu-head') ? `[${li.textContent}]` : li.all((n) => n.tag === 'button')[0].attrs['data-fk']));
    assert.deepEqual(order, ['secmenu:appearance', '[Agents]', 'secmenu:models', 'secmenu:compact', 'secmenu:rc', 'secmenu:perm', 'secmenu:panes', '[Sessions]', 'secmenu:fit', 'secmenu:attach', '[Projects]', 'secmenu:tpl', 'secmenu:plugins', 'secmenu:skills']);
    const cur = r.$$('#set-secmenu .menu button[aria-current="true"]');
    assert.deepEqual(cur.map((b) => b.attrs['data-fk']), ['secmenu:models']);
    assert.equal(r.$$('#set-secmenu .menu a').length, 0);
  });

  test('(+) a pick is the same switch as a list click: replaceState(history.state, ...), the title, the focus on the h2, and the menu is drawn again for the new page', async () => {
    const r = rig();
    await r.enter('appearance');
    const old = r.menuBtn();
    const pick = r.$$('#set-secmenu .menu button').find((b) => b.attrs['data-fk'] === 'secmenu:attach');
    pick.click();
    assert.equal(r.log.replaced.at(-1)[0], r.ctx.history.state);
    assert.equal(r.log.replaced.at(-1)[1], '#settings/attach');
    assert.deepEqual(r.shown(), ['attach']);
    assert.equal(r.document.title, TITLE('Attachments'));
    assert.equal(focus.el, r.el('s-attach-h'));
    assert.notEqual(r.menuBtn(), old, 'a new menu: none is left open to put the focus back on its button');
    assert.equal(r.menuBtn().attrs['aria-label'], 'Section: Attachments');
    assert.deepEqual([r.log.pushed, r.log.hashSet, r.log.assigned], [[], [], []]);
    const again = rig();
    await again.enter('fit');
    const before = again.menuBtn();
    again.$$('#set-secmenu .menu button').find((b) => b.attrs['data-fk'] === 'secmenu:fit').click();
    assert.equal(focus.el, again.el('s-fit-h'), 'picking the page already shown still moves the focus to its h2');
    assert.notEqual(again.menuBtn(), before);
  });

  test('(+) the items show their page\'s marker with its icon and word; the button says when a page it does not show has unsaved edits or needs a fix', async () => {
    const r = rig();
    await r.enter('panes');
    r.type('set-max', '5');
    assert.equal(r.menuBtn().attrs['aria-label'], 'Section: Panes and limits', 'its own page\'s edits are on screen');
    r.link('models').fire('click');
    const word = (fk) => {
      const b = r.$$('#set-secmenu .menu button').find((x) => x.attrs['data-fk'] === fk);
      const mk = b.all((n) => classesOf(n).includes('set-mk'))[0] ?? null;
      return mk && { k: mk.attrs['data-k'], icon: mk.all((n) => n.tag === 'use')[0]?.attrs.href, text: mk.textContent };
    };
    assert.deepEqual(word('secmenu:panes'), { k: 'edit', icon: '#i-m-edits', text: ', Unsaved' });
    assert.equal(word('secmenu:models'), null);
    const btn = r.menuBtn();
    assert.equal(btn.attrs['aria-label'], 'Section: Models, Unsaved elsewhere');
    const badge = btn.all((n) => classesOf(n).includes('set-mk'))[0];
    assert.deepEqual([badge.attrs['data-k'], badge.all((n) => n.tag === 'use')[0].attrs.href, badge.textContent], ['edit', '#i-m-edits', 'Unsaved elsewhere']);
    r.type('set-keep-days', '99');
    r.submit();
    await settle();
    r.link('models').fire('click');
    assert.deepEqual(word('secmenu:attach'), { k: 'err', icon: '#i-warn', text: ', Needs a fix' });
    assert.equal(r.menuBtn().attrs['aria-label'], 'Section: Models, Needs a fix elsewhere', 'a page that needs a fix comes before one with unsaved edits');
  });

  test('(+) 0.6.0 (PSUX): after a refused Save, leaving a corrected field keeps the menu button, so a press on it still reaches it; its items follow the new marker', async () => {
    const r = await corrected();
    const btn = r.menuBtn();
    const parts = [...btn.kids];
    const list = r.$('#set-secmenu .menu');
    const drawn = [];
    for (const [name, node] of [['host', r.el('set-secmenu')], ['wrap', btn.parent], ['button', btn]]) {
      const real = node.replaceChildren;
      node.replaceChildren = (...kids) => { drawn.push(name); real.apply(node, kids); };
    }
    leavePrefix(r);
    assert.equal(r.mark('rc').icon, '#i-m-edits', 'the control: the marker did change from "Needs a fix" to "Unsaved"');
    assert.deepEqual(drawn, [], 'a button removed or redrawn between mousedown and mouseup gets no click');
    assert.equal(r.menuBtn(), btn);
    assert.ok(btn.kids.length === parts.length && btn.kids.every((k, i) => k === parts[i]), 'the button\'s own words and icons stay');
    assert.equal(r.$('#set-secmenu .menu'), list, 'the list the button controls stays');
    assert.equal(btn.attrs['aria-label'], 'Section: Remote Control, Needs a fix elsewhere');
    const item = (sec) => r.$$('#set-secmenu .menu button').find((b) => b.attrs['data-fk'] === `secmenu:${sec}`);
    assert.equal(item('rc').all((n) => classesOf(n).includes('set-mk'))[0].textContent, ', Unsaved');
    assert.equal(r.$$('#set-secmenu .menu button').length, PAGES.length, 'the items are replaced, not added to');
    item('panes').click();
    assert.deepEqual(r.shown(), ['panes'], 'a replaced item still switches');
  });

  test('(\u2212) 0.6.0 (PSUX): a change of what the button says, without a switch, and a switch to the same page still draw a new button', async () => {
    const r = rig();
    await r.enter('models');
    const first = r.menuBtn();
    r.type('set-max', '5'); // a field of another page
    const unsaved = r.menuBtn();
    assert.notEqual(unsaved, first);
    assert.equal(unsaved.attrs['aria-label'], 'Section: Models, Unsaved elsewhere');
    r.el('set-discard').fire('click');
    const clean = r.menuBtn();
    assert.notEqual(clean, unsaved);
    assert.equal(clean.attrs['aria-label'], 'Section: Models');
    r.link('models').fire('click');
    assert.notEqual(r.menuBtn(), clean);
    assert.equal(r.$$('#set-secmenu [data-menu-btn]').length, 1);
  });

  test('(\u2212) a clean form: no marker in any item and none on the button', async () => {
    const r = rig();
    await r.enter('tpl');
    assert.equal(r.$$('#set-secmenu .set-mk').length, 0);
    assert.equal(r.menuBtn().attrs['aria-label'], 'Section: Rules template');
  });
});

// ---- 0.6.0 (LC): the open Section menu in a short scroll area ------------------------------------------------------------------------

describe('settings.js: the open Section menu is no taller than the room under its button (0.6.0 (LC))', () => {
  /** The scroll area ends at `bottom` and the button at `btn` (window px); a click on the button reaches the menu's host. */
  const open = (r, bottom, btn) => {
    r.el('set-scroll').getBoundingClientRect = () => ({ bottom });
    r.menuBtn().getBoundingClientRect = () => ({ bottom: btn });
    r.el('set-secmenu').fire('click');
    return r.$('#set-secmenu .menu').style.props['max-height'] ?? null;
  };

  test('(+) the cap is what is left of the area under the button, less 16 px, in whole px, and is measured again at each open', async () => {
    const r = rig();
    await r.enter('appearance');
    assert.equal(open(r, 533, 154), '363px');
    assert.equal(open(r, 400, 173.4), '210px');
    r.link('models').fire('click'); // a switch draws a new menu
    assert.equal(open(r, 533, 319), '198px');
  });

  test('(+) 119 px of room (600 x 800 at 150 % with the banner and an unsaved edit) still caps the menu', async () => {
    const r = rig();
    await r.enter('appearance');
    assert.equal(open(r, 308, 173), '119px');
  });

  test('(+) 86, 97 and 98 px of room (a short area with unsaved or refused edits) cap the menu too', async () => {
    const r = rig();
    await r.enter('appearance');
    for (const room of [86, 97, 98]) assert.equal(open(r, 189 + room, 173), `${room}px`);
  });

  test('(\u2212) with room for less than 60 px the menu stays as tall as its list, and an earlier cap is removed', async () => {
    const r = rig();
    await r.enter('appearance');
    assert.equal(open(r, 249, 173), '60px');
    assert.equal(open(r, 248, 173), null);
    assert.equal(open(r, 533, 154), '363px');
    assert.equal(open(r, 310, 300), null);
  });

  test('(+) closing the menu takes the cap off with the rest of its placement', async () => {
    const r = rig();
    await r.enter('appearance');
    assert.equal(open(r, 533, 154), '363px');
    const menu = r.$('#set-secmenu .menu');
    clearMenuPlacement(menu); // ui.js closeMenu
    assert.deepEqual(menu.style.props, {});
  });

  /** The body of app.css's rule for exactly this selector, or null. */
  const body = (sel) => new RegExp(`(?:^|\\n)${sel.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')} \\{([^}]*)\\}`).exec(CSS)?.[1] ?? null;

  test('(+) a capped menu is marked data-capped, and app.css keeps the wheel inside a menu so marked', async () => {
    const r = rig();
    await r.enter('appearance');
    assert.equal(open(r, 533, 154), '363px');
    assert.equal(r.$('#set-secmenu .menu').hasAttribute('data-capped'), true);
    assert.equal(body('.set-secmenu .menu[data-capped]'), ' overscroll-behavior: contain; ');
  });

  test('(\u2212) an uncapped menu and a closed one are not marked, and the rule for every Section menu leaves the wheel to chain', async () => {
    const r = rig();
    await r.enter('appearance');
    const marked = () => r.$('#set-secmenu .menu').hasAttribute('data-capped');
    assert.equal(open(r, 248, 173), null);
    assert.equal(marked(), false, 'under 60 px of room');
    open(r, 533, 154);
    open(r, 248, 173);
    assert.equal(marked(), false, 'an earlier mark goes with its cap');
    open(r, 533, 154);
    clearMenuPlacement(r.$('#set-secmenu .menu')); // ui.js closeMenu
    assert.equal(marked(), false, 'closing takes it off');
    const every = [...CSS.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter((m) => m[1].split(',').some((s) => s.trim() === '.set-secmenu .menu'));
    assert.ok(every.length > 0, 'the control: the scan sees the rule');
    for (const m of every) assert.doesNotMatch(m[2], /overscroll-behavior/);
  });

  test('(+) the cap is set before ui.js places the menu: the click is taken on the menu\'s host, which it reaches before the document', async () => {
    const r = rig();
    await r.enter('appearance');
    assert.equal((r.el('set-secmenu').listeners.click ?? []).length, 1);
    assert.equal((r.doc.listeners.click ?? []).length, 0);
  });
});

// ---- 0.6.0 (LC): a press and the blur that comes with it ------------------------------------------------------------------------------

// A press that takes the focus from a field: the browser fires mousedown, change, blur, mouseup, click, in that order; a timer
// set at mouseup runs after the click.
describe('settings.js: a blur that shows or clears an error waits for the press that caused it (0.6.0 (LC))', () => {
  const leave = (r, id) => { r.el(id).fire('change'); r.el(id).fire('blur'); };
  /** A field's error line: [hidden, aria-invalid]. */
  const line = (r, c) => [r.el(c.err).hidden, r.el(c.id).attrs['aria-invalid'] ?? 'false'];
  const CLEAN = [true, 'false'];
  const SHOWN = [false, 'true'];
  /** A press on `at` while the field `id` has the focus; `during` is asked while it is held and again before its click. */
  const press = (r, at, id, during, click = () => at.fire('click')) => {
    at.fire('mousedown');
    leave(r, id);
    during('held');
    at.fire('mouseup');
    during('before the click');
    click();
    r.tick();
  };
  const RC = { sec: 'rc', id: 'set-rc-prefix', err: 'set-rc-prefix-err', bad: 'Bad Prefix', good: 'good', open: (r) => r.check('set-rc', true) };
  const MODEL = {
    sec: 'models', id: 'set-model-scout-custom', err: 'set-model-scout-custom-err', bad: 'Bad Model', good: 'claude-haiku-5-5',
    open: (r) => { r.el('set-model-scout').value = CUSTOM; r.el('set-model-scout').fire('change'); },
  };
  const PCT = { sec: 'compact', id: 'set-compact-pct', err: 'set-compact-err', bad: '5', good: '70', open: () => {} };
  const opened = async (c) => {
    const r = rig();
    await r.enter(c.sec);
    c.open(r);
    return r;
  };

  for (const [name, c] of [['the Auto-compact number', PCT], ['a custom model ID', MODEL], ['the Name prefix', RC]]) {
    test(`(+) ${name}: the error its blur would show waits until the press has clicked`, async () => {
      const r = await opened(c);
      r.type(c.id, c.bad);
      press(r, r.link('appearance'), c.id, (when) => assert.deepEqual(line(r, c), CLEAN, `${when}: nothing moves under the press`));
      assert.deepEqual(line(r, c), SHOWN, 'then the check runs');
      assert.deepEqual(r.shown(), ['appearance'], 'and the press switched the page');
    });
  }

  // The Auto-compact number's error goes at the input that makes it valid (syncCompact), so its blur never has one to clear
  for (const [name, c] of [['a custom model ID', MODEL], ['the Name prefix', RC]]) {
    test(`(+) ${name}: the error its blur would clear stays until the press has clicked`, async () => {
      const r = await opened(c);
      r.type(c.id, c.bad);
      leave(r, c.id); // with no press: shown at once
      assert.deepEqual(line(r, c), SHOWN);
      r.type(c.id, c.good);
      press(r, r.link('appearance'), c.id, (when) => assert.deepEqual(line(r, c), SHOWN, `${when}: nothing moves under the press`));
      assert.deepEqual(line(r, c), CLEAN);
    });
  }

  test('(+) after a refused Save, a press on a list link while a corrected field has the focus changes no marker under it', async () => {
    const r = await corrected();
    press(r, r.link('panes'), RC.id, (when) => assert.deepEqual([line(r, RC), r.mark('rc').k], [SHOWN, 'err'], when));
    assert.deepEqual([line(r, RC), r.mark('rc').icon, r.shown()], [CLEAN, '#i-m-edits', ['panes']]);
  });

  test('(+) after a refused Save, a press on an item of the Section menu while a corrected field has the focus reaches that item: the items are not replaced under it', async () => {
    const r = await corrected();
    const item = () => r.$$('#set-secmenu .menu button').find((b) => b.attrs['data-fk'] === 'secmenu:panes');
    const pressed = item();
    // the items are fake elements that do not bubble, so the press events are fired on the menu's host in the markup
    press(r, r.el('set-secmenu'), RC.id, (when) => assert.equal(item(), pressed, `${when}: the pressed item is still in the menu`), () => pressed.click());
    assert.deepEqual([r.shown(), r.mark('rc').icon], [['panes'], '#i-m-edits']);
  });

  /** The Section menu's item for a page, as it is now. */
  const menuItem = (r, sec) => r.$$('#set-secmenu .menu button').find((b) => b.attrs['data-fk'] === `secmenu:${sec}`);

  test('(+) after a refused Save, a press on the Section button while a corrected field has the focus opens the menu, and its first item keeps the focus when the check has run', async () => {
    const r = await corrected();
    const first = () => menuItem(r, 'appearance');
    const before = first();
    press(r, r.el('set-secmenu'), RC.id, () => {}, () => first().focus()); // ui.js opens the menu on the click and focuses its first item
    assert.notEqual(first(), before, 'the control: the check ran and replaced the items');
    assert.equal(focus.el, first(), 'the focus is on the item that took the place of the focused one');
    assert.deepEqual([plain(focus.el.focusOpts), line(r, RC)], [{ preventScroll: true }, CLEAN], 'and nothing scrolls under it');
  });

  test('(+) a check that a key lets run while a later item of the menu has the focus keeps the focus on that item', async () => {
    const r = await corrected();
    const item = () => menuItem(r, 'skills');
    const host = r.el('set-secmenu');
    host.fire('mousedown'); // a press that gets no mouseup: the check waits for the next key
    leavePrefix(r);
    const before = item();
    before.focus();
    host.fire('keydown', { key: 'Tab', shiftKey: true });
    r.tick();
    assert.notEqual(item(), before, 'the control: the check ran and replaced the items');
    assert.equal(focus.el, item());
  });

  test('(+) Shift+Tab by Shift+Tab from a corrected field back into the open menu leaves the focus on the item it reaches', async () => {
    const r = await corrected();
    const before = menuItem(r, 'skills');
    r.el(RC.id).fire('keydown', { key: 'Tab', shiftKey: true });
    leavePrefix(r); // no press is held: the check runs at the blur, before the focus gets to the menu
    r.el('set-rc').focus();
    const item = menuItem(r, 'skills');
    assert.notEqual(item, before, 'the control: the items were replaced at the blur');
    item.focus(); // the second Shift+Tab
    r.tick();
    assert.equal(focus.el, menuItem(r, 'skills'));
  });

  // 0.6.0 (LC): WebKit puts a menu's scroll back to the top at replaceChildren, and so does the rig's menu (fake-dom.js)
  for (const [where, at] of [['on an item inside it', (r) => menuItem(r, 'skills')], ['outside it', (r) => r.el('set-rc')]]) {
    test(`(+) an open menu scrolled to 120 stays there when a marks redraw replaces its items, with the focus ${where}`, async () => {
      const r = await corrected();
      const menu = r.$('#set-secmenu .menu');
      const before = menuItem(r, 'skills');
      menu.hidden = false;
      menu.scrollTop = 120;
      at(r).focus();
      leavePrefix(r);
      assert.equal(r.$('#set-secmenu .menu'), menu, 'the control: the same menu');
      assert.notEqual(menuItem(r, 'skills'), before, 'the control: its items were replaced');
      assert.deepEqual([menu.scrollTop, menu.hidden], [120, false]);
      assert.equal(focus.el, at(r));
    });
  }

  test('(\u2212) a section switch draws a fresh menu at its top: the old menu\'s scroll offset is not carried over', async () => {
    const r = await corrected();
    const menu = r.$('#set-secmenu .menu');
    menu.hidden = false;
    menu.scrollTop = 120;
    menuItem(r, 'panes').click();
    const fresh = r.$('#set-secmenu .menu');
    assert.deepEqual(r.shown(), ['panes']);
    assert.notEqual(fresh, menu, 'the control: a new menu');
    assert.equal(fresh.scrollTop, 0);
  });

  for (const [where, at] of [['a list link', (r) => r.link('panes')], ['the Section button', (r) => r.menuBtn()]]) {
    test(`(\u2212) the marks are drawn again while ${where} has the focus: no focus moves`, async () => {
      const r = await corrected();
      const before = menuItem(r, 'appearance');
      const held = at(r);
      held.focus();
      leavePrefix(r);
      assert.notEqual(menuItem(r, 'appearance'), before, 'the control: the items were replaced');
      assert.equal(focus.el, held);
    });
  }

  test('(\u2212) two separate presses each queue one check, and no check runs twice', async () => {
    const r = await opened(RC);
    MODEL.open(r);
    const ran = []; // the field of every error line a check writes
    const real = r.ctx.fieldError;
    r.ctx.fieldError = (input, msg) => { ran.push(input.id); real(input, msg); };
    const at = r.link('rc');
    for (const c of [RC, MODEL]) {
      r.type(c.id, c.bad);
      ran.length = 0;
      press(r, at, c.id, () => assert.deepEqual(ran, [], `${c.id}: the check waits`));
      assert.deepEqual(ran, [c.id], `${c.id}: its own check ran once, and no earlier one with it`);
    }
    ran.length = 0;
    at.fire('keydown'); // a later key with no blur: nothing is left to run
    r.tick();
    assert.deepEqual(ran, []);
  });

  for (const end of ['contextmenu', 'dragend', 'keydown']) {
    test(`(\u2212) a press that gets a ${end} and no mouseup does not hold the checks for good`, async () => {
      const r = await opened(RC);
      r.type(RC.id, RC.bad);
      r.link('rc').fire('mousedown');
      leave(r, RC.id);
      assert.deepEqual(line(r, RC), CLEAN, 'the control: it was held');
      r.link('rc').fire(end);
      r.tick();
      assert.deepEqual(line(r, RC), SHOWN);
      r.type(RC.id, RC.good);
      leave(r, RC.id);
      assert.deepEqual(line(r, RC), CLEAN, 'and the next blur is checked at once');
    });
  }

  test('(\u2212) a second press that starts before the timer ran keeps the check waiting until it too has ended', async () => {
    const r = await opened(RC);
    r.type(RC.id, RC.bad);
    const at = r.link('rc');
    at.fire('mousedown');
    leave(r, RC.id);
    at.fire('mouseup');
    at.fire('mousedown');
    r.tick();
    assert.deepEqual(line(r, RC), CLEAN, 'the second press is held: nothing moves');
    at.fire('mouseup');
    r.tick();
    assert.deepEqual(line(r, RC), SHOWN);
  });

  test('(\u2212) with no press held, a blur by keyboard is checked at once, after an earlier press too', async () => {
    const r = await opened(RC);
    r.link('rc').fire('mousedown');
    r.link('rc').fire('mouseup');
    r.tick();
    r.type(RC.id, RC.bad);
    r.el(RC.id).fire('keydown', { key: 'Tab' });
    leave(r, RC.id);
    assert.deepEqual(line(r, RC), SHOWN);
  });

  test('(\u2212) the press that turns Remote Control off still clears the corrected prefix\'s error, though the field is disabled when the check runs', async () => {
    const r = await corrected();
    press(r, r.el('set-rc'), RC.id, () => {}, () => r.check('set-rc', false));
    assert.equal(r.el(RC.id).disabled, true);
    assert.deepEqual(line(r, RC), CLEAN);
  });
});

describe('ui.js menuEl: a group label item (0.6.0 (PSUX))', () => {
  test('(+) { heading } draws a plain li.menu-head with its words and no control', () => {
    const m = menuEl('Pages', [{ heading: 'Agents' }, { text: 'Models', fk: 'a', run() {}, current: true }], 'pages');
    const lis = m.all((n) => n.tag === 'li');
    assert.equal(lis[0].className, 'menu-head');
    assert.equal(lis[0].textContent, 'Agents');
    assert.equal(lis[0].all((n) => n.tag === 'button' || n.tag === 'a').length, 0);
    assert.equal(lis[1].all((n) => n.tag === 'button').length, 1);
  });

  test('(\u2212) a menu without headings draws no menu-head', () => {
    const m = menuEl('More', [{ text: 'A', fk: 'a', run() {} }, { text: 'B', fk: 'b', run() {}, group: true }], 'm');
    assert.equal(m.all((n) => n.tag === 'li' && n.className === 'menu-head').length, 0);
    assert.deepEqual(m.all((n) => n.tag === 'li').map((li) => li.className), ['', 'grp']);
    assert.equal(menuEl('P', [{ heading: 'G' }], 'p').all((n) => n.className === 'menu-head').length, 1, 'the control: a heading item does draw one');
  });
});

describe('app.js openKbd: "Change in Settings" while Settings shows (design-060-psux 1.2, Q5 A)', () => {
  const APP = read('app.js');
  const at = APP.indexOf('function openKbd(opener) {');
  const fn = APP.slice(at, APP.indexOf('\n}\n', at) + 2);
  const run = (route, hooks = {}) => {
    const log = { opened: [], shown: [] };
    const ctx = {
      openShortcuts: (o) => log.opened.push(o), isApp: true, MAC: false, singleKey: () => true,
      state: { route: { name: route } }, hooks: { showSettingsSection: (id) => log.shown.push(id), ...hooks },
    };
    vm.runInNewContext(`${fn}\nopenKbd('the-opener');`, ctx);
    return { log, ctx };
  };

  test('(+) on Settings, the window gets an onSettings that shows Appearance in place and answers true (no second Settings entry)', () => {
    const { log } = run('settings');
    assert.equal(log.opened.length, 1);
    assert.equal(log.opened[0].opener, 'the-opener');
    assert.equal(typeof log.opened[0].onSettings, 'function');
    assert.equal(log.opened[0].onSettings(), true);
    assert.deepEqual(log.shown, ['appearance']);
  });

  test('(\u2212) on any other screen onSettings answers false and switches nothing, so the window goes to Settings as before', () => {
    for (const route of ['dashboard', 'project', 'add-project']) {
      const { log } = run(route);
      assert.equal(log.opened[0].onSettings(), false, route);
      assert.deepEqual(log.shown, [], route);
    }
  });

  test('(\u2212) the route is read when the button is pressed, not when the window opened', () => {
    const { log, ctx } = run('dashboard');
    ctx.state.route = { name: 'settings' };
    assert.equal(log.opened[0].onSettings(), true);
    assert.deepEqual(log.shown, ['appearance']);
  });
});
