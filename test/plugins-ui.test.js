// 0.6.0 (PS, P2a): the plugin and skill rows and the Configure modal (public/ps.js), the project page's Project setup card and
// "Plugins and skills" dialog (public/project.js, index.html), and Settings holding defaults only (public/settings.js: the form's Save
// bar only on a real change; app.js initKeys). The browser is exercised by hand; here the real page code runs in a vm against a small
// fake DOM and recorded requests. Names are synthetic (`<name>@demo-market`). Design: design-060-ps.md section 6 and 9.8 (job states
// are P2b); the Save bar tests come from 0.3.4.
import { test, describe, before, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
import os from 'node:os';
import { listSkills } from '../src/collect/commands.js';
import { h, icon, setDirtyCheck } from '../public/dom.js';
import { menuEl, errText } from '../public/ui.js';
import { spawnLimits, effectiveAgents } from '../public/dash-model.js';
import { settingModeEl, MODE_META } from '../public/modes.js';
import { sortIds, countText, filterNote } from '../public/plugin-view.js';
import * as PV from '../public/ps-view.js';
import { stateItems, stateChip, installChip, rowsView, menuName, rowNote, summaryText } from '../public/ps-view.js';
import { diffEl, saveErrorText } from '../public/save-view.js';
import { fillModelSelect, CUSTOM, MODEL_ID, MODEL_HINT, ROLES, ROLE_LABEL, modelLabel, fillRoleOverride, effectiveRoleModels } from '../public/models-ui.js';
import { compactPreview } from '../public/ctx.js';
import { SETTINGS_SECTIONS } from '../public/nav.js';

const PUBLIC = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public');
const read = (f) => fs.readFileSync(path.join(PUBLIC, f), 'utf8');
const code = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|\s)\/\/.*$/gm, '$1');
const HTML = read('index.html');
const APP_CSS = read('app.css').replace(/\/\*[\s\S]*?\*\//g, '');
// 0.6.0 (PSUX): Settings shows one page at a time; each field's page and the section list's links are read from index.html
const SET_PAGE_OF = {};
for (const m of HTML.matchAll(/<section class="set-sec" id="s-(\w+)"[\s\S]*?<\/section>/g)) for (const i of m[0].matchAll(/\bid="([^"]+)"/g)) SET_PAGE_OF[i[1]] ??= m[1];
const SET_LINKS = [...HTML.matchAll(/<a href="#settings\/(\w+)" data-sec="\1"><span>([^<]+)<\/span><\/a>/g)].map((m) => [m[1], m[2]]);

/** The element children of the element whose open tag starts at `at` in `html`, as { tag, open, start, end }. 0.6.0 (PS, P2a). */
function childrenAt(html, at) {
  const src = html.replace(/<!--[\s\S]*?-->/g, (c) => ' '.repeat(c.length));
  const VOID = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'source', 'track', 'wbr']);
  const re = /<(\/?)([a-zA-Z][a-zA-Z0-9-]*)\b[^>]*>/g;
  re.lastIndex = at;
  assert.equal(re.exec(src)?.index, at, 'an open tag starts there');
  const out = [];
  let depth = 0;
  for (let m = re.exec(src); m; m = re.exec(src)) {
    const [whole, close, name] = m;
    if (close) {
      if (depth === 0) return out; // the element's own close tag
      depth -= 1;
      if (depth === 0) out.at(-1).end = m.index + whole.length;
      continue;
    }
    const self = VOID.has(name.toLowerCase()) || whole.endsWith('/>');
    if (depth === 0) out.push({ tag: name.toLowerCase(), open: whole, start: m.index, end: self ? m.index + whole.length : -1 });
    if (!self) depth += 1;
  }
  throw new Error('the element is not closed');
}
const plain = (v) => JSON.parse(JSON.stringify(v)); // values built inside a vm have another realm's prototypes

// ---- a small fake DOM: just what dom.js h()/icon() and the page code touch ------------------------------------------------

let focused = null;
class El {
  constructor(tag, text = '') {
    this.tag = tag; this.attrs = {}; this.kids = []; this.listeners = {}; this.parent = null; this.own = text;
    this.className = ''; this.value = ''; this.checked = false; this.hidden = false; this.disabled = false; this.open = false;
    if (tag === 'textarea') {
      // a browser textarea keeps its value with every line end as LF (CRLF and a lone CR become LF)
      let v = '';
      Object.defineProperty(this, 'value', { get: () => v, set: (x) => { v = String(x).replace(/\r\n?/g, '\n'); }, enumerable: true, configurable: true });
    }
  }

  get dataset() {
    return new Proxy(this, { get: (t, k) => t.attrs[`data-${k}`], set: (t, k, v) => { t.attrs[`data-${k}`] = String(v); return true; }, deleteProperty: (t, k) => delete t.attrs[`data-${k}`] });
  }

  setAttribute(k, v) {
    this.attrs[k] = String(v);
    if (k === 'hidden') this.hidden = true;
    if (k === 'disabled') this.disabled = true;
    if (k === 'checked') this.checked = true;
    if (k === 'value') this.value = String(v); // an input's value attribute is its starting value
  }

  getAttribute(k) { return this.attrs[k] ?? null; }

  /** The class attribute as a token list (the rules dialog toggles one when Apply rules opens it). */
  get classList() {
    const names = () => new Set(String(this.attrs.class ?? '').split(/\s+/).filter(Boolean));
    const put = (set) => { this.attrs.class = [...set].join(' '); };
    return {
      toggle: (c, on) => { const set = names(); if (on ?? !set.has(c)) set.add(c); else set.delete(c); put(set); return set.has(c); },
      add: (...cs) => { const set = names(); for (const c of cs) set.add(c); put(set); },
      remove: (...cs) => { const set = names(); for (const c of cs) set.delete(c); put(set); },
      contains: (c) => names().has(c),
    };
  }

  removeAttribute(k) {
    delete this.attrs[k];
    if (k === 'hidden') this.hidden = false;
    if (k === 'disabled') this.disabled = false;
  }

  hasAttribute(k) { return k in this.attrs; }

  append(...nodes) { for (const n of nodes) this.kids.push(this.adopt(n)); }

  replaceChildren(...nodes) { this.kids = nodes.map((n) => this.adopt(n)); }

  adopt(n) {
    const node = typeof n === 'string' ? new El('#text', n) : n;
    node.parent = this;
    return node;
  }

  remove() { if (this.parent) this.parent.kids = this.parent.kids.filter((k) => k !== this); }

  get childNodes() { return this.kids; }

  get firstElementChild() { return this.kids.find((k) => k.tag !== '#text') ?? null; }

  set textContent(v) { this.kids = []; this.own = String(v); }

  get textContent() { return this.own + this.kids.map((k) => k.textContent).join(''); }

  addEventListener(type, fn) { (this.listeners[type] ??= []).push(fn); }

  fire(type, extra = {}) {
    const e = { type, target: this, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.stopped = true; }, ...extra };
    for (const fn of this.listeners[type] ?? []) fn(e);
    return e;
  }

  click() { if (!this.disabled) this.fire('click'); }

  focus() { focused = this; }

  showModal() { this.open = true; }

  close() { this.open = false; this.fire('close'); }

  /** Text as a screen reader builds a name from it: aria-hidden parts are left out. */
  get accName() {
    return this.attrs['aria-hidden'] === 'true' ? '' : this.own + this.kids.map((k) => k.accName).join('');
  }

  all(pred, out = []) {
    for (const k of this.kids) { if (pred(k)) out.push(k); k.all(pred, out); }
    return out;
  }

  byFk(fk) { return this.all((n) => n.attrs['data-fk'] === fk)[0] ?? null; }
}
const withClass = (cls) => (n) => n.className.split(' ').includes(cls);
/** The table rows of a list (0.6.0, PSUX): every `tr` that carries a data-key; the group toggle rows and the band do not. */
const keyRows = (host) => host.all((n) => n.tag === 'tr' && n.attrs['data-key'] !== undefined);
const txt = (n) => n.accName.replace(/\s+/g, ' ').trim();
/** A load or read failure's alert: its sentence and the labels of its buttons (Retry), apart, as the page joins them without a space. */
const failOf = (n) => {
  const a = n.all((x) => x.attrs.role === 'alert')[0];
  return a ? [a.all((x) => x.tag === 'p').map((x) => x.textContent).join(''), a.all((x) => x.tag === 'button').map((x) => x.textContent)] : null;
};

let saved;
before(() => {
  saved = { document: globalThis.document, Node: globalThis.Node };
  globalThis.Node = El;
  globalThis.document = { createElement: (tag) => new El(tag), createTextNode: (t) => new El('#text', t), createElementNS: (ns, tag) => new El(tag) };
});
after(() => {
  globalThis.document = saved.document;
  globalThis.Node = saved.Node;
});

/** Runs a whole page module in a vm: its import lines are dropped (the names come from `ctx`), `export` is dropped, `tail` returns what the test needs. */
function runModule(file, ctx, tail) {
  const src = code(read(file)).replace(/^import[\s\S]*?from '[^']+';$/gm, '').replace(/^export /gm, '');
  return vm.runInNewContext(`${src}\n${tail}`, ctx);
}

const settle = async () => { for (let i = 0; i < 4; i++) await new Promise((r) => setImmediate(r)); };
const KEY = '0123456789abcdef';
const PROJECT = { key: KEY, dir: '/work/demo-api', name: 'demo-api', rules: { state: 'nika' } };
const A = 'alpha-lint@demo-market';
const B = 'beta-fmt@demo-market';
const C = 'gamma-ci@other-market';
const GONE = 'lint-kit@demo-market';
const CFG_URL = `/api/app/projects/${KEY}/config`;
const ITEM_URL = `/api/app/projects/${KEY}/item`;
const DOT = '\u00b7';
const ELL = '\u2026';

const INSTALLED = [
  { id: A, version: '1.2.0', user: true, here: null, other: false },
  { id: B, version: '0.3.0', user: false, here: 'local', other: false },
  { id: C, version: '2.0.0', user: false, here: null, other: true },
];
const SKILLS = [
  { name: 'tidy', sources: ['user', 'project'], description: 'Tidy up', userInvocable: true, modelInvocable: true },
  { name: 'notes', sources: ['user'], description: 'Notes', userInvocable: true, modelInvocable: false },
  { name: 'fmt', sources: [], plugin: B, description: 'from beta', userInvocable: true, modelInvocable: true },
];
const CONFIG = {
  plugins: { [A]: 'off', [GONE]: 'on' }, skills: { tidy: 'name-only' }, models: {},
  effective: {
    plugins: { [A]: { state: 'off', from: 'project' }, [GONE]: { state: 'on', from: 'project' }, [B]: { state: 'on', from: 'settings' } },
    skills: { tidy: { state: 'name-only', from: 'project' }, notes: { state: 'on', from: 'settings' } },
  },
};
const DEFAULTS = { plugins: { [A]: 'on' }, skills: { notes: 'off' } };
const INFO = {
  id: A, marketplace: 'demo-market', manifest: true, name: 'alpha-lint', version: '1.2.0', description: 'Lints things', author: 'Demo',
  components: { skills: 2, commands: 1, agents: 0, hooks: true, mcpServers: false, lspServers: false, customPaths: false },
  options: [{ key: 'level', type: 'string', title: 'Level', default: 'strict', required: true }, { key: 'depth', type: 'number' }],
  sensitiveCount: 2, installed: { user: true, here: null, other: false },
};
const SKILL_TEXT = '---\nname: tidy\ndescription: Tidy up\n---\n\nKeep it tidy.\n';
const TIDY = {
  name: 'tidy', sources: ['user', 'project'],
  headers: [
    { source: 'user', name: 'tidy', description: 'Tidy up', argumentHint: '[path]', userInvocable: true, modelInvocable: false },
    { source: 'project', name: 'tidy', description: 'Tidy up', userInvocable: true, modelInvocable: true },
  ],
  body: SKILL_TEXT, editable: true,
};
const HASH = 'a'.repeat(64);
const SKILL_PATH = '.claude/skills/tidy/SKILL.md';
const MANY = Array.from({ length: 10 }, (_, i) => ({ id: `p${i}-kit@demo-market`, version: '1.0.0', user: true, here: null, other: false }));

/** setTimeout and clearTimeout that only record: a test runs a timer's `fn` itself (0.6.0 (PS, P2a)). */
function timerBox() {
  const timers = [];
  return {
    timers,
    setTimeout: (fn, ms) => { const t = { fn: () => { t.done = true; fn(); }, ms, done: false }; timers.push(t); return timers.length; },
    clearTimeout: (id) => { if (timers[id - 1]) timers[id - 1].done = true; },
  };
}

/** ps.js in a vm; `extra` gives appFetch, $ and announce. */
function psModule(extra) {
  const ctx = {
    h, icon, setDirtyCheck, menuEl, errText, diffEl, saveErrorText, ...PV, countText, filterNote,
    URLSearchParams, announce: () => {}, document: { get activeElement() { return focused; } },
    setTimeout: () => 0, clearTimeout: () => {}, ...extra,
  };
  return runModule('ps.js', ctx, '({ createPanel, loadPanel, dropPanel, drawPanel, pickState, openItem, chipEl, placeEl, item, skillDirty })');
}

// ---- ps.js: the rows of one level and the Configure modal --------------------------------------------------------------------

/**
 * A panel on fake hosts with recorded requests. `routes` answer `METHOD url` (a function of the JSON body, or 'throw'); the item
 * PUT applies the pick to the rig's own copy of the saved states, as the server does.
 */
function psRig({ level = 'project', routes = {}, installed = INSTALLED, skills = SKILLS, busyHost } = {}) {
  const calls = [];
  const applied = [];
  const savedBodies = [];
  const announced = [];
  const nodes = { '#dlg-ps-item': new El('dialog'), '#psi-h': new El('h2'), '#psi-d': new El('p'), '#psi-body': new El('div') };
  const q = level === 'project' ? `?project=${KEY}` : '';
  const start = level === 'project' ? CONFIG : DEFAULTS;
  const states = { plugins: { ...start.plugins }, skills: { ...start.skills } };
  const table = {
    [`GET /api/app/plugins/installed${q}`]: () => ({ status: 200, body: { plugins: installed } }),
    [`GET /api/app/skills${q}`]: () => ({ status: 200, body: { skills } }),
    [`GET ${CFG_URL}`]: () => ({ status: 200, body: CONFIG }),
    [`PUT ${level === 'project' ? ITEM_URL : '/api/app/settings/item'}`]: (json) => {
      const sec = json.kind === 'plugin' ? 'plugins' : 'skills';
      const next = { ...states[sec] };
      if (json.state === null) delete next[json.name];
      else next[json.name] = json.state;
      states[sec] = next;
      return { status: 200, body: { plugins: states.plugins, skills: states.skills, ...(level === 'project' ? { effective: CONFIG.effective } : {}) } };
    },
    ...routes,
  };
  const appFetch = async (url, opts = {}) => {
    const method = opts.method ?? 'GET';
    const json = opts.json === undefined ? undefined : plain(opts.json);
    calls.push({ method, url, json });
    const fn = table[`${method} ${url}`];
    if (!fn) throw new Error(`unexpected request ${method} ${url}`);
    const a = await fn(json);
    if (a === 'throw') throw new Error('down');
    return a;
  };
  const clock = timerBox();
  const api = psModule({ appFetch, $: (sel) => nodes[sel] ?? null, announce: (m) => announced.push(m), setTimeout: clock.setTimeout, clearTimeout: clock.clearTimeout });
  const hosts = { plugins: new El('div'), skills: new El('div') };
  const panel = api.createPanel({
    level, project: level === 'project' ? { key: KEY, name: 'demo-api' } : null, hosts,
    onSaved: (b) => savedBodies.push(plain(b)), onApply: () => applied.push(true), busyHost,
  });
  const r = {
    api, panel, hosts, nodes, calls, applied, savedBodies, announced, states, table, timers: clock.timers,
    dlg: nodes['#dlg-ps-item'], body: nodes['#psi-body'],
    load: async (o) => { const pr = api.loadPanel(panel, o ?? (level === 'settings' ? { states: DEFAULTS } : {})); await settle(); return pr; },
    rows: (sec) => hosts[sec].all((n) => n.tag === 'tr' && n.attrs['data-key'] !== undefined),
    row: (key) => [hosts.plugins, hosts.skills].map((x) => x.all((n) => n.tag === 'tr' && n.attrs['data-key'] === key)[0]).find(Boolean) ?? null,
    fk: (fk) => hosts.plugins.byFk(fk) ?? hosts.skills.byFk(fk),
    items: (kind, name) => hosts[kind === 'plugin' ? 'plugins' : 'skills'].all((n) => n.tag === 'button' && (n.attrs['data-fk'] ?? '').startsWith(`ps-pick:${kind}:${name}:`)),
    pick: async (kind, name, st) => { r.items(kind, name).find((b) => b.attrs['data-fk'] === `ps-pick:${kind}:${name}:${st}`).click(); await settle(); },
    configure: async (fk) => { r.fk(fk).click(); await settle(); },
    kv: (root) => root.all((n) => n.tag === 'dl')[0].all((n) => n.tag === 'dt' || n.tag === 'dd').map((n) => n.textContent),
  };
  return r;
}
const sts = (node) => node.all(withClass('ps-st')).map((n) => [n.attrs['data-st'], n.all((x) => x.tag === 'use')[0].attrs.href, txt(n)]);
const pairs = (flat) => flat.reduce((out, v, i) => (i % 2 ? [...out.slice(0, -1), [out.at(-1)[0], v]] : [...out, [v]]), []);

describe('the rows (ps.js)', () => {
  const colOf = (row, cls) => row.all(withClass(cls))[0];
  const nameOf = (row) => txt(row.all(withClass('ps-nm'))[0]);
  const chipsOf = (row) => row.all(withClass('ps-chips'))[0].all(withClass('chip')).map((c) => [txt(c), withClass('missing')(c), c.all((x) => x.tag === 'use')[0].attrs.href]);

  test('(+) a project panel says "Loading plugins\u2026" and "Loading skills\u2026" (aria-busy) and asks for the installed plugins, the skills and its config', async () => {
    const r = psRig();
    const pending = r.api.loadPanel(r.panel);
    assert.equal(r.panel.el.plugins.list.attrs['aria-busy'], 'true');
    assert.equal(r.panel.el.skills.list.attrs['aria-busy'], 'true');
    assert.equal(txt(r.panel.el.plugins.list), `Loading plugins${ELL}`);
    assert.equal(txt(r.panel.el.skills.list), `Loading skills${ELL}`);
    await pending;
    assert.deepEqual(r.calls.map((c) => `${c.method} ${c.url}`), [`GET /api/app/plugins/installed?project=${KEY}`, `GET /api/app/skills?project=${KEY}`, `GET ${CFG_URL}`]);
    assert.equal(r.panel.el.plugins.list.attrs['aria-busy'], 'false');
    assert.equal(r.panel.el.skills.list.attrs['aria-busy'], 'false');
  });

  test('(+) plugin rows, A to Z: the name, the exception chips, Marketplace, the state menu and Configure; a saved plugin that is gone is "Not installed"', async () => {
    const r = psRig();
    await r.load();
    const rows = r.rows('plugins');
    assert.deepEqual(rows.map((n) => n.attrs['data-key']), [A, B, C, GONE].map((id) => `plugin:${id}`));
    assert.deepEqual(rows.map(nameOf), ['alpha-lint', 'beta-fmt', 'gamma-ci', 'lint-kit']);
    assert.deepEqual(rows.map((n) => txt(colOf(n, 'col-mkt'))), ['demo-market', 'demo-market', 'other-market', 'demo-market']);
    assert.deepEqual(rows.map(chipsOf), [
      [], [['In this project', false, '#i-folder']],
      [['Only in another project', true, '#i-warn']], [['Not installed', true, '#i-warn']],
    ], '"Installed for you" is the plain case and a row never says it');
    const cfg = r.fk(`ps-cfg:plugin:${A}`);
    assert.equal(cfg.tag, 'button');
    assert.equal(cfg.attrs['aria-label'], `Configure ${A}`);
    assert.equal(cfg.attrs.title, 'Configure');
    assert.equal(cfg.attrs['aria-haspopup'], 'dialog');
    assert.equal(cfg.all((x) => x.tag === 'use')[0].attrs.href, '#i-wrench', 'the wrench: not the gear (Use Settings) and not the panel');
    assert.equal(cfg.parent, colOf(rows[0], 'col-act'), 'in the last column of its own row');
  });

  test('(+) project states: the menu offers "Use Settings \u00b7 <what Settings gives>", On, Off; its button is named "<id>: <state>, <where>"; notes say where', async () => {
    const r = psRig();
    await r.load();
    assert.deepEqual(r.items('plugin', A).map(txt), [`Use Settings ${DOT} Not set`, 'On', 'Off']);
    assert.deepEqual(r.items('plugin', A).map((b) => b.attrs['aria-current'] ?? null), [null, null, 'true']);
    assert.equal(r.fk(`ps-st:plugin:${A}`).attrs['aria-label'], `${A}: Off, set for this project`);
    assert.equal(r.fk(`ps-st:plugin:${B}`).attrs['aria-label'], `${B}: Use Settings ${DOT} On, from Settings`);
    assert.deepEqual(r.items('plugin', B).map(txt), [`Use Settings ${DOT} On`, 'On', 'Off']);
    const note = (id) => r.row(`plugin:${id}`).all((n) => withClass('ps-note')(n) || withClass('from-set')(n)).map((n) => [n.className, n.textContent]);
    assert.deepEqual(note(A), [['muted ps-note', 'set for this project']]);
    assert.deepEqual(note(B), [['muted from-set', 'from Settings']]);
  });

  test('(+) an own state is its chip alone; Use Settings is the gear segment and then the result chip', async () => {
    const r = psRig();
    await r.load();
    assert.deepEqual(sts(r.fk(`ps-st:plugin:${A}`)), [['off', '#i-x', 'Off']]);
    assert.deepEqual(sts(r.fk(`ps-st:plugin:${B}`)), [['inherit', '#i-gear', 'Use Settings'], ['on', '#i-check', 'On']]);
    assert.deepEqual(sts(r.fk(`ps-st:plugin:${C}`)), [['inherit', '#i-gear', 'Use Settings'], ['unset', '#i-m-unknown', 'Not set']]);
    assert.deepEqual(sts(r.fk(`ps-st:skill:tidy`)), [['name-only', '#i-eye-off', 'Name only']]);
  });

  test('(+) skill rows offer Use Settings, On, Name only, Slash only, Off; plugin skills sit in a collapsed group after the other rows, under "From plugins", with no menu', async () => {
    const r = psRig();
    await r.load();
    assert.deepEqual(r.rows('skills').map((n) => n.attrs['data-key']), ['skill:notes', 'skill:tidy'], 'a plugin\'s skills show once its group is open');
    assert.deepEqual(r.items('skill', 'tidy').map(txt), [`Use Settings ${DOT} Not set`, 'On', 'Name only', 'Slash only', 'Off']);
    assert.deepEqual(r.items('skill', 'notes').map(txt)[0], `Use Settings ${DOT} On`);
    assert.deepEqual(['skill:tidy', 'skill:notes'].map((k) => txt(colOf(r.row(k), 'col-src'))), [`This project ${DOT} also yours`, 'Yours']);
    const bodies = r.hosts.skills.all((n) => n.tag === 'tbody').map((n) => n.className);
    assert.deepEqual(bodies, ['ps-main', 'ps-sep', 'ps-plgrp'], 'the own rows first, then the band, then one group per plugin');
    assert.equal(txt(r.hosts.skills.all(withClass('ps-band'))[0]), `From plugins 1 ${DOT} Each follows its plugin.`);
    const tog = r.fk(`ps-tog:${B}`);
    assert.equal(tog.attrs['aria-expanded'], 'false');
    assert.ok(txt(tog).startsWith('beta-fmt:1 skill'), 'the group says its plugin and how many skills');
    assert.ok(txt(tog).includes('Follows its plugin'));
    tog.click();
    assert.equal(r.fk(`ps-tog:${B}`).attrs['aria-expanded'], 'true');
    const fmt = r.row(`plugin-skill:${B}:fmt`);
    assert.equal(fmt.all((n) => n.attrs['data-menu-btn'] !== undefined).length, 0);
    assert.equal(txt(colOf(fmt, 'col-src')), B);
    assert.equal(txt(colOf(fmt, 'col-state')), 'Follows plugin');
    assert.equal(fmt.byFk(`ps-cfg:plugin-skill:${B}:fmt`).attrs['aria-label'], `Configure fmt from ${B}`);
  });

  // 0.6.0 (PSUX-2a fix1, MF2): the fold span and the Source cell each get their own nodes (a real DOM moves a node to its new parent)
  test('(+) the fold and the Source cell of a skill row hold their own chips: a saved-but-gone skill, and "also yours" at a project; no node is in both', async () => {
    const g = await listRig(INSTALLED, SKILLS, {}, { gone: 'on' });
    const goneRow = g.row('skill:gone');
    const gFold = goneRow.all(withClass('ps-fold'))[0];
    const gCell = colOf(goneRow, 'col-src');
    assert.ok(txt(gFold).includes('Not found'), 'the fold shows the chip');
    assert.ok(txt(gCell).includes('Not found'), 'the cell shows the chip');
    assert.ok(gFold.kids.every((k) => !gCell.kids.includes(k)), 'the fold holds no node of the cell');
    const p = psRig();
    await p.load();
    const tidy = p.row('skill:tidy');
    const tFold = tidy.all(withClass('ps-fold'))[0];
    const tCell = colOf(tidy, 'col-src');
    assert.ok(txt(tFold).includes('also yours'), 'the fold shows "also yours"');
    assert.ok(txt(tCell).includes('also yours'), 'the cell shows "also yours"');
    assert.ok(tFold.kids.every((k) => !tCell.kids.includes(k)), 'the fold holds no node of the cell');
  });

  test('(\u2212) a plugin row never offers Name only or Slash only, and a plugin skill row has no state items', async () => {
    const r = psRig();
    await r.load();
    for (const id of [A, B, C, GONE]) assert.deepEqual(r.items('plugin', id).map((b) => b.attrs['data-fk'].split(':').at(-1)), ['inherit', 'on', 'off'], id);
    r.fk(`ps-tog:${B}`).click();
    assert.equal(r.hosts.skills.all((n) => (n.attrs['data-fk'] ?? '').startsWith('ps-pick:plugin-skill:')).length, 0);
    assert.equal(r.hosts.skills.all((n) => (n.attrs['data-fk'] ?? '').startsWith('ps-pick:skill:fmt:')).length, 0);
  });

  test('(+) a row is one table row: a name cell (th scope=row) that holds one block, then Marketplace or Source, State and Configure cells', async () => {
    const r = psRig();
    await r.load();
    r.fk(`ps-tog:${B}`).click();
    const rows = [...r.rows('plugins'), ...r.rows('skills')];
    assert.equal(rows.length, 7);
    for (const row of rows) {
      const key = row.attrs['data-key'];
      assert.equal(row.tag, 'tr', key);
      assert.deepEqual(row.kids.map((k) => k.tag), ['th', 'td', 'td', 'td'], key);
      assert.equal(row.kids[0].attrs.scope, 'row', key);
      assert.deepEqual(row.kids[0].kids.map((k) => k.className), ['ps-namecell'], key);
      assert.ok(withClass(key.startsWith('plugin:') ? 'col-mkt' : 'col-src')(row.kids[1]), key);
      assert.ok(withClass('col-state')(row.kids[2]), key);
      assert.ok(withClass('col-act')(row.kids[3]), key);
      assert.equal(row.kids[3].all((n) => n.tag === 'button').length, 1, `${key}: one Configure button`);
    }
  });

  const READ_ONLY = 'nika can set a skill only when its folder name is plain letters, digits, dots, underscores and dashes, with no space or hidden character.';
  // 0.6.0 (PS, P2AF): a user or project row is keyed by its folder; the frontmatter name is a muted mark; a folder nika cannot name is read only
  const KEYED = [
    { name: 'odd-folder', menuName: 'odd-name', sources: ['project'], description: 'Odd', userInvocable: true, modelInvocable: true },
    { name: 'odd X', menuName: 'odd-skill', settable: false, sources: ['project'], description: 'Escaped', userInvocable: true, modelInvocable: true },
    ...SKILLS,
  ];

  test('(+) a skill row\'s first line is its folder; with a menuName a muted mark beside it reads "/<menuName>" (screen readers: "in the / menu as /<menuName>"); the menu, Configure and the PUT use the folder', async () => {
    const r = psRig({ skills: KEYED });
    await r.load();
    const row = r.row('skill:odd-folder');
    assert.equal(nameOf(row), 'odd-folder', 'the folder is the name');
    assert.deepEqual(row.all(withClass('ps-mn')).map((n) => [n.className, txt(n)]), [['ps-mn muted', 'in the / menu as /odd-name']]);
    assert.equal(r.fk('ps-st:skill:odd-folder').attrs['aria-label'], 'odd-folder: Use Settings \u00b7 Not set, from Settings');
    assert.equal(r.fk('ps-cfg:skill:odd-folder').attrs['aria-label'], 'Configure odd-folder');
    await r.pick('skill', 'odd-folder', 'off');
    assert.deepEqual(r.calls.at(-1), { method: 'PUT', url: ITEM_URL, json: { kind: 'skill', name: 'odd-folder', state: 'off' } });
  });

  // 0.6.0 (PS, P2AF): the rows come from nika's own listing of synthetic folders, so the page shows what the server would send
  test('(\u2212) a skill hidden from the / menu (user-invocable: false) whose frontmatter name differs from its folder shows no menu mark', async () => {
    const tmp = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'nika-ps-menu-')));
    try {
      const claudeDir = path.join(tmp, 'claude');
      const projectDir = path.join(tmp, 'Proj');
      const put = (folder, head) => {
        fs.mkdirSync(path.join(projectDir, '.claude', 'skills', folder), { recursive: true });
        fs.writeFileSync(path.join(projectDir, '.claude', 'skills', folder, 'SKILL.md'), `---\n${head}description: d\n---\n`);
      };
      fs.mkdirSync(claudeDir, { recursive: true });
      put('quiet-folder', 'name: quiet\nuser-invocable: false\n');
      put('loud-folder', 'name: loud\n');
      const rows = await listSkills({ claudeDir, projectDir });
      const r = psRig({ skills: rows });
      await r.load();
      assert.equal(r.row('skill:quiet-folder').all(withClass('ps-mn')).length, 0, 'no menu mark for a skill the / menu does not list');
      assert.equal(nameOf(r.row('skill:quiet-folder')), 'quiet-folder');
      assert.deepEqual(r.row('skill:loud-folder').all(withClass('ps-mn')).map(txt), ['in the / menu as /loud']);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  test('(\u2212) a skill row with no menuName has the folder alone: no menu mark', async () => {
    const r = psRig({ skills: KEYED });
    await r.load();
    for (const n of ['tidy', 'notes']) assert.equal(r.row(`skill:${n}`).all(withClass('ps-mn')).length, 0, n);
    assert.equal(nameOf(r.row('skill:tidy')), 'tidy');
  });

  test('(\u2212) a read-only row (settable false): its name and menu mark, its source, "Can\'t be set" in the State cell and a Configure button; no state menu; it sorts after the others and its key is the cleaned name and its place', async () => {
    const r = psRig({ skills: KEYED });
    await r.load();
    const row = r.row('readonly:odd X:0');
    assert.ok(row, 'key readonly:<cleaned name>:<place>');
    assert.equal(nameOf(row), 'odd X');
    assert.deepEqual(row.all(withClass('ps-mn')).map(txt), ['in the / menu as /odd-skill']);
    assert.equal(txt(colOf(row, 'col-src')), 'This project');
    assert.equal(txt(colOf(row, 'col-state')), "Can't be set");
    assert.equal(row.all((n) => n.attrs['data-menu-btn'] !== undefined).length, 0, 'no state menu');
    assert.equal(r.items('skill', 'odd X').length, 0);
    assert.equal(r.fk('ps-cfg:readonly:odd X:0').attrs['aria-label'], 'Configure odd X');
    assert.deepEqual(r.rows('skills').map((n) => n.attrs['data-key']), ['skill:notes', 'skill:odd-folder', 'skill:tidy', 'readonly:odd X:0'], 'read-only rows last');
    assert.ok(r.hosts.skills.all(withClass('ps-notes'))[0].textContent.includes(READ_ONLY), 'the footnote says why');
  });

  test('(+) Settings: Not set, On, Off; the button says "default"; no "from Settings" note', async () => {
    const r = psRig({ level: 'settings' });
    await r.load();
    assert.deepEqual(r.calls.map((c) => `${c.method} ${c.url}`), ['GET /api/app/plugins/installed', 'GET /api/app/skills']);
    assert.deepEqual(r.items('plugin', A).map(txt), ['Not set', 'On', 'Off']);
    assert.equal(r.fk(`ps-st:plugin:${A}`).attrs['aria-label'], `${A}: On, default`);
    assert.equal(r.fk(`ps-st:plugin:${B}`).attrs['aria-label'], `${B}: Not set, default`);
    assert.deepEqual(r.items('skill', 'notes').map(txt), ['Not set', 'On', 'Name only', 'Slash only', 'Off']);
    assert.equal(r.hosts.plugins.all((n) => withClass('from-set')(n) || withClass('ps-note')(n)).length, 0);
    assert.deepEqual(r.rows('plugins').map((n) => n.all(withClass('ps-chips'))[0].all(withClass('chip')).map(txt)), [[], ['In projects only'], ['In projects only']]);
  });
});

describe('a pick saves at once (PUT .../item)', () => {
  test('(+) a pick sends exactly { kind, name, state }; Use Settings sends null; the row is drawn again from the answer', async () => {
    const r = psRig();
    await r.load();
    await r.pick('plugin', B, 'off');
    assert.deepEqual(r.calls.at(-1), { method: 'PUT', url: ITEM_URL, json: { kind: 'plugin', name: B, state: 'off' } });
    assert.equal(r.fk(`ps-st:plugin:${B}`).attrs['aria-label'], `${B}: Off, set for this project`);
    await r.pick('plugin', A, 'inherit');
    assert.deepEqual(r.calls.at(-1).json, { kind: 'plugin', name: A, state: null });
    await r.pick('skill', 'tidy', 'user-invocable-only');
    assert.deepEqual(r.calls.at(-1), { method: 'PUT', url: ITEM_URL, json: { kind: 'skill', name: 'tidy', state: 'user-invocable-only' } });
    assert.deepEqual(r.savedBodies.at(-1).skills, { tidy: 'user-invocable-only' });
  });

  test('(+) the status line after a pick: "Saved. Apply rules to write it into the project\'s files." with Apply rules\u2026', async () => {
    const r = psRig();
    await r.load();
    await r.pick('plugin', B, 'on');
    const st = r.panel.el.plugins.status;
    assert.equal(st.attrs.role, 'status');
    assert.equal(txt(st), `Saved. Apply rules to write it into the project's files. Apply rules${ELL}`);
    st.byFk('ps-apply:plugins').click();
    assert.deepEqual(r.applied, [true]);
    assert.equal(txt(r.panel.el.skills.status), '', 'only the section of the pick');
  });

  test('(+) Settings: PUT /api/app/settings/item, and the status line is "Saved." with no Apply rules', async () => {
    const r = psRig({ level: 'settings' });
    await r.load();
    await r.pick('skill', 'notes', 'name-only');
    assert.deepEqual(r.calls.at(-1), { method: 'PUT', url: '/api/app/settings/item', json: { kind: 'skill', name: 'notes', state: 'name-only' } });
    assert.equal(txt(r.panel.el.skills.status), 'Saved.');
    assert.equal(r.panel.el.skills.status.byFk('ps-apply:skills'), null);
  });

  test('(\u2212) a refusal shows the server\'s own text in the alert line (409 config-full is not "Larger than nika\'s limit.") and the row keeps its state', async () => {
    const full = "nika's settings file is full (256 KB). Remove some plugin or skill choices.";
    const r = psRig({ routes: { [`PUT ${ITEM_URL}`]: () => ({ status: 409, body: { error: 'config-full', code: 'EFBIG', message: full } }) } });
    await r.load();
    await r.pick('plugin', B, 'on');
    assert.equal(r.panel.el.plugins.alert.attrs.role, 'alert');
    assert.equal(txt(r.panel.el.plugins.alert), full);
    assert.notEqual(txt(r.panel.el.plugins.alert), "Larger than nika's limit.");
    assert.equal(txt(r.panel.el.plugins.status), '');
    assert.equal(r.fk(`ps-st:plugin:${B}`).attrs['aria-label'], `${B}: Use Settings ${DOT} On, from Settings`);
    assert.deepEqual(r.savedBodies, []);
    r.table[`PUT ${ITEM_URL}`] = () => ({ status: 409, body: { error: 'not-installed', message: 'this plugin is not installed' } });
    await r.pick('plugin', B, 'off');
    assert.equal(txt(r.panel.el.plugins.alert), 'this plugin is not installed');
    r.table[`PUT ${ITEM_URL}`] = () => 'throw';
    await r.pick('plugin', B, 'off');
    assert.equal(txt(r.panel.el.plugins.alert), 'Could not reach the nika server.');
  });

  test('(\u2212) a second pick of the same item while the first is on the way sends nothing', async () => {
    let release;
    const r = psRig();
    await r.load();
    const put = r.table[`PUT ${ITEM_URL}`];
    r.table[`PUT ${ITEM_URL}`] = (json) => new Promise((res) => { release = () => res(put(json)); });
    r.items('plugin', B).find((b) => b.attrs['data-fk'].endsWith(':off')).click();
    r.items('plugin', B).find((b) => b.attrs['data-fk'].endsWith(':on')).click();
    await settle();
    assert.equal(r.calls.filter((c) => c.method === 'PUT').length, 1);
    release();
    await settle();
    assert.equal(r.fk(`ps-st:plugin:${B}`).attrs['aria-label'], `${B}: Off, set for this project`);
  });

  test('(+) the focused menu button has the focus again after the row is drawn anew', async () => {
    const r = psRig();
    await r.load();
    r.fk(`ps-st:plugin:${B}`).focus();
    await r.pick('plugin', B, 'off');
    assert.equal(focused, r.fk(`ps-st:plugin:${B}`));
  });
});

describe('the live lines (status and alert)', () => {
  test('(+) every status and alert line is a div with its role, never hidden: in both sections, the state group and the SKILL.md editor', async () => {
    const r = psRig({ routes: { [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: TIDY }) } });
    await r.load();
    for (const sec of ['plugins', 'skills']) {
      for (const [k, role] of [['status', 'status'], ['alert', 'alert']]) {
        const n = r.panel.el[sec][k];
        assert.deepEqual([n.tag, n.attrs.role, n.hidden, n.parent === r.hosts[sec] || n.parent?.parent === r.hosts[sec]], ['div', role, false, true], `${sec} ${k}`);
      }
    }
    await r.configure('ps-cfg:skill:tidy');
    const live = r.body.all((n) => withClass('ps-status')(n) || withClass('ps-alert')(n));
    assert.deepEqual(live.map((n) => [n.tag, n.attrs.role, n.hidden]), [['div', 'status', false], ['div', 'alert', false], ['div', 'status', false], ['div', 'alert', false]]);
  });

  test('(\u2212) no CSS rule hides an empty live line: no :empty rule and no display: none for .ps-status or .ps-alert (and they are no p, which tokens.css hides when empty)', () => {
    assert.doesNotMatch(APP_CSS, /\.ps-(?:status|alert)[^{,]*:empty/);
    assert.doesNotMatch(APP_CSS, /\.ps-(?:status|alert)[^{]*\{[^}]*display:\s*none/);
    assert.doesNotMatch(code(read('ps.js')), /h\('p', \{ class: 'ps-(?:status|alert)'/);
  });
});

describe('loading, empty and error states, and the filter', () => {
  test('(+) nothing installed and no skills: "No plugins installed." and the skills sentence of the level', async () => {
    const r = psRig({ installed: [], skills: [], routes: { [`GET ${CFG_URL}`]: () => ({ status: 200, body: { plugins: {}, skills: {}, effective: {} } }) } });
    await r.load();
    assert.equal(txt(r.panel.el.plugins.list), 'No plugins installed yet. Install one in Claude Code with /plugin, then come back here.');
    assert.equal(txt(r.panel.el.skills.list), 'No skills found in your skills folder or this project.');
    const s = psRig({ level: 'settings', installed: [], skills: [] });
    s.api.loadPanel(s.panel, { states: {} });
    await settle();
    assert.equal(txt(s.panel.el.skills.list), 'No skills found in your skills folder.');
  });

  test('(+) a failed list is an alert with the reason and Retry; Retry asks again and draws the rows', async () => {
    const r = psRig({ routes: { [`GET /api/app/plugins/installed?project=${KEY}`]: () => ({ status: 500, body: { message: 'nope' } }) } });
    await r.load();
    assert.deepEqual(failOf(r.panel.el.plugins.list), ['Could not load the plugins: nope', ['Retry']]);
    assert.equal(r.rows('skills').length, 2, 'the skills still came (a plugin\'s skills sit in a group, closed)');
    r.table[`GET /api/app/plugins/installed?project=${KEY}`] = () => ({ status: 200, body: { plugins: INSTALLED } });
    r.panel.el.plugins.list.byFk('ps-retry:plugins').click();
    await settle();
    assert.equal(r.rows('plugins').length, 4);
  });

  test('(\u2212) a failed project config fails both sections (no rows drawn from half the data); a lost connection says so', async () => {
    const r = psRig({ routes: { [`GET ${CFG_URL}`]: () => 'throw' } });
    await r.load();
    assert.deepEqual(failOf(r.panel.el.plugins.list), ['Could not load the plugins: Could not reach the nika server.', ['Retry']]);
    assert.deepEqual(failOf(r.panel.el.skills.list), ['Could not load the skills: Could not reach the nika server.', ['Retry']]);
    assert.equal(r.rows('plugins').length + r.rows('skills').length, 0);
  });

  test('(+) more than 8 plugins show the filter bar and the summary line; the filter is a substring of the id; no match says so; 8 or fewer have no bar', async () => {
    const many = Array.from({ length: 10 }, (_, i) => ({ id: `p${i}-kit@demo-market`, version: '1.0.0', user: true, here: null, other: false }));
    const r = psRig({ level: 'settings', installed: many });
    await r.load({ states: {} }); // no saved defaults, so the rows are the ten installed plugins
    const e = r.panel.el.plugins;
    assert.equal(e.filter.hidden, false);
    assert.equal(e.host.attrs['data-filter'], undefined);
    assert.equal(e.sum.textContent, `10 installed for you ${DOT} 10 not set`);
    assert.equal(e.showing.textContent, '', 'no filter set: nothing to say');
    e.search.value = 'P3';
    e.search.fire('input');
    assert.deepEqual(r.rows('plugins').map((n) => n.attrs['data-key']), ['plugin:p3-kit@demo-market']);
    assert.equal(e.showing.textContent, 'Showing 1 of 10');
    assert.equal(e.sum.textContent, `10 installed for you ${DOT} 10 not set`, 'the summary counts the whole list, not the filter');
    e.search.value = 'zzz';
    e.search.fire('input');
    assert.equal(e.list.all(withClass('muted'))[0].textContent, 'No plugin matches \u201czzz\u201d.');
    assert.deepEqual(e.list.all((n) => n.tag === 'button').map((n) => n.textContent), ['Clear filters']);
    const few = psRig({ level: 'settings' });
    await few.load();
    assert.equal(few.panel.el.plugins.filter.hidden, true, '8 or fewer rows need no filter bar');
    assert.equal(few.panel.el.plugins.host.attrs['data-filter'], 'off');
    assert.equal(few.panel.el.plugins.showing.textContent, '');
  });

  test('(+) a query is announced 400 ms after typing stops: "<k> of <n> plugins shown" or "No plugin matches"', async () => {
    const r = psRig({ level: 'settings', installed: MANY });
    await r.load({ states: {} });
    const type = (v) => { r.panel.el.plugins.search.value = v; r.panel.el.plugins.search.fire('input'); };
    type('p');
    type('p3');
    type('p3-kit');
    assert.deepEqual(r.announced, [], 'nothing is spoken while typing');
    const live = r.timers.filter((t) => !t.done);
    assert.equal(live.length, 1, 'earlier timers were cancelled');
    assert.equal(live[0].ms, 400);
    live[0].fn();
    assert.deepEqual(r.announced, ['1 of 10 plugins shown']);
    type('kit');
    r.timers.filter((t) => !t.done).at(-1).fn();
    type('zzz');
    r.timers.filter((t) => !t.done).at(-1).fn();
    assert.deepEqual(r.announced, ['1 of 10 plugins shown', '10 of 10 plugins shown', 'No plugin matches']);
  });

  test('(\u2212) a query with no match is named as text, never as markup', async () => {
    const r = psRig({ level: 'settings', installed: MANY });
    await r.load({ states: {} });
    const e = r.panel.el.plugins;
    e.search.value = '<img src=x onerror=alert(1)>';
    e.search.fire('input');
    assert.equal(e.list.all(withClass('muted'))[0].textContent, 'No plugin matches \u201c<img src=x onerror=alert(1)>\u201d.');
    assert.deepEqual(e.list.all((n) => n.tag === 'img'), []);
  });

  test('(\u2212) markup in a name or a description stays literal text', async () => {
    const odd = '<img src=x onerror=alert(1)>@demo-market';
    const r = psRig({ installed: [{ id: odd, version: '1.0.0', user: true, here: null, other: false }], skills: [{ name: '<b>x</b>', sources: ['user'], description: '<script>1</script>', userInvocable: true, modelInvocable: true }] });
    await r.load();
    const all = [...r.hosts.plugins.all(() => true), ...r.hosts.skills.all(() => true)];
    assert.equal(all.some((n) => ['img', 'script'].includes(n.tag) || (n.tag === 'b' && n.textContent === 'x')), false, 'no element is made from the text');
    assert.ok(r.hosts.plugins.textContent.includes('<img src=x onerror=alert(1)>'));
    assert.ok(r.hosts.skills.textContent.includes('<b>x</b>'));
  });
});

describe('the Configure modal (#dlg-ps-item)', () => {
  const infoUrl = (q) => `GET /api/app/plugins/info?${q}`;
  const at = (r) => r.body.all(() => true);

  test('(+) Configure opens the modal over the page (showModal, nothing else closed), puts the focus on its heading and asks for plugins/info', async () => {
    const r = psRig({ routes: { [infoUrl(`name=alpha-lint%40demo-market&project=${KEY}`)]: () => ({ status: 200, body: INFO }) } });
    await r.load();
    await r.configure(`ps-cfg:plugin:${A}`);
    assert.equal(r.dlg.open, true);
    assert.equal(r.nodes['#psi-h'].textContent, A);
    assert.equal(focused, r.nodes['#psi-h']);
    assert.deepEqual(r.calls.at(-1), { method: 'GET', url: `/api/app/plugins/info?name=alpha-lint%40demo-market&project=${KEY}`, json: undefined });
    assert.equal(r.body.attrs['aria-busy'], 'false');
  });

  test('(+) it shows the version and marketplace, the install chips, What it adds, the warning, the state and the read-only options with the secret count', async () => {
    const r = psRig({ routes: { [infoUrl(`name=alpha-lint%40demo-market&project=${KEY}`)]: () => ({ status: 200, body: INFO }) } });
    await r.load();
    await r.configure(`ps-cfg:plugin:${A}`);
    const head = r.body.all(withClass('ps-head'))[0];
    assert.deepEqual(head.all((n) => n.tag === 'p').map((n) => n.textContent), [`Version 1.2.0 ${DOT} from demo-market`]);
    assert.deepEqual(head.all(withClass('chip')).map(txt), ['Installed for you']);
    assert.deepEqual(r.body.kids.slice(1, 3).map((n) => [n.tag, n.textContent]), [['p', 'Lints things'], ['h3', 'What it adds']]);
    assert.deepEqual(pairs(r.kv(r.body)), [['Skills', '2'], ['Commands', '1'], ['Agents', '0'], ['Hooks', 'Yes'], ['MCP servers', 'No'], ['LSP servers', 'No']]);
    const warn = r.body.all(withClass('limit'))[0];
    assert.equal(txt(warn), 'Plugins run code on your computer (hooks, MCP servers).');
    assert.equal(warn.all((x) => x.tag === 'use')[0].attrs.href, '#i-warn');
    const set = r.body.all((n) => n.tag === 'fieldset')[0];
    assert.equal(set.all((n) => n.tag === 'legend')[0].textContent, 'In this project');
    assert.deepEqual(set.all((n) => n.tag === 'input').map((i) => [i.attrs.value, i.checked]), [['', false], ['on', false], ['off', true]]);
    const opts = r.body.all(withClass('ps-opts'))[0];
    assert.deepEqual(pairs(opts.all((n) => n.tag === 'dt' || n.tag === 'dd').map((n) => n.textContent)), [['level', `Level ${DOT} string ${DOT} default strict ${DOT} required`], ['depth', 'number']]);
    const secret = r.body.all(withClass('ps-secret'))[0];
    assert.equal(txt(secret), '2 secret options: set them in Claude Code with /plugin.');
    assert.equal(secret.all((x) => x.tag === 'use')[0].attrs.href, '#i-eye-off');
  });

  test('(\u2212) the options are read only and nothing more is asked: no text field, one request for the details', async () => {
    const r = psRig({ routes: { [infoUrl(`name=alpha-lint%40demo-market&project=${KEY}`)]: () => ({ status: 200, body: { ...INFO, sensitiveCount: 1 } }) } });
    await r.load();
    const before = r.calls.length;
    await r.configure(`ps-cfg:plugin:${A}`);
    assert.equal(r.calls.length, before + 1);
    assert.deepEqual(at(r).filter((n) => n.tag === 'input').map((i) => i.attrs.type), ['radio', 'radio', 'radio']);
    assert.equal(at(r).filter((n) => n.tag === 'textarea').length, 0);
    assert.equal(txt(r.body.all(withClass('ps-secret'))[0]), '1 secret option: set it in Claude Code with /plugin.');
  });

  test('(\u2212) the secret sentence never drops: a plugin with only secret options says it, and "No options." only when there are none at all', async () => {
    const url = infoUrl(`name=alpha-lint%40demo-market&project=${KEY}`);
    const r = psRig({ routes: { [url]: () => ({ status: 200, body: { ...INFO, options: [], sensitiveCount: 3 } }) } });
    await r.load();
    await r.configure(`ps-cfg:plugin:${A}`);
    assert.equal(txt(r.body.all(withClass('ps-secret'))[0]), '3 secret options: set them in Claude Code with /plugin.');
    assert.equal(txt(r.body).includes('No options.'), false);
    r.table[url] = () => ({ status: 200, body: { ...INFO, options: [], sensitiveCount: 0, manifest: false, components: { ...INFO.components, customPaths: true } } });
    await r.configure(`ps-cfg:plugin:${A}`);
    assert.ok(txt(r.body).includes('No options.'));
    assert.ok(txt(r.body).includes('It may add more than listed here.'));
    assert.ok(txt(r.body).includes('No manifest; counted from its folders.'));
  });

  test('(+) loading, a failed read with Retry, and a plugin that is not installed', async () => {
    const url = infoUrl(`name=alpha-lint%40demo-market&project=${KEY}`);
    let release;
    const r = psRig({ routes: { [url]: () => new Promise((res) => { release = res; }) } });
    await r.load();
    r.fk(`ps-cfg:plugin:${A}`).click();
    assert.equal(r.body.attrs['aria-busy'], 'true');
    assert.equal(txt(r.body), `Loading plugin details${ELL}`);
    release({ status: 500, body: { message: 'nope' } });
    await settle();
    assert.deepEqual(failOf(r.body), ["Could not read this plugin's details: nope", ['Retry']]);
    assert.equal(r.body.all((n) => n.attrs.role === 'alert').length, 1);
    r.table[url] = () => ({ status: 404, body: { error: 'not-installed', message: 'this plugin is not installed' } });
    r.body.byFk('psi-retry').click();
    await settle();
    assert.ok(txt(r.body).startsWith('Not installed. Its saved choice stays until you set it to Not set / Use Settings.'));
    assert.equal(r.body.all((n) => n.tag === 'fieldset').length, 1, 'its saved choice can still be changed');
  });

  test('(+) Configure on a skill nika no longer finds (404): "Not found." with the state group and no Retry; the sentence names the level\'s reset', async () => {
    const url = `GET /api/app/skills/info?name=tidy&project=${KEY}`;
    const r = psRig({ routes: { [url]: () => ({ status: 404, body: { error: 'not_found', message: 'nika cannot find this skill' } }) } });
    await r.load();
    await r.configure('ps-cfg:skill:tidy');
    const gone = r.body.all(withClass('ps-gone'));
    assert.deepEqual(gone.map(txt), ['Not found. Its saved choice stays until you set it to Use Settings.']);
    assert.equal(gone[0].all((x) => x.tag === 'use')[0].attrs.href, '#i-warn');
    assert.equal(r.body.all((n) => n.tag === 'fieldset').length, 1, 'its saved choice can still be changed');
    assert.equal(r.body.byFk('psi-retry'), null);
    assert.equal(r.body.all(withClass('alert')).length, 0, 'no load error');
    const s = psRig({ level: 'settings', routes: { 'GET /api/app/skills/info?name=notes': () => ({ status: 404, body: { error: 'not_found', message: 'nika cannot find this skill' } }) } });
    await s.load();
    await s.configure('ps-cfg:skill:notes');
    assert.deepEqual(s.body.all(withClass('ps-gone')).map(txt), ['Not found. Its saved choice stays until you set it to Not set.']);
    assert.equal(s.body.all((n) => n.tag === 'fieldset').length, 1);
  });

  test('(\u2212) any other failed skill read is the load error with Retry, not "Not found."', async () => {
    const r = psRig({ routes: { [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 500, body: { message: 'nope' } }) } });
    await r.load();
    await r.configure('ps-cfg:skill:tidy');
    assert.deepEqual(failOf(r.body), ["Could not read this skill's details: nope", ['Retry']]);
    assert.equal(r.body.all(withClass('ps-gone')).length, 0);
  });

  test('(\u2212) a state radio is named by its chip\'s words once: no sr-only copy of them in the label', async () => {
    const r = psRig({ routes: { [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: TIDY }) } });
    await r.load();
    await r.configure('ps-cfg:skill:tidy');
    const labels = r.body.all(withClass('ps-radio'));
    const eff = CONFIG.effective.skills.tidy;
    const want = stateItems('project', 'skill').map((it) => (it.value === null ? stateChip('project', 'skill', null, eff) : stateChip('project', 'skill', it.value)).srText);
    assert.equal(want[0], `Use Settings ${DOT} Not set`);
    assert.deepEqual(labels.map(txt), want);
    assert.deepEqual(labels.map((l) => l.all(withClass('sr-only')).map((n) => n.textContent)), [[` ${DOT} `], [], [], [], []], 'only the pair keeps its separator');
  });

  test('(\u2212) Save in the modal while a row pick of the same item is on the way says "Still saving\u2026" in the status line, not the could-not-reach error', async () => {
    let release;
    const r = psRig({ routes: { [infoUrl(`name=alpha-lint%40demo-market&project=${KEY}`)]: () => ({ status: 200, body: INFO }) } });
    await r.load();
    const put = r.table[`PUT ${ITEM_URL}`];
    r.table[`PUT ${ITEM_URL}`] = (json) => new Promise((res) => { release = () => res(put(json)); });
    r.items('plugin', A).find((b) => b.attrs['data-fk'].endsWith(':on')).click(); // the row pick is on the way
    await r.configure(`ps-cfg:plugin:${A}`);
    for (const i of r.body.all((n) => n.tag === 'input')) i.checked = i.attrs.value === 'off';
    r.body.byFk('psi-save').click();
    await settle();
    assert.equal(r.calls.filter((c) => c.method === 'PUT').length, 1, 'nothing more is sent');
    assert.equal(txt(r.body.all(withClass('ps-status'))[0]), `Still saving${ELL} Press Save again when it is done.`); // 0.6.0 (PS, P2AF): says what to do
    assert.equal(txt(r.body.all(withClass('ps-alert'))[0]), '');
    assert.equal(r.body.byFk('psi-save').disabled, false);
    release();
    await settle();
    assert.equal(r.fk(`ps-st:plugin:${A}`).attrs['aria-label'], `${A}: On, set for this project`);
  });

  // 0.6.0 (SF2): the Plugins dialog stays busy while a row pick saves, so an outside click cannot close it mid-save
  test('(+) a row pick holds the host dialog busy until it is answered', async () => {
    const host = { dataset: {} };
    let answer;
    const r = psRig({ busyHost: host });
    await r.load();
    const put = r.table[`PUT ${ITEM_URL}`];
    r.table[`PUT ${ITEM_URL}`] = (json) => new Promise((res) => { answer = () => res(put(json)); });
    await r.pick('plugin', A, 'on');
    assert.equal(host.dataset.busy, '1', 'busy while the pick is on the way');
    answer();
    await settle();
    assert.equal(host.dataset.busy, undefined, 'answered: not busy');
  });

  test('(−) a row pick ends busy with a 409 answer, with a lost connection, and two picks on the way keep busy until the second answers', async () => {
    const host = { dataset: {} };
    const answers = [];
    const r = psRig({ busyHost: host });
    await r.load();
    const put = r.table[`PUT ${ITEM_URL}`];
    r.table[`PUT ${ITEM_URL}`] = (json) => new Promise((res) => { answers.push(() => res(put(json))); });
    const conflict = { status: 409, body: { error: 'conflict', code: 'EHASH', message: 'the state changed; try again' } };
    // 409
    await r.pick('plugin', A, 'on');
    assert.equal(host.dataset.busy, '1');
    r.table[`PUT ${ITEM_URL}`] = () => Promise.resolve(conflict);
    answers.shift()?.();
    await settle();
    assert.equal(host.dataset.busy, undefined, 'a 409 answer: not busy');
    // lost connection
    r.table[`PUT ${ITEM_URL}`] = (json) => new Promise((res) => { answers.push(() => res('throw')); });
    await r.pick('plugin', A, 'on');
    assert.equal(host.dataset.busy, '1');
    answers.shift()();
    await settle();
    assert.equal(host.dataset.busy, undefined, 'a lost connection: not busy');
    // two picks of different items on the way
    r.table[`PUT ${ITEM_URL}`] = (json) => new Promise((res) => { answers.push(() => res(put(json))); });
    await r.pick('plugin', A, 'on');
    await r.pick('plugin', B, 'on');
    assert.equal(host.dataset.busy, '1');
    answers.shift()();
    await settle();
    assert.equal(host.dataset.busy, '1', 'the second pick is still on the way: busy stays');
    answers.shift()();
    await settle();
    assert.equal(host.dataset.busy, undefined, 'both answered: not busy');
  });

  test('(+) Save in the modal sends the picked state (Use Settings: null) and says "Saved."; the row is drawn again', async () => {
    const r = psRig({ routes: { [infoUrl(`name=alpha-lint%40demo-market&project=${KEY}`)]: () => ({ status: 200, body: INFO }) } });
    await r.load();
    await r.configure(`ps-cfg:plugin:${A}`);
    const radios = r.body.all((n) => n.tag === 'input');
    for (const i of radios) i.checked = i.attrs.value === 'on';
    r.body.byFk('psi-save').click();
    await settle();
    assert.deepEqual(r.calls.at(-1), { method: 'PUT', url: ITEM_URL, json: { kind: 'plugin', name: A, state: 'on' } });
    assert.equal(txt(r.body.all((n) => n.attrs.role === 'status').at(-1)), 'Saved.');
    assert.equal(r.dlg.attrs['data-busy'], undefined);
    assert.equal(r.fk(`ps-st:plugin:${A}`).attrs['aria-label'], `${A}: On, set for this project`);
    for (const i of radios) i.checked = i.attrs.value === '';
    r.body.byFk('psi-save').click();
    await settle();
    assert.deepEqual(r.calls.at(-1).json, { kind: 'plugin', name: A, state: null });
  });

  test('(+) closing the modal puts the focus back on the Configure button that opened it, the one drawn now', async () => {
    const r = psRig({ routes: { [infoUrl(`name=alpha-lint%40demo-market&project=${KEY}`)]: () => ({ status: 200, body: INFO }) } });
    await r.load();
    await r.configure(`ps-cfg:plugin:${A}`);
    await r.pick('plugin', B, 'off'); // the rows are drawn anew while the modal is open
    r.dlg.close();
    assert.equal(focused, r.fk(`ps-cfg:plugin:${A}`));
  });

  // 0.6.0 (PS, P2AF): the title is the folder (the key); the frontmatter name is the muted line under it, in #psi-d (index.html unchanged)
  test('(+) Configure on a skill with a menuName: the title is the folder, #psi-d says "Skill" and the muted line "In the / menu as /<menuName>"; info asks by the folder', async () => {
    const odd = { name: 'odd-folder', sources: ['project'], headers: [{ source: 'project', name: 'odd-folder', description: 'Odd', userInvocable: true, modelInvocable: true }], body: '---\nname: odd-name\ndescription: Odd\n---\n', editable: true };
    const r = psRig({
      skills: [{ name: 'odd-folder', menuName: 'odd-name', sources: ['project'], description: 'Odd', userInvocable: true, modelInvocable: true }, ...SKILLS],
      routes: { [`GET /api/app/skills/info?name=odd-folder&project=${KEY}`]: () => ({ status: 200, body: odd }), [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: TIDY }) },
    });
    await r.load();
    await r.configure('ps-cfg:skill:odd-folder');
    assert.equal(r.nodes['#psi-h'].textContent, 'odd-folder');
    const d = r.nodes['#psi-d'];
    assert.deepEqual(d.kids.map((k) => [k.tag, k.className, k.textContent]), [['span', '', 'Skill'], ['#text', '', ' '], ['span', 'muted ps-also', 'In the / menu as /odd-name']]);
    assert.equal(d.kids.map((k) => k.textContent).join(''), 'Skill In the / menu as /odd-name', 'the description is read apart (0.6.0, PS, P2AF)');
    assert.equal(r.calls.at(-1).url, `/api/app/skills/info?name=odd-folder&project=${KEY}`);
    assert.equal(r.body.byFk('psi-text').attrs['aria-label'], 'SKILL.md of odd-folder');
    r.dlg.close();
    await r.configure('ps-cfg:skill:tidy');
    assert.deepEqual([d.kids.length, d.textContent], [0, 'Skill'], 'without a menuName the line is gone');
  });

  test('(\u2212) Configure on a skill without a menuName: #psi-d is "Skill" alone, with no space node after it', async () => {
    const r = psRig({ routes: { [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: TIDY }) } });
    await r.load();
    await r.configure('ps-cfg:skill:tidy');
    const d = r.nodes['#psi-d'];
    assert.deepEqual([d.kids.length, d.textContent], [0, 'Skill']);
  });

  test('(+) a skill: the header fields per source, the state, and SKILL.md as the textarea value', async () => {
    const r = psRig({ routes: { [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: TIDY }) } });
    await r.load();
    await r.configure('ps-cfg:skill:tidy');
    assert.equal(r.nodes['#psi-h'].textContent, 'tidy');
    assert.deepEqual(r.body.all((n) => n.tag === 'h3').map((n) => n.textContent), ['Yours', 'This project', 'Edit SKILL.md']);
    assert.deepEqual(pairs(r.kv(r.body)), [['Description', 'Tidy up'], ['Argument hint', '[path]'], ['Shown in the / menu', 'Yes'], ['Claude may use it by itself', 'No']]);
    assert.deepEqual(r.body.all(withClass('chip')).map(txt), ['Yours', 'This project']);
    const set = r.body.all((n) => n.tag === 'fieldset')[0];
    assert.deepEqual(set.all((n) => n.tag === 'input').map((i) => [i.attrs.value, i.checked]), [['', false], ['on', false], ['name-only', true], ['user-invocable-only', false], ['off', false]]);
    const area = r.body.byFk('psi-text');
    assert.equal(area.tag, 'textarea');
    assert.equal(area.value, SKILL_TEXT);
    assert.equal(area.textContent, '', 'value only, never child text');
  });

  test('(+) Review changes sends the textarea value exactly (no trim, no clean), shows the diff and its path, then Save applies with the hash', async () => {
    const edited = `${SKILL_TEXT}  \n\u00e9 tab\there \n\n`;
    const r = psRig({
      routes: {
        [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: TIDY }),
        [`POST /api/app/projects/${KEY}/skills/preview`]: () => ({ status: 200, body: { files: [{ path: SKILL_PATH, action: 'update', diff: `--- a\n+++ b\n@@ -1,1 +1,1 @@\n-old\n+new\n` }], hash: HASH } }),
        [`POST /api/app/projects/${KEY}/skills/apply`]: () => ({ status: 200, body: { written: [SKILL_PATH] } }),
      },
    });
    await r.load();
    await r.configure('ps-cfg:skill:tidy');
    const area = r.body.byFk('psi-text');
    area.value = edited;
    area.fire('input');
    assert.equal(r.body.byFk('psi-skill-save').hidden, true, 'no Save before a review');
    r.body.byFk('psi-review').click();
    await settle();
    assert.deepEqual(r.calls.at(-1), { method: 'POST', url: `/api/app/projects/${KEY}/skills/preview`, json: { op: 'edit', name: 'tidy', text: edited } });
    assert.equal(r.body.all(withClass('diff')).length, 1);
    assert.deepEqual(r.body.all((n) => n.tag === 'code').map((n) => n.textContent), [SKILL_PATH]);
    assert.equal(r.body.byFk('psi-skill-save').hidden, false);
    r.body.byFk('psi-skill-save').click();
    await settle();
    assert.deepEqual(r.calls.at(-2), { method: 'POST', url: `/api/app/projects/${KEY}/skills/apply`, json: { op: 'edit', name: 'tidy', text: edited, hash: HASH } });
    assert.deepEqual(r.calls.at(-1), { method: 'GET', url: `/api/app/skills?project=${KEY}`, json: undefined }, '0.6.0 (PS, P2AU): then a fresh listing for the menu line');
    assert.ok(r.body.all((n) => n.attrs.role === 'status').some((n) => txt(n) === `Saved ${SKILL_PATH}.`));
  });

  // 0.6.0 (DLG): the dialog's dirty check for the outside click: SKILL.md in the editor differs from the text it was loaded with (or saved last)
  test('(+) skillDirty: an untouched editor is clean, a typed one is dirty, the text back as loaded is clean again, and after Review -> Save the saved text is the new baseline', async () => {
    const r = psRig({
      routes: {
        [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: TIDY }),
        [`POST /api/app/projects/${KEY}/skills/preview`]: () => ({ status: 200, body: { files: [{ path: SKILL_PATH, action: 'update', diff: '@@ -1 +1 @@\n-a\n+b\n' }], hash: HASH } }),
        [`POST /api/app/projects/${KEY}/skills/apply`]: () => ({ status: 200, body: { written: [SKILL_PATH] } }),
      },
    });
    await r.load();
    assert.equal(r.api.skillDirty(), false, 'nothing open: clean');
    await r.configure('ps-cfg:skill:tidy');
    const area = r.body.byFk('psi-text');
    assert.equal(r.api.skillDirty(), false, 'just opened: clean');
    area.value = `${SKILL_TEXT}more\n`;
    area.fire('input');
    assert.equal(r.api.skillDirty(), true, 'typed: dirty');
    area.value = SKILL_TEXT;
    area.fire('input');
    assert.equal(r.api.skillDirty(), false, 'typed back to the loaded text: clean');
    area.value = `${SKILL_TEXT}more\n`;
    area.fire('input');
    r.body.byFk('psi-review').click();
    await settle();
    assert.equal(r.api.skillDirty(), true, 'reviewed but not saved: still dirty');
    r.body.byFk('psi-skill-save').click();
    await settle();
    assert.equal(r.api.skillDirty(), false, 'saved: the saved text is the baseline');
    area.value += 'x';
    area.fire('input');
    assert.equal(r.api.skillDirty(), true, 'typing after a save is dirty again');
  });

  // 0.6.0 (MF1): a CRLF SKILL.md; a browser textarea returns LF, so the loaded text must be read back from the editor
  test('(+) skillDirty: a CRLF SKILL.md that nothing touched is clean; typing makes it dirty; typing it back is clean again', async () => {
    const CRLF_BODY = SKILL_TEXT.replace(/\n/g, '\r\n');
    const r = psRig({
      routes: {
        [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: { ...TIDY, body: CRLF_BODY } }),
      },
    });
    await r.load();
    await r.configure('ps-cfg:skill:tidy');
    const area = r.body.byFk('psi-text');
    assert.equal(r.api.skillDirty(), false, 'just opened, CRLF file: clean');
    area.value = `${SKILL_TEXT}more\n`;
    area.fire('input');
    assert.equal(r.api.skillDirty(), true, 'typed: dirty');
    area.value = SKILL_TEXT;
    area.fire('input');
    assert.equal(r.api.skillDirty(), false, 'typed back to the loaded text: clean');
  });

  test('(−) skillDirty: a failed save keeps the text dirty; a plugin dialog, a SKILL.md nika cannot edit and a closed dialog are never dirty', async () => {
    const r = psRig({
      routes: {
        [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: TIDY }),
        [`POST /api/app/projects/${KEY}/skills/preview`]: () => ({ status: 200, body: { files: [{ path: SKILL_PATH, action: 'update', diff: '@@ -1 +1 @@\n-a\n+b\n' }], hash: HASH } }),
        [`POST /api/app/projects/${KEY}/skills/apply`]: () => ({ status: 409, body: { error: 'conflict', code: 'EHASH', message: 'the skill changed since the preview; preview again' } }),
      },
    });
    await r.load();
    await r.configure('ps-cfg:skill:tidy');
    const area = r.body.byFk('psi-text');
    area.value = `${SKILL_TEXT}more\n`;
    area.fire('input');
    r.body.byFk('psi-review').click();
    await settle();
    r.body.byFk('psi-skill-save').click();
    await settle();
    assert.equal(r.api.skillDirty(), true, 'a refused save writes nothing: the text is still unsaved');
    r.dlg.fire('close');
    assert.equal(r.api.skillDirty(), false, 'closed: no editor any more');
    r.table[`GET /api/app/skills/info?name=tidy&project=${KEY}`] = () => ({ status: 200, body: { ...TIDY, editable: false, reason: 'ENOTREG' } });
    await r.configure('ps-cfg:skill:tidy');
    assert.equal(r.body.byFk('psi-text'), null, 'no textarea for a file nika cannot edit');
    assert.equal(r.api.skillDirty(), false, 'no editor: never dirty');
  });

  test('(\u2212) a text changed after the review needs a new review; a refused preview or apply says it with the save sentences', async () => {
    const r = psRig({
      routes: {
        [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: TIDY }),
        [`POST /api/app/projects/${KEY}/skills/preview`]: () => ({ status: 200, body: { files: [{ path: SKILL_PATH, action: 'update', diff: '@@ -1 +1 @@\n-a\n+b\n' }], hash: HASH } }),
        [`POST /api/app/projects/${KEY}/skills/apply`]: () => ({ status: 409, body: { error: 'conflict', code: 'EHASH', message: 'the skill changed since the preview; preview again' } }),
      },
    });
    await r.load();
    await r.configure('ps-cfg:skill:tidy');
    const area = r.body.byFk('psi-text');
    area.value = `${SKILL_TEXT}more\n`;
    r.body.byFk('psi-review').click();
    await settle();
    area.value += 'x';
    area.fire('input');
    assert.equal(r.body.byFk('psi-skill-save').hidden, true);
    assert.equal(r.body.all(withClass('diff')).length, 0);
    r.body.byFk('psi-review').click();
    await settle();
    r.body.byFk('psi-skill-save').click();
    await settle();
    const alerts = r.body.all((n) => n.attrs.role === 'alert').map(txt).filter(Boolean);
    assert.deepEqual(alerts, ['The file changed on disk. Nothing was written.']);
    r.table[`POST /api/app/projects/${KEY}/skills/preview`] = () => ({ status: 400, body: { error: 'invalid', code: 'EFRONT', message: 'SKILL.md must start with a closed --- header that has a description' } });
    r.body.byFk('psi-review').click();
    await settle();
    assert.ok(r.body.all((n) => n.attrs.role === 'alert').map(txt).includes('SKILL.md must start with a closed --- header that has a description'));
    assert.equal(r.body.byFk('psi-skill-save').hidden, true);
  });

  // 0.6.0 (PS, P2AU, LC-P2AF K3): a SKILL.md save that changes `name:` shows in the open dialog at once, and in the row behind it: the menu
  // line comes from a fresh listing of the skills (the server's menuName only), never from the text the user typed
  const oddDialog = ({ menu = () => 'odd-name', apply = () => {} } = {}) => {
    const oddText = '---\nname: odd-name\ndescription: Odd\n---\n';
    const oddPath = '.claude/skills/odd-folder/SKILL.md';
    const oddRow = () => ({ name: 'odd-folder', ...(menu() ? { menuName: menu() } : {}), sources: ['project'], description: 'Odd', userInvocable: true, modelInvocable: true });
    const odd = { name: 'odd-folder', sources: ['project'], headers: [{ source: 'project', name: 'odd-folder', description: 'Odd', userInvocable: true, modelInvocable: true }], body: oddText, editable: true };
    const r = psRig({
      routes: {
        [`GET /api/app/skills?project=${KEY}`]: () => ({ status: 200, body: { skills: [oddRow(), ...SKILLS] } }),
        [`GET /api/app/skills/info?name=odd-folder&project=${KEY}`]: () => ({ status: 200, body: odd }),
        [`GET /api/app/skills/info?name=tidy&project=${KEY}`]: () => ({ status: 200, body: TIDY }),
        [`POST /api/app/projects/${KEY}/skills/preview`]: () => ({ status: 200, body: { files: [{ path: oddPath, action: 'update', diff: '@@ -1 +1 @@\n-a\n+b\n' }], hash: HASH } }),
        [`POST /api/app/projects/${KEY}/skills/apply`]: () => { apply(); return { status: 200, body: { written: [oddPath] } }; },
      },
    });
    const saveText = async (text) => {
      const area = r.body.byFk('psi-text');
      area.value = text;
      area.fire('input');
      r.body.byFk('psi-review').click();
      await settle();
      r.body.byFk('psi-skill-save').click();
      await settle();
    };
    const line = () => r.nodes['#psi-d'].kids.map((k) => [k.tag, k.className, k.textContent]);
    return { r, oddRow, oddText, oddPath, saveText, line, listing: `GET /api/app/skills?project=${KEY}` };
  };
  const menuAs = (name) => [['span', '', 'Skill'], ['#text', '', ' '], ['span', 'muted ps-also', `In the / menu as /${name}`]];

  test('(+) after a save that changes name:, the open dialog says "In the / menu as /<new>" at once and so does the row behind it; with no menuName the line goes', async () => {
    let menu = 'odd-name';
    let next = 'odd-new';
    const o = oddDialog({ menu: () => menu, apply: () => { menu = next; } });
    const { r } = o;
    await r.load();
    await r.configure('ps-cfg:skill:odd-folder');
    assert.deepEqual(o.line(), menuAs('odd-name'));
    const renamed = o.oddText.replace('odd-name', 'odd-new');
    await o.saveText(renamed);
    assert.deepEqual(r.calls.at(-1), { method: 'GET', url: `/api/app/skills?project=${KEY}`, json: undefined }, 'a fresh listing after the save');
    assert.deepEqual(o.line(), menuAs('odd-new'));
    assert.deepEqual(r.row('skill:odd-folder').all(withClass('ps-mn')).map(txt), ['in the / menu as /odd-new'], 'the row behind the dialog too');
    assert.ok(r.body.all((n) => n.attrs.role === 'status').some((n) => txt(n) === `Saved ${o.oddPath}.`), 'the editor and its Saved line stay');
    assert.equal(r.body.byFk('psi-text').value, renamed);
    next = null; // name: is the folder again: the palette lists it by the folder, so no line
    await o.saveText('---\nname: odd-folder\ndescription: Odd\n---\n');
    assert.deepEqual([r.nodes['#psi-d'].kids.length, r.nodes['#psi-d'].textContent], [0, 'Skill']);
    assert.deepEqual(r.row('skill:odd-folder').all(withClass('ps-mn')), []);
    r.dlg.close();
    assert.equal(focused, r.fk('ps-cfg:skill:odd-folder'), 'Close gives the focus to the redrawn row\'s Configure');
  });

  test('(\u2212) a save that keeps name: leaves the line as it was; a listing that fails, or answers after the dialog moved to another skill, changes nothing', async () => {
    let menu = 'odd-name';
    const o = oddDialog({ menu: () => menu });
    const { r } = o;
    await r.load();
    await r.configure('ps-cfg:skill:odd-folder');
    await o.saveText(`${o.oddText}more\n`);
    assert.deepEqual(r.calls.at(-1), { method: 'GET', url: `/api/app/skills?project=${KEY}`, json: undefined }, 'the listing was asked');
    assert.deepEqual(o.line(), menuAs('odd-name'));
    r.table[o.listing] = () => ({ status: 500, body: { error: 'internal', message: 'down' } });
    menu = 'odd-new';
    await o.saveText(`${o.oddText}again\n`);
    assert.equal(r.calls.at(-1).url, `/api/app/skills?project=${KEY}`);
    assert.deepEqual(o.line(), menuAs('odd-name'), 'a failed listing leaves the line');
    assert.deepEqual(r.row('skill:odd-folder').all(withClass('ps-mn')).map(txt), ['in the / menu as /odd-name']);
    let release;
    const gate = new Promise((res) => { release = res; });
    r.table[o.listing] = () => gate.then(() => ({ status: 200, body: { skills: [o.oddRow(), ...SKILLS] } }));
    await o.saveText(`${o.oddText}late\n`);
    r.dlg.close();
    await r.configure('ps-cfg:skill:tidy');
    release();
    await settle();
    assert.deepEqual([r.nodes['#psi-h'].textContent, r.nodes['#psi-d'].kids.length, r.nodes['#psi-d'].textContent], ['tidy', 0, 'Skill'], 'the late answer never reaches the dialog of another skill');
  });

  test('(\u2212) a listing that answers after the panel loaded again never replaces the newer list, in the rows or in the open dialog', async () => {
    let menu = 'odd-name';
    const o = oddDialog({ menu: () => menu });
    const { r } = o;
    await r.load();
    await r.configure('ps-cfg:skill:odd-folder');
    let release;
    const gate = new Promise((res) => { release = res; });
    const late = { status: 200, body: { skills: [o.oddRow(), ...SKILLS].map((s) => (s.name === 'odd-folder' ? { ...s, menuName: 'odd-old' } : s)) } };
    r.table[o.listing] = () => gate.then(() => late);
    await o.saveText(`${o.oddText}late\n`);
    assert.deepEqual(r.calls.at(-1), { method: 'GET', url: `/api/app/skills?project=${KEY}`, json: undefined }, 'the listing after the save is on its way');
    menu = 'odd-new';
    r.table[o.listing] = () => ({ status: 200, body: { skills: [o.oddRow(), ...SKILLS] } });
    await r.load();
    assert.deepEqual(r.row('skill:odd-folder').all(withClass('ps-mn')).map(txt), ['in the / menu as /odd-new'], 'the panel loaded again');
    release();
    await settle();
    assert.deepEqual(r.row('skill:odd-folder').all(withClass('ps-mn')).map(txt), ['in the / menu as /odd-new'], 'the late answer leaves the newer rows');
    assert.notDeepEqual(o.line(), menuAs('odd-old'), 'and never reaches the open dialog');
  });

  test('(\u2212) a SKILL.md nika cannot edit shows the server\'s message alone, or without one the reason\'s sentence and "Edit it in your editor.", with no textarea', async () => {
    const url = `GET /api/app/skills/info?name=tidy&project=${KEY}`;
    const r = psRig({ routes: { [url]: () => ({ status: 200, body: { ...TIDY, body: undefined, editable: false, reason: 'ENAME', message: 'nika edits only skills whose folder name is plain letters, digits and dashes.' } }) } });
    await r.load();
    await r.configure('ps-cfg:skill:tidy');
    assert.equal(r.body.byFk('psi-text'), null);
    const gone = () => r.body.all(withClass('ps-gone')).map(txt);
    assert.deepEqual(gone(), ['nika edits only skills whose folder name is plain letters, digits and dashes.'], 'the message alone');
    r.table[url] = () => ({ status: 200, body: { ...TIDY, body: undefined, editable: false, reason: 'EENCODING' } });
    await r.configure('ps-cfg:skill:tidy');
    assert.deepEqual(gone(), ['Not valid UTF-8 text. Edit it in your editor.']);
  });

  test('(+) a plugin skill: its state group is shown but off, with "Follows its plugin." and no Save; Settings asks without a project', async () => {
    const r = psRig({ routes: { [`GET /api/app/skills/info?name=fmt&project=${KEY}&plugin=beta-fmt%40demo-market`]: () => ({ status: 200, body: { name: 'fmt', sources: [], plugin: B, headers: [{ source: 'plugin', name: 'fmt', description: 'from beta', userInvocable: true, modelInvocable: true }] } }) } });
    await r.load();
    r.fk(`ps-tog:${B}`).click(); // the plugin's group opens: its skill row and its Configure button show
    await r.configure(`ps-cfg:plugin-skill:${B}:fmt`);
    const set = r.body.all((n) => n.tag === 'fieldset')[0];
    assert.equal(set.disabled, true);
    assert.ok(txt(set).includes('Follows its plugin. Claude ignores visibility settings for plugin skills.'));
    assert.equal(set.all((n) => n.tag === 'input').every((i) => i.disabled && !i.checked), true);
    assert.equal(r.body.byFk('psi-save'), null);
    assert.equal(r.nodes['#psi-d'].textContent, `Skill from ${B}`);
    const s = psRig({ level: 'settings', routes: { 'GET /api/app/skills/info?name=notes': () => ({ status: 200, body: { name: 'notes', sources: ['user'], headers: [{ source: 'user', name: 'notes', description: '<b>Notes</b>', userInvocable: true, modelInvocable: false }] } }) } });
    await s.load();
    await s.configure('ps-cfg:skill:notes');
    assert.equal(s.body.all((n) => n.tag === 'legend')[0].textContent, 'Default for every project');
    assert.equal(s.body.all((n) => n.tag === 'b').length, 0, 'a description is text');
    assert.ok(txt(s.body).includes('<b>Notes</b>'));
  });
});

// ---- the project page: card and dialog -------------------------------------------------------------------------------------

/** project.js with fake nodes for the dialog's static markup and recorded requests; ps.js runs on the same fetch. */
function projectRig({ config = CONFIG, configStatus = 200, preview = null, installed = INSTALLED, gate = null } = {}) {
  const nodes = new Map();
  const kinds = { '#dlg-plugins': 'dialog', '#dlg-rules': 'dialog', '#dlg-setup': 'dialog', '#pl-h': 'h2' };
  let openMenu = null;
  const node = (sel) => {
    if (sel === '.menu:not([hidden])') return openMenu;
    if (!nodes.has(sel)) nodes.set(sel, new El(kinds[sel] ?? 'div'));
    return nodes.get(sel);
  };
  const calls = [];
  const renders = [];
  const opened = [];
  const closedMenus = [];
  const state = { settings: { perProject: {}, limits: { maxAgents: 3 }, permissionMode: 'default', panePlacement: 'beside' }, route: { name: 'project', key: KEY } };
  const location = { hashSets: [], set hash(v) { this.hashSets.push(v); }, get hash() { return ''; } };
  const answer = async (url, opts = {}) => {
    const method = opts.method ?? 'GET';
    calls.push({ method, url, json: opts.json === undefined ? undefined : plain(opts.json) });
    if (gate && method === 'GET') await gate; // a test holds the answers back
    if (method === 'GET' && url === CFG_URL) return configStatus === 200 ? { status: 200, body: config } : { status: configStatus, body: { message: 'nope' } };
    if (method === 'GET' && url === `/api/app/plugins/installed?project=${KEY}`) return { status: 200, body: { plugins: installed } };
    if (method === 'GET' && url === `/api/app/skills?project=${KEY}`) return { status: 200, body: { skills: SKILLS } };
    if (preview && method === 'POST' && url === '/api/app/rules/preview') return { status: 200, body: preview }; // only when a test passes one
    if (method === 'PUT' && url === ITEM_URL) return { status: 200, body: { plugins: { ...config.plugins, [opts.json.name]: opts.json.state }, skills: config.skills, effective: { ...config.effective, plugins: { ...config.effective.plugins, [opts.json.name]: { state: opts.json.state, from: 'project' } } } } };
    throw new Error(`unexpected request ${method} ${url}`);
  };
  const clock = timerBox();
  const ps = psModule({ appFetch: answer, $: node, setTimeout: clock.setTimeout, clearTimeout: clock.clearTimeout });
  const ctx = {
    h, icon, $: node, state, hooks: {}, location,
    appFetch: answer,
    toast: () => {}, announce: () => {},
    errText: (r) => r?.body?.message ?? `The server answered ${r?.status}.`,
    setBusy: () => {},
    openDialog: (dlg, o) => { opened.push(dlg); for (const d of [node('#dlg-plugins'), node('#dlg-rules')]) if (d !== dlg && d !== o?.keep && d.open) d.close(); dlg.open = true; o?.focus?.focus(); },
    closeMenu: (m) => { closedMenus.push(m); openMenu = null; },
    render: (force) => renders.push(force), swap: (host, list) => host.replaceChildren(...list.flat().filter(Boolean)),
    setTimeout: clock.setTimeout, clearTimeout: clock.clearTimeout, // a swallow lasts until the test runs its timer
    menuEl, sortIds, countText, filterNote, spawnLimits, effectiveAgents, settingModeEl, MODE_META, summaryText,
    createPanel: ps.createPanel, loadPanel: ps.loadPanel, dropPanel: ps.dropPanel,
    ROLES, ROLE_LABEL, modelLabel, fillRoleOverride, effectiveRoleModels,
    rulesEl: () => new El('span'), diffEl,
  };
  const api = runModule('project.js', ctx, '({ setupCards, openPS, wirePS, loadPsSummary })');
  return {
    api, ctx, node, calls, renders, opened, state, location, closedMenus, timers: clock.timers,
    dlg: node('#dlg-plugins'),
    setMenu: (m) => { openMenu = m; },
    card: () => api.setupCards(PROJECT, { project: PROJECT, agents: [] })[1],
  };
}

describe('Project setup card', () => {
  test('(+) after the project\'s config loads, two summary lines: "Plugins" and "Skills" with what is set and what comes from Settings', async () => {
    const r = projectRig();
    await r.api.loadPsSummary(KEY);
    assert.deepEqual(r.calls, [{ method: 'GET', url: CFG_URL, json: undefined }]);
    const card = r.card();
    assert.deepEqual(card.all((n) => n.tag === 'h2').map((n) => n.textContent), ['Project setup']);
    assert.deepEqual(card.all((n) => n.tag === 'h3').map((n) => n.textContent), ['Plugins and skills', 'Models']);
    const dl = card.byFk('setup-ps');
    assert.deepEqual(pairs(dl.all((n) => n.tag === 'dt' || n.tag === 'dd').map((n) => n.textContent)), [['Plugins', `2 on ${DOT} 1 off (1 from Settings)`], ['Skills', '2 set (1 from Settings)']]);
    assert.ok(withClass('kv')(dl));
    assert.ok(card.all((n) => n.tag === 'p' && n.textContent === 'Written into .claude/settings.local.json when you apply rules.').length === 1);
  });

  test('(+) 0.6.0 (PSUX): the card\'s "Settings" link opens Settings at its Plugins page, as a plain link (NAV hands off, so Back returns here)', () => {
    const r = projectRig();
    const links = r.card().all((n) => n.tag === 'a');
    assert.deepEqual(links.map((a) => [a.attrs.href, a.textContent]), [['#settings/plugins', 'Settings']]);
    assert.deepEqual(Object.keys(links[0].listeners), [], 'no click handler of its own');
  });

  test('(\u2212) 0.6.0 (PSUX): no link on the card goes to bare #settings (that is Appearance)', () => {
    const r = projectRig();
    assert.equal(r.card().all((n) => n.tag === 'a' && n.attrs.href === '#settings').length, 0);
  });

  test('(\u2212) before the config loads, or when it fails, the card says "Not loaded yet." and no number; nothing set says "none set"', async () => {
    const r = projectRig({ configStatus: 500 });
    assert.equal(r.card().byFk('setup-ps'), null);
    assert.ok(r.card().all((n) => n.tag === 'p' && n.textContent === 'Not loaded yet.').length >= 1);
    await r.api.loadPsSummary(KEY);
    assert.equal(r.card().byFk('setup-ps'), null);
    const none = projectRig({ config: { plugins: {}, skills: {}, effective: { plugins: {}, skills: {} } } });
    await none.api.loadPsSummary(KEY);
    assert.deepEqual(pairs(none.card().byFk('setup-ps').all((n) => n.tag === 'dt' || n.tag === 'dd').map((n) => n.textContent)), [['Plugins', 'none set'], ['Skills', 'none set']]);
  });

  test('(+) "Plugins and skills\u2026" is a button with aria-haspopup="dialog" that opens the dialog over the drawer and loads both sections', async () => {
    const r = projectRig();
    r.api.wirePS();
    const button = r.card().byFk('ps-open');
    assert.equal(button.tag, 'button');
    assert.equal(button.attrs.type, 'button');
    assert.equal(button.attrs['aria-haspopup'], 'dialog');
    assert.equal(button.textContent, `Plugins and skills${ELL}`);
    button.click();
    await settle();
    assert.equal(r.dlg.open, true);
    assert.deepEqual(r.opened, [r.dlg]);
    assert.equal(r.node('#pl-h').textContent, 'Plugins and skills for demo-api');
    assert.deepEqual(r.calls.map((c) => `${c.method} ${c.url}`), [`GET /api/app/plugins/installed?project=${KEY}`, `GET /api/app/skills?project=${KEY}`, `GET ${CFG_URL}`]);
    assert.equal(keyRows(r.node('#pl-plugins')).length, 4);
    assert.equal(keyRows(r.node('#pl-skills')).length, 2, 'the plugin skill sits in a group, closed');
    assert.deepEqual(r.location.hashSets, []);
    assert.ok(r.renders.includes(true), 'the card under the dialog learns the loaded config');
  });

  test('(+) a pick redraws the card with the answer\'s effective states; Apply rules\u2026 closes the dialog first, then opens the rules dialog', async () => {
    const r = projectRig();
    r.api.wirePS();
    r.card().byFk('ps-open').click();
    await settle();
    r.renders.length = 0;
    r.node('#pl-plugins').byFk(`ps-pick:plugin:${B}:off`).click();
    await settle();
    assert.deepEqual(r.calls.at(-1), { method: 'PUT', url: ITEM_URL, json: { kind: 'plugin', name: B, state: 'off' } });
    assert.deepEqual(r.renders, [true]);
    assert.equal(r.card().byFk('setup-ps').all((n) => n.tag === 'dd')[0].textContent, `1 on ${DOT} 2 off`);
    r.node('#pl-plugins').byFk('ps-apply:plugins').click();
    await settle();
    assert.equal(r.dlg.open, false);
    assert.equal(r.opened.at(-1), r.node('#dlg-rules'));
    assert.ok(r.calls.some((c) => c.method === 'POST' && c.url === '/api/app/rules/preview'));
  });

  test('(+) the rules preview opened by Apply rules\u2026 says only enabledPlugins and skillOverrides change in settings.local.json (design 4.7)', async () => {
    const file = { path: '.claude/settings.local.json', action: 'update', diff: '--- a/x\n+++ b/x\n@@ -1 +1 @@\n-{}\n+{"skillOverrides":{}}\n', keysPreserved: true, keptKeys: 2 };
    const r = projectRig({ preview: { hash: 'a'.repeat(64), files: [file], warnings: [], backupDir: '/state/backups/acme-api/20261129T000000Z' } });
    r.api.wirePS();
    r.card().byFk('ps-open').click();
    await settle();
    r.node('#pl-plugins').byFk(`ps-pick:plugin:${B}:off`).click();
    await settle();
    r.node('#pl-plugins').byFk('ps-apply:plugins').click();
    await settle();
    const notes = r.node('#ru-main').all(withClass('help')).map((n) => n.textContent);
    assert.ok(notes.includes('\u00b7 only enabledPlugins and skillOverrides change; 2 other keys kept (values not shown)'), JSON.stringify(notes));
    assert.equal(notes.filter((t) => /only enabledPlugins changes/.test(t)).length, 0, 'the old wording is gone');
  });

  test('(+) Esc in the dialog with a row menu open closes only the menu; with none open it is left to the dialog', () => {
    const r = projectRig();
    r.api.wirePS();
    r.dlg.open = true;
    const menu = new El('ul');
    r.setMenu(menu);
    const down = r.dlg.fire('keydown', { key: 'Escape' });
    assert.equal(down.defaultPrevented, true);
    assert.deepEqual(r.closedMenus, [menu]);
    assert.equal(r.dlg.fire('cancel').defaultPrevented, true, 'the cancel of the same Esc is swallowed');
    const again = r.dlg.fire('keydown', { key: 'Escape' });
    assert.equal(again.defaultPrevented, false);
  });

  /** Opens the project dialog on ten installed plugins (the filter shows) and gives its filter and the plugin rows. */
  const openMany = async () => {
    const r = projectRig({ installed: MANY });
    r.api.wirePS();
    r.card().byFk('ps-open').click();
    await settle();
    const host = r.node('#pl-plugins');
    return { r, f: host.byFk('ps-filter:plugins'), rows: () => keyRows(host).length };
  };

  test('(+) Esc in the filter with text clears it, brings every row back and keeps the dialog open: the key is taken and a cancel for the same Esc is swallowed', async () => {
    const { r, f, rows } = await openMany();
    const all = rows();
    assert.ok(all > 8, 'the filter shows');
    f.value = 'p3';
    f.fire('input');
    assert.equal(rows(), 1);
    const esc = f.fire('keydown', { key: 'Escape' });
    assert.equal(esc.defaultPrevented, true);
    assert.equal(esc.stopped, true);
    assert.equal(f.value, '');
    assert.equal(rows(), all, 'all rows are back');
    assert.equal(r.dlg.fire('cancel').defaultPrevented, true, 'a web view that still sends cancel for that Esc does not close the dialog');
    assert.equal(r.dlg.open, true);
  });

  test('(\u2212) Esc in an empty filter is left to the dialog; the swallow of a late cancel ends with its event; other keys are not taken', async () => {
    const { r, f } = await openMany();
    const empty = f.fire('keydown', { key: 'Escape' });
    assert.equal(empty.defaultPrevented, false);
    assert.equal(empty.stopped, undefined);
    assert.equal(r.dlg.fire('cancel').defaultPrevented, false, 'the dialog closes');
    f.value = 'p3';
    f.fire('input');
    f.fire('keydown', { key: 'Escape' });
    assert.equal(r.dlg.fire('cancel').defaultPrevented, true, 'the late cancel of that Esc is swallowed');
    for (const t of r.timers.filter((x) => !x.done && x.ms === 0)) t.fn();
    assert.equal(r.dlg.fire('cancel').defaultPrevented, false, 'the next Esc closes the dialog');
    assert.equal(f.fire('keydown', { key: 'a' }).defaultPrevented, false);
  });

  test('(+) a late answer after the dialog closed changes nothing: no rows, no card redraw, no summary; opening again starts clean', async () => {
    let release;
    const r = projectRig({ gate: new Promise((res) => { release = res; }) });
    r.api.wirePS();
    r.card().byFk('ps-open').click();
    await settle();
    r.dlg.close();
    release();
    await settle();
    assert.equal(keyRows(r.node('#pl-plugins')).length + keyRows(r.node('#pl-skills')).length, 0, 'nothing is drawn for a closed dialog');
    assert.deepEqual(r.renders, []);
    assert.equal(r.card().byFk('setup-ps'), null, 'the card did not learn the late config');
    r.card().byFk('ps-open').click();
    await settle();
    assert.equal(r.node('#pl-plugins').byFk('ps-filter:plugins').value, '', 'the filter starts empty');
    assert.equal(keyRows(r.node('#pl-plugins')).length, 4);
  });
});

// ---- the list table (0.6.0 (PSUX), 2a): sort, filter, pages, groups, stale rows, Configure, tabs ----------------------------------

const plug = (i, market = 'demo-market') => ({ id: `p${String(i).padStart(2, '0')}-kit@${market}`, version: '1.0.0', user: true, here: null, other: false });
const PLUGINS12 = Array.from({ length: 12 }, (_, i) => plug(i));
const PLUGINS25 = Array.from({ length: 25 }, (_, i) => plug(i));
const PLUGINS60 = Array.from({ length: 60 }, (_, i) => plug(i));
const pluginKey = (i) => `plugin:${plug(i).id}`;
/** A skills listing: `own` skills of the user, and `groups` plugins with `per` skills each (the plugin ids g00-kit@demo-market ...). */
const skillList = (own, groups, per = 3) => [
  ...Array.from({ length: own }, (_, i) => ({ name: `own${String(i).padStart(2, '0')}`, sources: ['user'], description: `Own ${i}`, userInvocable: true, modelInvocable: true })),
  ...Array.from({ length: groups }, (_, g) => Array.from({ length: per }, (_, j) => ({ name: `s${j}`, sources: [], plugin: `g${String(g).padStart(2, '0')}-kit@demo-market`, description: `Group ${g}`, userInvocable: true, modelInvocable: true }))).flat(),
];
const keysOf = (r, sec) => r.rows(sec).map((n) => n.attrs['data-key']);
const rangeOf = (r, sec) => r.panel.el[sec].range.kids[0].textContent;
const currentPages = (r, sec) => r.panel.el[sec].pgs.all((n) => n.attrs['aria-current'] === 'page').map((n) => n.textContent);
const goTo = (r, sec, n) => r.fk(`ps-pg:${sec}:${n}`).click();
const typeIn = (e, text) => { e.search.value = text; e.search.fire('input'); };
const sortedTh = (r, sec) => r.hosts[sec].all((n) => n.tag === 'th' && n.attrs['aria-sort'] !== undefined);
/** A Settings-level panel on `installed` plugins and `skills`; `states` is the saved plugin map, `skillStates` the saved skill map. */
const listRig = async (installed, skills = SKILLS, states = {}, skillStates = {}) => {
  const r = psRig({ level: 'settings', installed, skills });
  r.states.plugins = { ...states };
  r.states.skills = { ...skillStates };
  await r.load({ states: { plugins: r.states.plugins, skills: r.states.skills } });
  return r;
};

describe('the list table: pages (2.12)', () => {
  test('(+) a page holds 10 rows of the whole list; the bar says the range and marks exactly one page with aria-current', async () => {
    const r = await listRig(PLUGINS25);
    assert.deepEqual(keysOf(r, 'plugins'), Array.from({ length: 10 }, (_, i) => pluginKey(i)));
    assert.equal(rangeOf(r, 'plugins'), '1\u201310 of 25');
    assert.deepEqual(currentPages(r, 'plugins'), ['1']);
    goTo(r, 'plugins', 3);
    assert.deepEqual(keysOf(r, 'plugins'), Array.from({ length: 5 }, (_, i) => pluginKey(20 + i)));
    assert.equal(rangeOf(r, 'plugins'), '21\u201325 of 25');
    assert.deepEqual(currentPages(r, 'plugins'), ['3'], 'one button only, and it is the page shown');
    assert.equal(r.panel.el.plugins.pages.hidden, false);
    assert.equal(r.panel.el.plugins.pages.attrs['aria-label'], 'Plugin list pages');
  });

  test('(\u2212) no pages bar for 10 entries or fewer, and none while the list is empty', async () => {
    const ten = await listRig(PLUGINS12.slice(0, 10));
    assert.equal(ten.panel.el.plugins.pages.hidden, true);
    assert.equal(ten.rows('plugins').length, 10);
    const none = await listRig([], []);
    assert.equal(none.panel.el.plugins.pages.hidden, true);
  });

  // 0.6.0 (PSUX-2a fix1, SF3): pins design 2.12 "When the bar shows"; ps.js drawPages sets pages.hidden from the whole list's total
  test('(+) the pages bar follows the whole list: 25 plugins, filter down to 3: the bar stays, reads 1-3 of 3, Previous and Next are aria-disabled', async () => {
    const list = Array.from({ length: 25 }, (_, i) => plug(i, i < 3 ? 'rare-market' : 'demo-market'));
    const r = await listRig(list);
    const e = r.panel.el.plugins;
    e.selSource.value = 'market:rare-market';
    e.selSource.fire('change');
    assert.equal(keysOf(r, 'plugins').length, 3);
    assert.equal(e.pages.hidden, false, 'the bar stays');
    assert.equal(rangeOf(r, 'plugins'), '1\u20133 of 3');
    assert.equal(r.fk('ps-prev:plugins').attrs['aria-disabled'], 'true');
    assert.equal(r.fk('ps-next:plugins').attrs['aria-disabled'], 'true');
  });

  test('(+) a filter runs on the whole list, not on the page: from page 3 a query for a row of page 1 finds it', async () => {
    const r = await listRig(PLUGINS25);
    goTo(r, 'plugins', 3);
    assert.ok(!keysOf(r, 'plugins').includes(pluginKey(1)));
    typeIn(r.panel.el.plugins, 'p01');
    assert.deepEqual(keysOf(r, 'plugins'), [pluginKey(1)], 'found, though it was on another page');
    assert.equal(r.panel.el.plugins.showing.textContent, 'Showing 1 of 25');
  });

  test('(+) a filter change returns to page 1, and so do Clear, a sort and Update list; a page or size change does not clear the filter', async () => {
    const r = await listRig(PLUGINS25, SKILLS, { [plug(3).id]: 'on' });
    const e = r.panel.el.plugins;
    goTo(r, 'plugins', 2);
    typeIn(e, 'kit');
    assert.deepEqual(currentPages(r, 'plugins'), ['1'], 'a text filter');
    goTo(r, 'plugins', 2);
    e.selSource.value = 'market:demo-market';
    e.selSource.fire('change');
    assert.deepEqual(currentPages(r, 'plugins'), ['1'], 'a Marketplace filter');
    goTo(r, 'plugins', 2);
    r.fk('ps-clear:plugins').click();
    assert.deepEqual(currentPages(r, 'plugins'), ['1'], 'Clear');
    assert.equal(e.search.value, '');
    goTo(r, 'plugins', 2);
    r.fk('ps-sort:plugins:name').click();
    assert.deepEqual(currentPages(r, 'plugins'), ['1'], 'a sort');
    typeIn(e, 'p');
    goTo(r, 'plugins', 2);
    assert.equal(e.search.value, 'p', 'a page change keeps the filter');
    assert.deepEqual(currentPages(r, 'plugins'), ['2']);
    e.per.value = '25';
    e.per.fire('change');
    assert.equal(e.search.value, 'p', 'a size change keeps the filter');
    assert.equal(e.showing.textContent, 'Showing 25 of 25');
    assert.equal(e.sortText.textContent, 'Sort: Plugin, Z to A', 'and the sort (the click on Plugin above reversed it)');
  });

  test('(+) Per page keeps the first entry on screen: from page 4 of 10 (entry 31), 25 per page shows page 2 and that entry', async () => {
    const r = await listRig(PLUGINS60);
    goTo(r, 'plugins', 4);
    assert.equal(keysOf(r, 'plugins')[0], pluginKey(30));
    const e = r.panel.el.plugins;
    e.per.value = '25';
    e.per.fire('change');
    assert.deepEqual(currentPages(r, 'plugins'), ['2'], 'not page 1');
    assert.equal(rangeOf(r, 'plugins'), '26\u201350 of 60');
    assert.ok(keysOf(r, 'plugins').includes(pluginKey(30)), 'the entry that was first is still on the page');
    assert.equal(keysOf(r, 'plugins').length, 25);
    assert.equal(e.per.value, '25');
  });

  test('(\u2212) Previous is aria-disabled on page 1 and Next on the last page, and pressing either does nothing', async () => {
    const r = await listRig(PLUGINS25);
    const prev = () => r.fk('ps-prev:plugins');
    const next = () => r.fk('ps-next:plugins');
    assert.equal(prev().attrs['aria-disabled'], 'true');
    assert.equal(next().attrs['aria-disabled'], undefined);
    prev().click();
    assert.deepEqual(currentPages(r, 'plugins'), ['1']);
    next().click();
    assert.deepEqual(currentPages(r, 'plugins'), ['2']);
    assert.equal(prev().attrs['aria-disabled'], undefined);
    next().click();
    assert.deepEqual(currentPages(r, 'plugins'), ['3']);
    assert.equal(next().attrs['aria-disabled'], 'true');
    const before = keysOf(r, 'plugins');
    next().click();
    assert.deepEqual(currentPages(r, 'plugins'), ['3']);
    assert.deepEqual(keysOf(r, 'plugins'), before);
    assert.equal(next().attrs.disabled, undefined, 'aria-disabled, not disabled: the button keeps its place in the tab order');
  });

  test('(+) Previous and Next have a title and a name; the page buttons are named "Page <n>"; the live region says the page', async () => {
    const r = await listRig(PLUGINS25);
    assert.deepEqual(['ps-prev:plugins', 'ps-next:plugins'].map((k) => [r.fk(k).attrs['aria-label'], r.fk(k).attrs.title]), [['Previous page', 'Previous page'], ['Next page', 'Next page']]);
    assert.equal(r.fk('ps-pg:plugins:2').attrs['aria-label'], 'Page 2');
    goTo(r, 'plugins', 2);
    assert.match(r.panel.el.plugins.live.textContent, /^Page 2 of 3/);
  });

  test('(+) both lists are paged on their own, and a redraw gives the focus back to the page button that had it', async () => {
    const r = await listRig(PLUGINS25, skillList(14, 0));
    goTo(r, 'skills', 2);
    assert.deepEqual([currentPages(r, 'plugins'), currentPages(r, 'skills')], [['1'], ['2']]);
    assert.deepEqual(keysOf(r, 'skills'), ['skill:own10', 'skill:own11', 'skill:own12', 'skill:own13']);
    r.fk('ps-pg:plugins:2').focus();
    goTo(r, 'plugins', 2);
    assert.equal(focused, r.fk('ps-pg:plugins:2'), 'the page button is a new one, and has the focus');
    assert.deepEqual(currentPages(r, 'skills'), ['2'], 'the other list did not move');
  });

  test('(+) a plugin\'s skill group is one entry, never split: 4 own rows and 8 groups of 3 skills are 12 entries, 10 on page 1 and 2 on page 2', async () => {
    const r = await listRig([], skillList(4, 8));
    for (const g of r.hosts.skills.all(withClass('ps-tog'))) g.click(); // open every group on this page
    const onPage = () => r.hosts.skills.all((n) => n.className === 'ps-plgrp');
    assert.equal(r.rows('skills').length, 4 + 6 * 3, '4 own rows and 6 groups of 3 skills');
    assert.deepEqual(onPage().map((g) => g.attrs['data-plugin']), Array.from({ length: 6 }, (_, i) => `g0${i}-kit@demo-market`));
    for (const g of onPage()) assert.equal(keyRows(g).length, 3, `${g.attrs['data-plugin']} keeps all its skills`);
    assert.equal(rangeOf(r, 'skills'), '1\u201310 of 12');
    goTo(r, 'skills', 2);
    for (const g of r.hosts.skills.all(withClass('ps-tog'))) g.click();
    assert.deepEqual(onPage().map((g) => g.attrs['data-plugin']), ['g06-kit@demo-market', 'g07-kit@demo-market']);
    for (const g of onPage()) assert.equal(keyRows(g).length, 3);
    assert.equal(r.rows('skills').length, 6);
  });
});

describe('the list table: sort (2.4)', () => {
  const headers = (r, sec) => r.hosts[sec].all((n) => n.tag === 'th' && n.attrs.scope === 'col');

  test('(+) the header buttons are Plugin, Marketplace, State and Skill, Source, State; there is no Description button; Configure has no sort', async () => {
    const r = await listRig(PLUGINS12);
    assert.deepEqual(r.hosts.plugins.all(withClass('ps-sort')).map((b) => txt(b.kids[0])), ['Plugin', 'Marketplace', 'State']);
    const s = await listRig(PLUGINS12, skillList(3, 1));
    assert.deepEqual(s.hosts.skills.all(withClass('ps-sort')).map((b) => txt(b.kids[0])), ['Skill', 'Source', 'State']);
    for (const x of [r, s]) assert.equal(x.hosts.plugins.all((n) => n.tag === 'button' && /Description/.test(n.textContent)).length, 0);
    assert.deepEqual(headers(r, 'plugins').map((th) => th.className), ['col-name', 'col-mkt', 'col-state', 'col-act']);
    assert.equal(headers(r, 'plugins').at(-1).all((n) => n.tag === 'button').length, 0, 'the Configure header is no button');
    assert.equal(txt(headers(r, 'plugins').at(-1)), 'Configure', 'but it has a name for a screen reader');
  });

  test('(+) the first click on a column sorts it A to Z, the next reverses it, another column starts at A to Z; the row order follows', async () => {
    const r = await listRig([plug(0, 'zeta-market'), plug(1, 'alpha-market'), plug(2, 'mid-market')]);
    const names = () => keysOf(r, 'plugins').map((k) => k.slice('plugin:'.length, 'plugin:'.length + 3));
    assert.deepEqual(names(), ['p00', 'p01', 'p02'], 'Plugin A to Z at the start');
    r.fk('ps-sort:plugins:name').click();
    assert.deepEqual(names(), ['p02', 'p01', 'p00'], 'the same column again: Z to A');
    assert.equal(sortedTh(r, 'plugins')[0].attrs['aria-sort'], 'descending');
    r.fk('ps-sort:plugins:name').click();
    assert.deepEqual(names(), ['p00', 'p01', 'p02']);
    assert.equal(sortedTh(r, 'plugins')[0].attrs['aria-sort'], 'ascending');
    r.fk('ps-sort:plugins:market').click();
    assert.deepEqual(names(), ['p01', 'p02', 'p00'], 'Marketplace A to Z: alpha, mid, zeta');
    assert.equal(sortedTh(r, 'plugins')[0].attrs['aria-sort'], 'ascending');
    r.fk('ps-sort:plugins:market').click();
    assert.deepEqual(names(), ['p00', 'p02', 'p01'], 'and Z to A');
  });

  test('(\u2212) aria-sort sits on the sorted header only, and the caption follows the sort', async () => {
    const r = await listRig(PLUGINS12);
    const caption = () => r.hosts.plugins.all((n) => n.tag === 'caption')[0].textContent;
    assert.equal(sortedTh(r, 'plugins').length, 1);
    assert.equal(sortedTh(r, 'plugins')[0].className, 'col-name');
    assert.equal(caption(), 'Plugins, sorted by Plugin, A to Z.');
    r.fk('ps-sort:plugins:state').click();
    assert.deepEqual(sortedTh(r, 'plugins').map((th) => th.className), ['col-state'], 'the old header lost it');
    assert.equal(caption(), 'Plugins, sorted by State, On first.');
    assert.equal(r.hosts.plugins.all((n) => n.tag === 'th' && n.attrs['aria-sort'] === 'none').length, 0, 'no aria-sort="none" either');
    assert.match(r.panel.el.plugins.live.textContent, /^Sorted by State, On first\./);
  });

  test('(+) a filter keeps the sort, and the counts and the summary line are the same before and after a sort', async () => {
    const r = await listRig(PLUGINS25, SKILLS, { [plug(2).id]: 'on', [plug(7).id]: 'off' });
    const e = r.panel.el.plugins;
    const counts = () => [e.sum.textContent, e.selState.kids.map((n) => n.textContent).join('|'), e.selSource.kids.map((n) => n.textContent).join('|')];
    const before = counts();
    r.fk('ps-sort:plugins:state').click();
    assert.deepEqual(counts(), before, 'a sort changes no count');
    typeIn(e, 'p1');
    assert.equal(sortedTh(r, 'plugins')[0].className, 'col-state', 'a filter change leaves the sort alone');
    assert.equal(e.sortText.textContent, 'Sort: State, On first');
    assert.equal(e.sum.textContent, before[0], 'the summary counts the whole list, not the filter');
  });

  // 0.6.0 (PSUX-2a fix1, SF3): pins a rule the code already keeps; ps.js setSort (its reset and sort lines) must not clear the filters
  test('(+) a sort keeps the filters: the query, the Source, the counts and the visible rows are the same after a sort', async () => {
    const r = await listRig(PLUGINS25, SKILLS, { [plug(2).id]: 'on', [plug(7).id]: 'off' });
    const e = r.panel.el.plugins;
    typeIn(e, 'p1');
    e.selSource.value = 'market:demo-market';
    e.selSource.fire('change');
    e.selState.value = 'unset';
    e.selState.fire('change');
    const seen = () => ({ query: e.search.value, source: e.selSource.value, state: e.selState.value, sum: e.sum.textContent, showing: e.showing.textContent, rows: keysOf(r, 'plugins').sort() });
    const before = seen();
    assert.ok(before.rows.length >= 2, 'the filters leave at least 2 rows to sort');
    r.fk('ps-sort:plugins:state').click();
    assert.equal(sortedTh(r, 'plugins')[0].className, 'col-state', 'the sort did change');
    assert.deepEqual(seen(), before, 'the filters, the counts and the rows are kept');
  });

  test('(+) plugin skills stay after the other rows in every sort, and the groups sort among themselves: by plugin A to Z, then Z to A', async () => {
    const r = await listRig([], [...skillList(2, 0), ...skillList(0, 3)]);
    const bodies = () => r.hosts.skills.all((n) => n.tag === 'tbody').map((n) => n.className + (n.attrs['data-plugin'] ? `:${n.attrs['data-plugin'].slice(0, 3)}` : ''));
    assert.deepEqual(bodies(), ['ps-main', 'ps-sep', 'ps-plgrp:g00', 'ps-plgrp:g01', 'ps-plgrp:g02']);
    r.fk('ps-sort:skills:name').click();
    assert.deepEqual(bodies(), ['ps-main', 'ps-sep', 'ps-plgrp:g02', 'ps-plgrp:g01', 'ps-plgrp:g00'], 'the groups reverse among themselves and stay last');
    assert.deepEqual(keysOf(r, 'skills'), ['skill:own01', 'skill:own00'], 'the own rows reverse, and no group row is among them');
    r.fk('ps-sort:skills:state').click();
    assert.equal(bodies()[0], 'ps-main');
    assert.equal(bodies()[1], 'ps-sep');
  });

  test('(+) a group that is open stays open through a sort and through a page change', async () => {
    const r = await listRig([], skillList(0, 12));
    r.fk('ps-tog:g00-kit@demo-market').click();
    assert.equal(r.fk('ps-tog:g00-kit@demo-market').attrs['aria-expanded'], 'true');
    r.fk('ps-sort:skills:name').click();
    r.fk('ps-sort:skills:name').click(); // back to A to Z: g00 is on page 1 again
    assert.equal(r.fk('ps-tog:g00-kit@demo-market').attrs['aria-expanded'], 'true', 'open after two sorts');
    goTo(r, 'skills', 2);
    goTo(r, 'skills', 1);
    assert.equal(r.fk('ps-tog:g00-kit@demo-market').attrs['aria-expanded'], 'true', 'open after a page and back');
    assert.equal(keyRows(r.hosts.skills.all((n) => n.attrs['data-plugin'] === 'g00-kit@demo-market')[0]).length, 3);
  });

  test('(+) the Sort menu has an item per column and direction, marks the current one with aria-checked, and a pick sorts and returns the focus to the button', async () => {
    const r = await listRig(PLUGINS12);
    const e = r.panel.el.plugins;
    assert.deepEqual(e.sortItems.map((i) => txt(i.b)), ['Plugin, A to Z', 'Plugin, Z to A', 'Marketplace, A to Z', 'Marketplace, Z to A', 'State, On first', 'State, Not set first']);
    assert.deepEqual(e.sortItems.map((i) => i.b.attrs['aria-checked']), ['true', 'false', 'false', 'false', 'false', 'false']);
    assert.ok(e.sortItems.every((i) => i.b.attrs.role === 'menuitemradio'));
    assert.equal(e.sortBtn.attrs['aria-haspopup'], 'menu');
    e.sortItems[3].b.click();
    assert.deepEqual(e.sortItems.map((i) => i.b.attrs['aria-checked']), ['false', 'false', 'false', 'true', 'false', 'false']);
    assert.equal(e.sortText.textContent, 'Sort: Marketplace, Z to A');
    assert.equal(focused, e.sortBtn);
    assert.deepEqual(sortedTh(r, 'plugins').map((th) => th.className), ['col-mkt']);
  });
});

describe('the list table: the Sort menu by keyboard (2.5)', () => {
  const menuOf = (r) => r.hosts.plugins.all((n) => n.tag === 'ul' && n.attrs.role === 'menu')[0];

  test('(+) the button opens the shared menu (data-menu-btn, aria-controls the menu, collapsed) and the menu is labelled and starts hidden', async () => {
    const r = await listRig(PLUGINS12);
    const btn = r.panel.el.plugins.sortBtn;
    const menu = menuOf(r);
    assert.notEqual(btn.attrs['data-menu-btn'], undefined, 'the shared menu handler finds the button by this attribute');
    assert.equal(btn.attrs['aria-haspopup'], 'menu');
    assert.equal(btn.attrs['aria-expanded'], 'false');
    assert.equal(btn.attrs['aria-controls'], menu.attrs.id);
    assert.equal(menu.attrs['aria-label'], 'Sort order');
    assert.equal(menu.hidden, true);
    assert.equal(menu.kids.every((li) => li.attrs.role === 'none'), true);
  });

  test('(+) Down and Up move between the items and wrap; Home and End go to the first and the last; the key is taken', async () => {
    const r = await listRig(PLUGINS12);
    const items = r.panel.el.plugins.sortItems.map((i) => i.b);
    const menu = menuOf(r);
    items[0].focus();
    assert.equal(menu.fire('keydown', { key: 'ArrowDown' }).defaultPrevented, true);
    assert.equal(focused, items[1]);
    menu.fire('keydown', { key: 'ArrowUp' });
    menu.fire('keydown', { key: 'ArrowUp' });
    assert.equal(focused, items.at(-1), 'Up from the first wraps to the last');
    menu.fire('keydown', { key: 'ArrowDown' });
    assert.equal(focused, items[0], 'Down from the last wraps to the first');
    menu.fire('keydown', { key: 'End' });
    assert.equal(focused, items.at(-1));
    menu.fire('keydown', { key: 'Home' });
    assert.equal(focused, items[0]);
  });

  test('(\u2212) another key moves nothing and is not taken; Escape is the shared menu handler\'s (ui.js closes the menu and focuses its button)', async () => {
    const r = await listRig(PLUGINS12);
    const items = r.panel.el.plugins.sortItems.map((i) => i.b);
    items[2].focus();
    const e = menuOf(r).fire('keydown', { key: 'x' });
    assert.equal(e.defaultPrevented, false);
    assert.equal(focused, items[2]);
    assert.doesNotMatch(read('ps.js'), /key === 'Escape'[^;]*sortBtn/, 'ps.js adds no Escape of its own to the menu');
    assert.match(read('ui.js'), /e\.key !== 'Escape' \|\| \$\('dialog\[open\]'\)[\s\S]*closeMenu\(m\)/);
  });
});

describe('the list table: rows stay in place until Update list (2.4)', () => {
  const stateSort = async () => {
    const r = await listRig(PLUGINS12, SKILLS, { [plug(0).id]: 'on' });
    r.fk('ps-sort:plugins:state').click(); // On first
    return r;
  };

  test('(+) a pick in a State sort leaves the row where it was, says so in the status line and shows Update list in the filter bar', async () => {
    const r = await stateSort();
    const before = keysOf(r, 'plugins');
    assert.equal(before[0], pluginKey(0), 'On first');
    assert.equal(r.panel.el.plugins.resort.hidden, true);
    await r.pick('plugin', plug(5).id, 'on');
    assert.deepEqual(keysOf(r, 'plugins'), before, 'the row did not move');
    assert.equal(txt(r.panel.el.plugins.status), `Saved. Rows stay in place until you press Update list.`);
    assert.equal(r.panel.el.plugins.resort.hidden, false);
    assert.equal(r.panel.el.plugins.resort.textContent, 'Update list');
    assert.equal(r.panel.el.plugins.resortMeta.hidden, true, 'one Update list at a time');
    assert.equal(r.fk('ps-st:plugin:' + plug(5).id).attrs['aria-label'], `${plug(5).id}: On, default`, 'but the row shows the new state');
  });

  test('(+) Update list sorts again, hides itself, clears the status line, says so and puts the focus on the sorted header button', async () => {
    const r = await stateSort();
    await r.pick('plugin', plug(5).id, 'on');
    r.panel.el.plugins.resort.click();
    assert.deepEqual(keysOf(r, 'plugins').slice(0, 2), [pluginKey(0), pluginKey(5)], 'On rows first now');
    assert.equal(r.panel.el.plugins.resort.hidden, true, 'it hides itself');
    assert.equal(txt(r.panel.el.plugins.status), '');
    assert.equal(focused, r.fk('ps-sort:plugins:state'));
    assert.equal(r.panel.el.plugins.live.textContent, 'List updated.');
  });

  test('(+) a pick made on page 2 does not change the page; Update list then goes back to page 1', async () => {
    const r = await stateSort();
    goTo(r, 'plugins', 2);
    assert.deepEqual(keysOf(r, 'plugins'), [pluginKey(10), pluginKey(11)]);
    await r.pick('plugin', plug(11).id, 'on');
    assert.deepEqual(currentPages(r, 'plugins'), ['2'], 'a pick never changes the page');
    assert.deepEqual(keysOf(r, 'plugins'), [pluginKey(10), pluginKey(11)], 'and the row stays');
    r.panel.el.plugins.resort.click();
    assert.deepEqual(currentPages(r, 'plugins'), ['1'], 'Update list returns to page 1');
    assert.deepEqual(keysOf(r, 'plugins').slice(0, 2), [pluginKey(0), pluginKey(11)]);
    assert.equal(r.panel.el.plugins.resort.hidden, true);
  });

  test('(\u2212) under a name sort a pick moves nothing and adds neither the sentence nor Update list', async () => {
    const r = await listRig(PLUGINS12);
    await r.pick('plugin', plug(5).id, 'on');
    assert.equal(txt(r.panel.el.plugins.status), 'Saved.');
    assert.equal(r.panel.el.plugins.resort.hidden, true);
    assert.equal(r.panel.el.plugins.resortMeta.hidden, true);
  });

  test('(+) with a State filter the row stays after a pick that no longer matches, until Update list drops it', async () => {
    const r = await listRig(PLUGINS12, SKILLS, { [plug(0).id]: 'on' });
    const e = r.panel.el.plugins;
    e.selState.value = 'unset';
    e.selState.fire('change');
    assert.equal(rangeOf(r, 'plugins'), '1\u201310 of 11');
    await r.pick('plugin', plug(3).id, 'on');
    assert.ok(keysOf(r, 'plugins').includes(pluginKey(3)), 'still listed, though it is not Not set any more');
    assert.equal(e.resort.hidden, false);
    r.panel.el.plugins.resort.click();
    assert.ok(!keysOf(r, 'plugins').includes(pluginKey(3)), 'gone after Update list');
    assert.equal(e.resort.hidden, true);
  });

  test('(+) a list with no filter bar (8 rows or fewer) shows Update list on the meta line instead', async () => {
    const r = await listRig(PLUGINS12.slice(0, 5), SKILLS, { [plug(0).id]: 'on' });
    r.fk('ps-sort:plugins:state').click();
    assert.equal(r.panel.el.plugins.filter.hidden, true);
    await r.pick('plugin', plug(3).id, 'on');
    assert.equal(r.panel.el.plugins.meta.hidden, false);
    assert.equal(r.panel.el.plugins.resortMeta.hidden, false);
    assert.equal(r.panel.el.plugins.resort.hidden, true);
    r.panel.el.plugins.resortMeta.click();
    assert.equal(r.panel.el.plugins.meta.hidden, true, 'the meta line has nothing left to say');
    assert.deepEqual(keysOf(r, 'plugins').slice(0, 2), [pluginKey(0), pluginKey(3)]);
  });

  test('(\u2212) a new sort drops the stale cue: the list is made again from the data and Update list hides', async () => {
    const r = await stateSort();
    await r.pick('plugin', plug(5).id, 'on');
    assert.equal(r.panel.el.plugins.resort.hidden, false);
    r.fk('ps-sort:plugins:name').click();
    assert.equal(r.panel.el.plugins.resort.hidden, true);
    assert.equal(keysOf(r, 'plugins')[5], pluginKey(5));
  });

  test('(\u2212) a new filter drops the stale cue: the rows are placed again, the picked row where the sort puts it', async () => {
    const r = await stateSort();
    await r.pick('plugin', plug(5).id, 'on');
    assert.equal(r.panel.el.plugins.resort.hidden, false);
    typeIn(r.panel.el.plugins, 'kit');
    assert.equal(r.panel.el.plugins.resort.hidden, true, 'Update list is gone');
    assert.deepEqual(keysOf(r, 'plugins').slice(0, 2), [pluginKey(0), pluginKey(5)], 'On first, the pick is in its place');
  });

  test('(\u2212) Clear drops the stale cue the same way', async () => {
    const r = await stateSort();
    typeIn(r.panel.el.plugins, 'kit');
    await r.pick('plugin', plug(5).id, 'on');
    assert.equal(r.panel.el.plugins.resort.hidden, false);
    r.fk('ps-clear:plugins').click();
    assert.equal(r.panel.el.plugins.search.value, '');
    assert.equal(r.panel.el.plugins.resort.hidden, true);
    assert.deepEqual(keysOf(r, 'plugins').slice(0, 2), [pluginKey(0), pluginKey(5)]);
  });
});

describe('the list table: Configure and the status of a list (2.13, 2.7)', () => {
  test('(+) every row has one Configure button named "Configure <id or name>", titled Configure, with the wrench and no gear or panel', async () => {
    const r = psRig({ skills: [...SKILLS, { name: 'odd X', settable: false, sources: ['project'], description: 'x', userInvocable: true, modelInvocable: true }] });
    await r.load();
    r.fk(`ps-tog:${B}`).click();
    const rows = [...r.rows('plugins'), ...r.rows('skills')];
    assert.equal(rows.length, 4 + 4);
    for (const row of rows) {
      const btns = row.all((n) => n.attrs['data-fk']?.startsWith('ps-cfg:'));
      assert.equal(btns.length, 1, row.attrs['data-key']);
      assert.match(btns[0].attrs['aria-label'], /^Configure \S/);
      assert.equal(btns[0].attrs.title, 'Configure');
      assert.deepEqual(btns[0].all((n) => n.tag === 'use').map((n) => n.attrs.href), ['#i-wrench']);
    }
    assert.deepEqual(rows.map((row) => row.all((n) => n.attrs['data-fk']?.startsWith('ps-cfg:'))[0].attrs['aria-label']), [
      `Configure ${A}`, `Configure ${B}`, `Configure ${C}`, `Configure ${GONE}`, 'Configure notes', 'Configure tidy', 'Configure odd X', `Configure fmt from ${B}`,
    ]);
  });

  test('(+) the sprite has the wrench and the sort symbols, and every icon ps.js draws is a symbol of the sprite', () => {
    assert.match(HTML, /<symbol id="i-wrench" viewBox="0 0 16 16"><path d="[^"]+"\/><\/symbol>/);
    assert.match(HTML, /<symbol id="i-sort" viewBox="0 0 16 16"><path d="[^"]+"\/><\/symbol>/);
    const used = new Set([...read('ps.js').matchAll(/icon\('([a-z0-9-]+)'/g)].map((m) => m[1]));
    for (const id of used) assert.ok(HTML.includes(`<symbol id="i-${id}"`), `ps.js draws i-${id}`);
  });

  test('(+) the status and the alert line of a list sit above the filter bar, so they show from the top of the list', async () => {
    const r = await listRig(PLUGINS12);
    const order = r.hosts.plugins.kids.map((k) => k.className.split(' ')[0]);
    assert.ok(order.indexOf('ps-status') < order.indexOf('ps-filter') && order.indexOf('ps-alert') < order.indexOf('ps-filter'), order.join(' '));
    assert.ok(order.indexOf('ps-filter') < order.indexOf('ps-list') && order.indexOf('ps-list') < order.indexOf('ps-pages'));
  });
});

describe('the list table: footnotes (2.3)', () => {
  test('(+) a footnote shows once, and only while a row it is about is on the page: the read-only sentence is on page 2 with its row (read-only rows sort last)', async () => {
    const r = await listRig([], [...skillList(11, 0), { name: 'odd X', settable: false, sources: ['user'], description: 'x', userInvocable: true, modelInvocable: true }]);
    const notes = () => r.panel.el.skills.notes.kids.map((li) => li.textContent);
    assert.equal(r.rows('skills').length, 10);
    assert.deepEqual(notes(), [], 'no read-only row on page 1: no sentence');
    goTo(r, 'skills', 2);
    assert.deepEqual(keysOf(r, 'skills'), ['skill:own10', 'readonly:odd X:0']);
    const list = notes().filter((t) => t.includes('folder name'));
    assert.equal(list.length, 1, 'once');
    assert.equal(r.panel.el.skills.notes.all((n) => n.tag === 'li').length, notes().length);
  });
});

describe('the project dialog: tabs (2.9)', () => {
  const open = async (installed = MANY) => {
    const r = projectRig({ installed });
    r.api.wirePS();
    r.card().byFk('ps-open').click();
    await settle();
    return r;
  };
  const tab = (r, which) => r.node(`#pl-tab-${which}`);
  const state = (r) => ['plugins', 'skills'].map((t) => [tab(r, t).attrs['aria-selected'], tab(r, t).attrs.tabindex, r.node(`#pl-panel-${t}`).hidden]);
  const key = (r, which, k) => tab(r, which).fire('keydown', { key: k });

  test('(+) the dialog opens on Plugins: aria-selected on that tab only, tabindex 0 on it only, the Skills panel hidden; each tab shows its row count', async () => {
    const r = await open();
    assert.deepEqual(state(r), [['true', '0', false], ['false', '-1', true]]);
    assert.equal(r.node('#pl-n-plugins').textContent, '12', '10 installed plus the 2 saved choices of the fixture that name no installed plugin');
    assert.equal(r.node('#pl-n-skills').textContent, '3', 'the count of all skills, plugin skills included');
  });

  test('(+) Right and Left move to the other tab and show it, with the focus; they wrap; Home and End go to the first and the last', async () => {
    const r = await open();
    key(r, 'plugins', 'ArrowRight');
    assert.deepEqual(state(r), [['false', '-1', true], ['true', '0', false]]);
    assert.equal(focused, tab(r, 'skills'));
    key(r, 'skills', 'ArrowRight');
    assert.deepEqual(state(r), [['true', '0', false], ['false', '-1', true]], 'wraps to the first');
    key(r, 'plugins', 'ArrowLeft');
    assert.equal(tab(r, 'skills').attrs['aria-selected'], 'true', 'wraps to the last');
    key(r, 'skills', 'Home');
    assert.equal(tab(r, 'plugins').attrs['aria-selected'], 'true');
    key(r, 'plugins', 'End');
    assert.equal(tab(r, 'skills').attrs['aria-selected'], 'true');
    assert.equal(focused, tab(r, 'skills'));
  });

  test('(\u2212) another key leaves the tabs alone and is not taken', async () => {
    const r = await open();
    const e = key(r, 'plugins', 'a');
    assert.equal(e.defaultPrevented, false);
    assert.deepEqual(state(r), [['true', '0', false], ['false', '-1', true]]);
    const arrow = key(r, 'plugins', 'ArrowRight');
    assert.equal(arrow.defaultPrevented, true, 'an arrow is taken: the page must not scroll');
  });

  test('(+) a click on the other tab shows it, makes it the tab stop and leaves the focus where the click put it (the handler never moves it)', async () => {
    const r = await open();
    tab(r, 'plugins').focus();
    tab(r, 'skills').click();
    assert.deepEqual(state(r), [['false', '-1', true], ['true', '0', false]]);
    assert.equal(focused, tab(r, 'plugins'), 'the handler did not move the focus');
    tab(r, 'plugins').click();
    assert.deepEqual(state(r), [['true', '0', false], ['false', '-1', true]], 'and back');
  });

  test('(+) each tab keeps its own page and size while the dialog is open, and the tab is the one last shown; opening again starts on Plugins at page 1', async () => {
    const r = await open(PLUGINS25);
    const host = r.node('#pl-plugins');
    host.byFk('ps-pg:plugins:2').click();
    key(r, 'plugins', 'ArrowRight');
    assert.equal(tab(r, 'skills').attrs['aria-selected'], 'true');
    key(r, 'skills', 'ArrowLeft');
    assert.ok(host.byFk('ps-pg:plugins:2').attrs['aria-current'] === 'page', 'the Plugins tab is still on page 2');
    key(r, 'plugins', 'ArrowRight');
    r.dlg.close();
    r.card().byFk('ps-open').click();
    await settle();
    assert.deepEqual(state(r), [['true', '0', false], ['false', '-1', true]], 'a new open starts on Plugins');
    assert.ok(r.node('#pl-plugins').byFk('ps-pg:plugins:1').attrs['aria-current'] === 'page', 'and on page 1');
  });

  test('(\u2212) the count of a tab is empty while its list loads and after a failed load', async () => {
    let release;
    const r = projectRig({ gate: new Promise((res) => { release = res; }) });
    r.api.wirePS();
    r.card().byFk('ps-open').click();
    await settle();
    assert.equal(r.node('#pl-n-plugins').textContent, '');
    release();
    await settle();
    assert.equal(r.node('#pl-n-plugins').textContent, '4');
    const bad = projectRig({ configStatus: 500 });
    bad.api.wirePS();
    bad.card().byFk('ps-open').click();
    await settle();
    assert.equal(bad.node('#pl-n-plugins').textContent, '');
  });
});

describe('page wiring and source checks', () => {
  test('(\u2212) the old picker is gone: no pluginView, pluginSave, pl state, Choose plugins button or plugin list PUT', () => {
    const project = code(read('project.js'));
    const settings = code(read('settings.js'));
    const view = code(read('plugin-view.js'));
    assert.doesNotMatch(project, /pluginView|pluginSave|plugRender|plugLoad|plugSave|openPlugins|choose-plugins|\bpl\.|state\.plugins|loadInstalled/);
    assert.doesNotMatch(project + settings, /json: \{ plugins|json: \{ defaults|defaults:/);
    assert.doesNotMatch(view, /export function (pluginView|pluginSave)/);
    assert.match(view, /export function sortIds/);
  });

  test('(+) entering a project loads its summary and redraws; the summary is part of the page\'s signature', () => {
    const src = code(read('project.js'));
    assert.match(src, /hooks\.enterProject = \(key\) => \{ loadPsSummary\(key\)\.then\(\(\) => render\(\)\); \};/);
    assert.match(src, /state\.settings, psSummary\.get\(key\) \?\? null, state\.models, state\.me\?\.tmux/);
  });

  test('(+) the dialog is static markup: its title, a tablist with the Plugins and Skills tabs, a panel per tab holding its host, and one X; no Close button, no filter, list or Save of the old picker', () => {
    const dlg = /<dialog id="dlg-plugins"[\s\S]*?<\/dialog>/.exec(HTML)?.[0];
    assert.ok(dlg, 'dialog exists');
    assert.match(dlg, /<dialog id="dlg-plugins" class="dlg-plugins" aria-labelledby="pl-h" aria-describedby="pl-d" data-app-only data-outside="close">/);
    assert.match(dlg, /<h2 id="pl-h" tabindex="-1"><\/h2>/);
    assert.match(dlg, /<div class="ps-tabs" role="tablist" aria-label="Plugins and skills">/);
    assert.match(dlg, /<button type="button" class="btn ghost" role="tab" id="pl-tab-plugins" data-fk="pl-tab-plugins" aria-controls="pl-panel-plugins" aria-selected="true" tabindex="0"><span>Plugins<\/span> <span class="ps-tabn" id="pl-n-plugins"><\/span><\/button>/);
    assert.match(dlg, /<button type="button" class="btn ghost" role="tab" id="pl-tab-skills" data-fk="pl-tab-skills" aria-controls="pl-panel-skills" aria-selected="false" tabindex="-1"><span>Skills<\/span> <span class="ps-tabn" id="pl-n-skills"><\/span><\/button>/);
    assert.match(dlg, /<div role="tabpanel" id="pl-panel-plugins" aria-labelledby="pl-tab-plugins"><div id="pl-plugins"><\/div><\/div>/);
    assert.match(dlg, /<div role="tabpanel" id="pl-panel-skills" aria-labelledby="pl-tab-skills" hidden><div id="pl-skills"><\/div><\/div>/);
    assert.equal((dlg.match(/data-close/g) ?? []).length, 1, 'one X is the only close control');
    assert.match(dlg, /<button type="button" class="btn icon ghost" data-close id="pl-x" data-fk="pl-x" aria-label="Close" title="Close">/);
    assert.doesNotMatch(dlg, /pl-close|dlg-foot|pl-filter|pl-save|pl-list|pl-retry|<form\b|class="[^"]*\bprimary\b|ps-sec/);
  });

  test('(\u2212) the tab buttons are real buttons with a visible name, and exactly one tab is a tab stop', () => {
    const dlg = /<dialog id="dlg-plugins"[\s\S]*?<\/dialog>/.exec(HTML)[0];
    const tabs = [...dlg.matchAll(/<button [^>]*role="tab"[^>]*>/g)].map((m) => m[0]);
    assert.equal(tabs.length, 2);
    assert.deepEqual(tabs.map((t) => /tabindex="(-?\d)"/.exec(t)[1]), ['0', '-1'], 'roving tabindex: the selected tab only');
    assert.deepEqual(tabs.map((t) => /aria-selected="(\w+)"/.exec(t)[1]), ['true', 'false']);
    assert.equal(/id="pl-panel-skills"[^>]*hidden/.test(dlg) && !/id="pl-panel-plugins"[^>]*hidden/.test(dlg), true, 'the Skills panel starts hidden');
  });

  test('(+) 0.6.0 (PSUX): the dialog head names where the defaults are, a muted line whose link opens Settings at its Plugins page', () => {
    const dlg = /<dialog id="dlg-plugins"[\s\S]*?<\/dialog>/.exec(HTML)?.[0];
    const head = /<div class="dlg-head">[\s\S]*?<\/div>/.exec(dlg)?.[0];
    assert.match(head, /<p id="pl-d">[^<]*<code>[^<]*<\/code>[^<]*<\/p><p class="muted">Defaults for every project are in <a href="#settings\/plugins" id="pl-set">Settings &rsaquo; Plugins<\/a>\.<\/p>/);
    assert.equal((HTML.match(/id="pl-set"/g) ?? []).length, 1);
  });

  test('(+) 0.6.0 (PSUX): a plain click on that link closes the dialog first (its panel is dropped) and leaves the link to the browser', async () => {
    const r = projectRig();
    r.api.wirePS();
    r.card().byFk('ps-open').click();
    await settle();
    assert.equal(r.dlg.open, true);
    const e = r.node('#pl-set').fire('click', { button: 0 });
    assert.equal(r.dlg.open, false);
    assert.equal(e.defaultPrevented, false, 'the link navigates and NAV hands off');
  });

  test('(\u2212) 0.6.0 (PSUX): a middle or modifier click on that link leaves the dialog open (the browser opens it elsewhere)', async () => {
    const r = projectRig();
    r.api.wirePS();
    r.card().byFk('ps-open').click();
    await settle();
    for (const extra of [{ button: 1 }, { button: 0, metaKey: true }, { button: 0, ctrlKey: true }, { button: 0, shiftKey: true }, { button: 0, altKey: true }]) {
      const e = r.node('#pl-set').fire('click', extra);
      assert.equal(r.dlg.open, true, JSON.stringify(extra));
      assert.equal(e.defaultPrevented, false, JSON.stringify(extra));
    }
    r.node('#pl-set').fire('click', { button: 0 });
    assert.equal(r.dlg.open, false, 'control: a plain click on the same link closes it');
  });

  test('(+) #dlg-ps-item is the first dialog in the page (Mod+Enter and Esc reach it first), owns its focus and has a heading that takes focus', () => {
    const first = /<dialog\b[^>]*>/.exec(HTML)[0];
    assert.equal(first, '<dialog id="dlg-ps-item" class="dlg-ps-item" aria-labelledby="psi-h" aria-describedby="psi-d" data-own-focus data-app-only data-outside="ask">');
    const dlg = /<dialog id="dlg-ps-item"[\s\S]*?<\/dialog>/.exec(HTML)[0];
    assert.match(dlg, /<h2 id="psi-h" class="mono" tabindex="-1"><\/h2><p id="psi-d"><\/p>/);
    assert.match(dlg, /<div class="dlg-body" id="psi-body"><\/div>/);
    assert.match(dlg, /data-close id="psi-x"/);
  });

  test('(+) the side card region is labelled "Project details" and the Settings subtitle names projects\' own plugins and skills', () => {
    assert.match(HTML, /<aside aria-label="Project details" id="proj-setup">/);
    assert.match(HTML, /<p class="sub">Defaults for every project, saved to <code>config\.json<\/code> in nika's config folder\. Each project can change its plugins and skills on its page\.<\/p>/);
  });

  test('(+) every ./x.js the main page loads, ps.js included, has an entry in the server\'s static list', () => {
    const server = read('../src/server.js');
    for (const f of ['app.js', 'project.js', 'settings.js', 'ps.js']) {
      for (const m of read(f).matchAll(/from '\.\/([a-z-]+\.js)'/g)) assert.ok(server.includes(`'/${m[1]}'`), `${f} imports ${m[1]}, which the server must serve`);
    }
    assert.match(read('project.js'), /from '\.\/ps\.js'/);
    assert.match(read('settings.js'), /from '\.\/ps\.js'/);
  });

  test('(+) app.css styles the table, its bars and pages, the state chips by data-st, the pair, the modal; no inline style anywhere in the new code', () => {
    for (const sel of ['.ps-table', '.ps-sort', '.ps-nm', '.ps-desc', '.ps-pages', '.ps-pgs', '.ps-pg', '.col-act', '.ps-filter', '.ps-meta', '.ps-notes', '.ps-sortctl', '.ps-qrow', '.ps-resort', '.ps-sumrow', '.ps-tabs',
      '.ps-st[data-st="on"]', '.ps-st[data-st="off"]', '.ps-st[data-st="name-only"]', '.ps-st[data-st="user-invocable-only"]', '.ps-st[data-st="unset"]', '.ps-st[data-st="inherit"]', '.ps-pair', '.ps-cfg', 'dialog.dlg-ps-item']) {
      assert.ok(APP_CSS.includes(sel), `${sel} in app.css`);
    }
    assert.match(APP_CSS, /\.ps-nm \{[^}]*overflow-wrap: anywhere/);
    // 0.6.0 (PSUX-2a fix1, Open question 1): ascending points up, so the rotated icon is the ascending one; no descending rotate remains
    assert.match(APP_CSS, /th\[aria-sort="ascending"\] \.ps-sort \.ic \{ transform: rotate\(180deg\)/);
    assert.doesNotMatch(APP_CSS, /th\[aria-sort="descending"\] \.ps-sort \.ic \{[^}]*rotate/);
    for (const f of ['ps.js', 'ps-view.js']) assert.doesNotMatch(code(read(f)), /\.style\b|style=|innerHTML|outerHTML|insertAdjacentHTML|document\.write|\beval\(|new Function/, f);
  });

  // 0.6.0 (PSUX-2a fix1, MF1): kids, attrs and tag exist only on the fake DOM (test/fake-dom.js); a real browser has none of them
  test('(−) the draw layer reads no fake-DOM-only member (.kids, .attrs, .tag): a real browser throws on them and draws no list', () => {
    for (const f of ['ps.js', 'project.js', 'ps-view.js']) assert.doesNotMatch(code(read(f)), /\.(kids|attrs|tag)\b/, f);
  });

  test('(\u2212) the old row rules are gone: no .ps-rows, .ps-name, .ps-tail, .ps-ctl, .ps-count, .ps-sub, .ps-sec, no flex .ps-row and no 32px .ps-cfg', () => {
    for (const gone of ['.ps-rows', '.ps-name', '.ps-tail', '.ps-ctl', '.ps-count', '.ps-sub', '.ps-sec']) assert.ok(!new RegExp(`${gone.replace('.', '\\.')}(?![\\w-])`).test(APP_CSS), `${gone} is gone`);
    assert.doesNotMatch(APP_CSS, /\.ps-row \{/);
    assert.doesNotMatch(APP_CSS, /\.ps-cfg \{[^}]*32px/);
  });
});

describe('list width (app.css): @container pshost steps in rem (design 2.5)', () => {
  const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  /** The declarations of the top-level rule for exactly `sel`. */
  const rule = (sel) => {
    const m = new RegExp(`^${esc(sel)} \\{([^}]*)\\}`, 'm').exec(APP_CSS);
    assert.ok(m, `${sel} has a rule`);
    return m[1];
  };
  /** The bodies of every block opened by `at` (an at-rule prefix), by brace depth. */
  const blocks = (at) => [...APP_CSS.matchAll(new RegExp(`${esc(at)}[^{]*\\{`, 'g'))].map((m) => {
    let i = m.index + m[0].length;
    const start = i;
    for (let depth = 1; depth; i++) depth += APP_CSS[i] === '{' ? 1 : APP_CSS[i] === '}' ? -1 : 0;
    return { head: m[0], body: APP_CSS.slice(start, i - 1) };
  });
  const steps = () => blocks('@container pshost');

  test('(+) the list host is the container (pshost, inline-size) and every step is a width in rem: 32.5, 40, 25 and 32.5', () => {
    assert.match(rule('.ps-host'), /container: pshost \/ inline-size;/);
    assert.deepEqual(steps().map((b) => /width < ([\d.]+rem)/.exec(b.head)[1]), ['32.5rem', '40rem', '25rem', '32.5rem']);
    for (const b of steps()) assert.doesNotMatch(b.head, /px/);
  });

  test('(+) a step hides only whole columns (.col-mkt, .col-src), shows the fold, shows the Sort menu, wraps the filter bar and stops its sticking', () => {
    const [two, project, setNo, projNo] = steps().map((b) => b.body);
    assert.match(two, /\.ps-filter \{ flex-wrap: wrap; \}/);
    assert.match(two, /\.ps-table thead th \{ position: static; \}/);
    assert.match(two, /\[data-level="settings"\] :is\(\.col-mkt, \.col-src\) \{ display: none; \}/);
    assert.match(two, /\[data-level="settings"\] \.ps-fold \{ display: inline; \}/);
    assert.match(two, /\[data-level="settings"\] \.ps-sortctl \{ display: block; \}/);
    assert.match(project, /\[data-level="project"\] :is\(\.col-mkt, \.col-src\) \{ display: none; \}/);
    assert.match(project, /\[data-level="project"\] \.ps-sortctl \{ display: block; \}/);
    assert.match(setNo, /\[data-level="settings"\] \.ps-filter \{ position: static; \}/);
    assert.match(projNo, /\[data-level="project"\] \.ps-filter \{ position: static; \}/);
    assert.match(rule('.ps-sortctl'), /display: none;/, 'the Sort menu shows only at the fold step');
    assert.match(rule('.ps-fold'), /display: none;/);
  });

  test('(\u2212) inside a step no rule that names table, thead, tbody, tr, th or td sets display (only whole columns, named by class, are hidden)', () => {
    let seen = 0;
    for (const b of steps()) {
      for (const m of b.body.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
        const sel = m[1].trim();
        if (!/(?<![\w.#-])(?:table|thead|tbody|tr|th|td)\b/.test(sel)) continue;
        seen += 1;
        assert.doesNotMatch(m[2], /display:/, sel);
      }
    }
    assert.ok(seen >= 1, 'the scan sees the header row rule');
  });

  test('(\u2212) a column is dropped only at its own width: Name, State and Configure are never hidden, and Marketplace/Source only inside the two first steps', () => {
    for (const b of steps()) assert.doesNotMatch(b.body, /\.col-(?:name|state|act)\b[^{}]*\{[^{}]*display:\s*none/, 'a step never hides Name, State or Configure');
    assert.doesNotMatch(APP_CSS, /\.col-(?:name|state|act)\b[^{}]*\{[^{}]*display:\s*none/, 'nor does any other rule');
    const outside = APP_CSS.replace(/@container pshost[^{]*\{(?:[^{}]*\{[^{}]*\})*[^{}]*\}/g, '');
    assert.doesNotMatch(outside, /\.col-(?:mkt|src)\b[^{}]*\{[^{}]*display:\s*none/, 'Marketplace and Source drop only inside a pshost step');
    const hides = steps().map((b) => /:is\(\.col-mkt, \.col-src\) \{ display: none; \}/.test(b.body));
    assert.deepEqual(hides, [true, true, false, false], 'steps 1 and 2 drop them; the two "bar does not stick" steps do not touch columns');
  });

  test('(\u2212) no @media block names the table, a row or a cell, and a sticky header row sticks only while the bar does', () => {
    for (const b of blocks('@media')) assert.doesNotMatch(b.body, /\.ps-(?:table|row|nm|namecell|filter|sort)\b|\.col-(?:mkt|src|name|state|act)\b/);
    assert.match(rule('.ps-table thead th'), /position: sticky;[^}]*top: 44px;/);
    assert.match(APP_CSS, /\.ps-host\[data-filter="off"\] \.ps-table thead th \{ top: 0; \}/);
    assert.match(rule('.ps-filter'), /position: sticky;[^}]*top: 0;/);
  });

  test('(+) the Settings scroll area and the dialog body keep 96px of scroll padding above a focused row (the bar and the header row stick over it)', () => {
    assert.match(rule('#set-scroll'), /scroll-padding-top: 96px;/);
    assert.match(rule('dialog.dlg-plugins .dlg-body'), /scroll-padding-top: 96px;/);
  });

  // 0.6.0 (PSUX-2a fix1, SF1): the dialog body's 16 px top padding moved under the sticky bar; the 16 px is now a margin of the list host only
  test('(+) the dialog body has no top padding and its list host sits 16px down, with the 96px scroll padding kept', () => {
    assert.match(rule('dialog.dlg-plugins .dlg-body'), /padding-top: 0;/);
    assert.match(rule('dialog.dlg-plugins .dlg-body'), /scroll-padding-top: 96px;/);
    assert.match(rule('dialog.dlg-plugins .ps-host'), /margin-top: 16px;/);
  });

  test('(−) the 16px list margin is the dialog\'s only: no margin-top rule reaches the Settings host (#set-scroll) or any other .ps-host outside the dialog', () => {
    const marg = [...APP_CSS.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter((m) => /margin-top\s*:/.test(m[2])).map((m) => m[1].trim());
    assert.ok(marg.every((sel) => !/#set-scroll/.test(sel)), 'no margin on #set-scroll');
    assert.ok(marg.filter((sel) => /\.ps-host\b/.test(sel)).every((sel) => sel.startsWith('dialog.dlg-plugins')), marg.join(' | '));
  });

  test('(+) the dialog is 960 by 720 (capped by the window), with its tabs under the head and a coloured edge on the selected one; no doubled class', () => {
    assert.match(rule('dialog.dlg-plugins'), /width: min\(960px, calc\(100vw - 32px\)\);/);
    assert.match(rule('dialog.dlg-plugins'), /height: min\(720px, calc\(100vh - 32px\)\);/);
    assert.doesNotMatch(APP_CSS, /dlg-plugins\.dlg-plugins/);
    assert.match(APP_CSS, /\.ps-tabs \[role="tab"\]\[aria-selected="true"\] \{[^}]*font-weight: 600;[^}]*box-shadow: inset 0 -2px 0 var\(--accent\);/);
  });
});

// ---- colour: every state chip reads on its fill, and the skill states differ in hue (design 6.6) ----------------------------------------

describe('state chip colours (app.css .ps-st, tokens.css)', () => {
  const TOKENS = read('tokens.css');
  const blockAt = (opener) => {
    const at = TOKENS.indexOf(opener);
    assert.ok(at >= 0, `${opener} exists`);
    const open = TOKENS.indexOf('{', at);
    return TOKENS.slice(open + 1, TOKENS.indexOf('}', open));
  };
  const vars = (block) => Object.fromEntries([...block.matchAll(/(--[a-z0-9-]+)\s*:\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
  const LIGHT = vars(blockAt(':root {'));
  const THEME = { light: LIGHT, dark: { ...LIGHT, ...vars(blockAt(':root:not([data-theme="light"]) {')) }, darkPinned: { ...LIGHT, ...vars(blockAt(':root[data-theme="dark"] {')) } };
  // WCAG 2.x contrast, and OKLab distance (Ottosson), as test/session-ui.test.js checks the fit chips
  const lin = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  const lum = (hex) => { const c = lin(hex); return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]; };
  const ratio = (a, b) => { const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x); return (hi + 0.05) / (lo + 0.05); };
  const oklab = (hex) => {
    const [r, g, b] = lin(hex);
    const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
    const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
    const z = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
    return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * z, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * z, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * z];
  };
  const dE = (a, b) => { const [p, q] = [oklab(a), oklab(b)]; return Math.hypot(p[0] - q[0], p[1] - q[1], p[2] - q[2]); };
  // each state's text and fill token, read from its own app.css rule
  const RULE = Object.fromEntries([...APP_CSS.matchAll(/\.ps-st\[data-st="([a-z-]+)"\] \{([^}]*)\}/g)].map((m) => [m[1], {
    text: /(?:^|[;\s])color: var\((--[a-z0-9-]+)\)/.exec(m[2])?.[1] ?? null,
    fill: /background: var\((--[a-z0-9-]+)\)/.exec(m[2])?.[1] ?? null,
    edge: /border(?:-color)?: [^;]*var\((--[a-z0-9-]+)\)/.exec(m[2])?.[1] ?? null,
  }]));
  const STATES = ['on', 'off', 'name-only', 'user-invocable-only', 'unset', 'inherit'];

  test('(+) every state has its own rule with a text token, and no two states share the same text, fill and edge', () => {
    assert.deepEqual(Object.keys(RULE).sort(), [...STATES].sort());
    for (const st of STATES) assert.ok(RULE[st].text, `${st} has a text colour`);
    const looks = STATES.map((st) => `${RULE[st].text}|${RULE[st].fill}|${RULE[st].edge}`);
    assert.equal(new Set(looks).size, STATES.length, looks.join(' '));
  });

  for (const name of Object.keys(THEME)) {
    // A chip with no fill (Off) sits on the menu button (transparent: the dialog's --surface or the Settings page's --bg; --surface-3 on
    // hover) or on a menu item (--surface; --surface-2 on hover). Its text must read on all four; its dashed edge is 3:1 at rest (design 6.6).
    test(`(+) contrast (${name}): each chip's text is 4.5:1 on its fill, or on every ground it sits on when it has none; Off's dashed edge is 3:1 at rest`, () => {
      const v = THEME[name];
      for (const st of STATES) {
        const grounds = RULE[st].fill ? [v[RULE[st].fill]] : [v['--surface'], v['--bg'], v['--surface-2'], v['--surface-3']];
        for (const g of grounds) assert.ok(ratio(v[RULE[st].text], g) >= 4.5, `${st} on ${g}: ${ratio(v[RULE[st].text], g).toFixed(2)}`);
      }
      for (const g of [v['--surface'], v['--bg']]) assert.ok(ratio(v[RULE.off.edge], g) >= 3, `off edge on ${g}: ${ratio(v[RULE.off.edge], g).toFixed(2)}`);
    });

    test(`(+) distinct (${name}): the five skill state colours (On, Off, Name only, Slash only, Not set) are at least 0.05 apart in OKLab`, () => {
      const v = THEME[name];
      const five = ['on', 'off', 'name-only', 'user-invocable-only', 'unset'];
      for (let i = 0; i < five.length; i++) {
        for (let j = i + 1; j < five.length; j++) {
          const [a, b] = [v[RULE[five[i]].text], v[RULE[five[j]].text]];
          assert.ok(dE(a, b) >= 0.05, `${five[i]} ${a} / ${five[j]} ${b}: ${dE(a, b).toFixed(3)}`);
        }
      }
    });
  }
});

// ---- Settings: defaults only; the Save bar shows on a real change -------------------------------------------------------------

function settingsRig({ settings, put = { status: 200 }, templates = ['mine.md'], putHold = false } = {}) {
  const base = {
    ui: { theme: 'system', singleKeyShortcuts: true }, models: { orchestrator: 'opus', reasoner: 'opus', builder: 'claude-sonnet-5-5', scout: 'haiku' },
    remoteControl: { enabled: false, prefix: '' }, permissionMode: 'default', panePlacement: 'beside', limits: { maxAgents: 3 },
    rules: { localTemplate: null }, perProject: {}, compaction: { enabled: true, pct: 80, window: 400000 },
  };
  const radios = {
    theme: ['system', 'light', 'dark'].map((v) => Object.assign(new El('input'), { value: v })),
    perm: ['default', 'manual', 'acceptEdits', 'plan', 'auto', 'dontAsk'].map((v) => Object.assign(new El('input'), { value: v })),
    place: ['beside', 'under-last'].map((v) => Object.assign(new El('input'), { value: v })),
    fit: ['auto', 'fill', 'terminal', 'off'].map((v) => Object.assign(new El('input'), { value: v })), // 0.5.4 P2: settings.js reads the Fit mode group
  };
  const nodes = new Map();
  const node = (sel) => {
    if (!nodes.has(sel)) {
      const n = new El(sel.startsWith('#set-model') && !sel.endsWith('-custom') ? 'select' : sel === '#set-tpl' ? 'select' : 'input');
      const page = sel.startsWith('#') ? SET_PAGE_OF[sel.slice(1)] : undefined; // 0.6.0 (PSUX): the page this field sits on
      n.closest = (q) => (q === '.set-sec' && page ? node(`#s-${page}`) : null);
      nodes.set(sel, n);
    }
    return nodes.get(sel);
  };
  const calls = [];
  const announced = [];
  const toasts = [];
  const renders = [];
  const release = { fn: null };
  const state = { settings: { ...base, ...settings }, models: [{ id: 'claude-sonnet-5-5', label: 'Sonnet 5.5', group: 'latest' }, { id: 'opus', label: 'Opus', group: 'alias' }, { id: 'haiku', label: 'Haiku', group: 'alias' }], projects: [PROJECT] };
  const hooks = {};
  // 0.6.0 (PSUX): the section list beside the form switches the page; a switch replaces this entry's address and keeps its Back stamp
  const links = SET_LINKS.map(([sec, name]) => { const a = new El('a'); a.setAttribute('data-sec', sec); a.append(new El('span', name)); return a; });
  const stamp = { nika: 1, back: null };
  const replaced = [];
  // 0.6.0 (LC): settings.js also listens for the press on the document; the press is tested in test/settings-pages.test.js
  const doc = { title: '', getElementById: (id) => (HTML.includes(`id="${id}"`) ? node(`#${id}`) : null), addEventListener: () => {} };
  const menuList = Object.assign(new El('ul'), { children: [] }); // 0.6.0 (PSUX): the narrow menu's item list, refilled in place
  const $ = (sel, root) => {
    const m = /^input\[name="(\w+)"\]:checked$/.exec(sel);
    if (m) return radios[m[1]].find((r) => r.checked) ?? null;
    if (sel === '[aria-invalid="true"]') return [...nodes.values()].find((n) => n.attrs['aria-invalid'] === 'true' && (!root || n.closest('.set-sec') === root)) ?? null;
    if (sel === 'h2' && root) return (root.heading ??= new El('h2'));
    if (sel === '.menu') return menuList;
    return node(sel);
  };
  const $$ = (sel) => {
    if (sel === '.set-index a[data-sec]') return links;
    const m = /^input\[name="(\w+)"\]$/.exec(sel);
    return m ? radios[m[1]] : [];
  };
  const ctx = {
    h, icon, $, $$, state, hooks, CUSTOM, MODEL_ID, MODEL_HINT, fillModelSelect, compactPreview, JSON, Number, Promise, Object, Array, Set,
    document: doc, SETTINGS_SECTIONS, menuEl: () => new El('div'), history: { state: stamp, replaceState: (...a) => replaced.push(a) },
    RX: { agent: [/^[a-z0-9][a-z0-9-]{0,39}$/, 'x'], prefix: [/^(?:[a-z0-9][a-z0-9-]{0,19})?$/, 'Lowercase letters, digits and dashes, up to 20, starting with a letter or digit. Leave empty to use the project name.'] },
    toast: (msg) => toasts.push(msg), announce: (m) => announced.push(m), errText: (r) => r?.body?.message ?? 'x',
    fieldError: () => {}, syncRadioCards: () => {}, applyTheme: () => {}, render: (f) => renders.push(f),
    setBusy: (b, on, label) => { b.disabled = on; b.busy = on ? label : null; },
    loadSettings: async () => ({ status: 200 }), loadModels: async () => ({ status: 200 }),
    appFetch: async (url, opts = {}) => {
      const method = opts.method ?? 'GET';
      calls.push({ method, url, json: opts.json === undefined ? undefined : plain(opts.json) });
      if (method === 'GET' && url === '/api/app/templates') return { status: 200, body: { templates } };
      if (method === 'GET' && url === '/api/app/plugins/installed') return { status: 200, body: { plugins: INSTALLED } }; // 0.6.0 (PS, P2a): the Plugins and Skills sections
      if (method === 'GET' && url === '/api/app/skills') return { status: 200, body: { skills: SKILLS } };
      if (method === 'PUT' && url === '/api/app/settings/item') return { status: 200, body: { plugins: { ...DEFAULTS.plugins, [opts.json.name]: opts.json.state }, skills: DEFAULTS.skills } };
      if (method === 'PUT' && url === '/api/app/settings') {
        if (putHold) await new Promise((r) => { release.fn = r; });
        return { status: put.status, body: put.body ?? { ...state.settings, ...opts.json } };
      }
      throw new Error(`unexpected request ${method} ${url}`);
    },
  };
  const ps = psModule({ appFetch: ctx.appFetch, $ }); // 0.6.0 (PS, P2a): the real ps.js on the same fetch
  Object.assign(ctx, { createPanel: ps.createPanel, loadPanel: ps.loadPanel });
  node('#set-form'); node('#set-bar').hidden = true; node('#set-sum').hidden = true; node('#set-compact-err').hidden = true;
  const api = runModule('settings.js', ctx, '({ hooks })');
  return {
    api, ctx, node, radios, calls, announced, toasts, renders, release, state, links, stamp, replaced, doc,
    form: node('#set-form'),
    enter: async () => { await hooks.enterSettings(); },
    type: (sel, value) => { node(sel).value = value; node('#set-form').fire('input'); },
    pick: (name, value) => { for (const r of radios[name]) r.checked = r.value === value; node('#set-form').fire('change'); },
    submit: () => node('#set-form').fire('submit'),
    bar: () => node('#set-bar'),
  };
}

describe('Settings holds defaults only', () => {
  test('(\u2212) Settings sends no defaults: entering asks for the templates and, for the Plugins and Skills sections, the installed plugins and the skills; the PUT body has no defaults, plugins or perProject', async () => {
    const s = settingsRig({ settings: { perProject: { [KEY]: { plugins: [A] } }, defaults: DEFAULTS } });
    await s.enter();
    await settle();
    assert.deepEqual(s.calls.map((c) => `${c.method} ${c.url}`), ['GET /api/app/templates', 'GET /api/app/plugins/installed', 'GET /api/app/skills']);
    s.type('#set-max', '5');
    s.submit();
    await settle();
    const put = s.calls.find((c) => c.method === 'PUT');
    assert.deepEqual(Object.keys(put.json).sort(), ['attachments', 'compaction', 'fit', 'limits', 'models', 'panePlacement', 'permissionMode', 'remoteControl', 'rules', 'ui']); // 0.5.4 P2: fit is one more group
    assert.equal('defaults' in put.json, false);
    assert.equal('plugins' in put.json, false);
    assert.equal('perProject' in put.json, false);
    assert.equal(put.json.limits.maxAgents, 5);
  });


  test('(+) the Plugins and Skills sections sit after the Settings form, so the Save bar never counts their picks; each has a section link and its intro line', async () => {
    const start = HTML.indexOf('<form id="set-form"');
    const end = HTML.indexOf('</form>', start);
    assert.doesNotMatch(HTML.slice(start, end), /id="s-plugins"|id="s-skills"|ps-set-/);
    for (const sec of ['plugins', 'skills']) {
      const at = HTML.indexOf(`<section class="set-sec" id="s-${sec}" aria-labelledby="s-${sec}-h">`);
      assert.ok(at > end, `s-${sec} comes after the form`);
      assert.ok(HTML.indexOf(`<div id="ps-set-${sec}"></div>`, at) > at, `its host is inside s-${sec}`);
      assert.ok(HTML.includes(`<a href="#settings/${sec}" data-sec="${sec}">`), `the section list links to #settings/${sec}`);
    }
    // 0.6.0 (PSUX): the intro line of design 1 (owner 2026-12-01), once in each of the two sections
    assert.equal(HTML.split('<p>Defaults for every project. Each pick is saved at once and reaches a project when you apply rules there.</p>').length - 1, 2);
    assert.doesNotMatch(HTML, /Saved as soon as you pick\./);
    const s = settingsRig({ settings: { defaults: DEFAULTS } });
    await s.enter();
    await settle();
    assert.equal(keyRows(s.node('#ps-set-plugins')).length, 3);
    assert.equal(keyRows(s.node('#ps-set-skills')).length, 2, 'the plugin skill sits in a group, closed');
    assert.equal(keyRows(s.form).length, 0);
  });

  test('(+) one grid holds the whole page: the section list in column 1 and, in column 2, the narrow menu, the form and then the Plugins and Skills sections; the list ends with Rules template, Plugins and Skills; the Save bar is the screen\'s footer', () => {
    assert.equal(HTML.split('class="set-grid').length - 1, 1, 'one .set-grid on the Settings page, so its bottom padding comes once, after Skills');
    const cols = childrenAt(HTML, HTML.indexOf('<div class="set-grid">'));
    assert.deepEqual(cols.map((c) => c.tag), ['nav', 'div'], 'column 1 the index, column 2 one wrapper');
    assert.equal(cols[0].open, '<nav class="set-index" aria-label="Settings sections">');
    const main = childrenAt(HTML, cols[1].start);
    assert.deepEqual(main.map((c) => c.tag), ['div', 'form', 'section', 'section']);
    assert.equal(main[0].open, '<div class="set-secmenu" id="set-secmenu">', '0.6.0 (PSUX): the narrow menu comes first');
    assert.match(main[1].open, /^<form id="set-form"/);
    assert.match(main[2].open, /^<section class="set-sec" id="s-plugins"/);
    assert.match(main[3].open, /^<section class="set-sec" id="s-skills"/);
    const form = HTML.slice(main[1].start, main[1].end);
    assert.doesNotMatch(form, /class="set-index"|data-jump=|data-sec=/, 'the form does not hold the section list');
    assert.doesNotMatch(form, /id="set-bar"/, '0.6.0 (PSUX): the Save bar left the form');
    const screen = childrenAt(HTML, HTML.indexOf('<section class="screen" data-screen="settings"'));
    assert.deepEqual(screen.map((c) => c.tag), ['header', 'div', 'footer'], 'the bar is the screen\'s footer, outside the scroll area');
    assert.match(screen[1].open, /^<div class="scroll" id="set-scroll">$/);
    assert.match(screen[2].open, /^<footer class="savebar" id="set-bar" hidden>$/);
    assert.match(HTML.slice(screen[2].start, screen[2].end), /<button type="submit" form="set-form" class="btn primary" id="set-save">Save changes<\/button>/, 'Save still submits the form');
    const secs = [...HTML.slice(cols[0].start, cols[0].end).matchAll(/data-sec="([^"]+)"/g)].map((m) => m[1]);
    assert.deepEqual(secs.slice(-3), ['tpl', 'plugins', 'skills'], 'Rules template, then Plugins and Skills last');
    assert.doesNotMatch(APP_CSS, /\.set-ps\b/, 'no style of a second grid is left');
  });

  test('(+) a plain click on a section link shows its page: the entry\'s address is replaced with the Back stamp kept, the other pages hide, the title names it and its heading takes the focus', async () => {
    const s = settingsRig({ settings: { defaults: DEFAULTS } });
    await s.enter();
    await settle();
    for (const [id, name] of [['plugins', 'Plugins'], ['skills', 'Skills'], ['tpl', 'Rules template']]) {
      const e = s.links.find((a) => a.dataset.sec === id).fire('click', { button: 0 });
      assert.equal(e.defaultPrevented, true, 'no hash change, so no second entry');
      assert.equal(s.replaced.at(-1)[0], s.stamp, 'the same history.state object');
      assert.deepEqual(s.replaced.at(-1).slice(1), ['', `#settings/${id}`]);
      assert.equal(s.node(`#s-${id}`).hidden, false);
      assert.equal(s.node('#s-appearance').hidden, true);
      assert.equal(s.links.find((a) => a.dataset.sec === id).getAttribute('aria-current'), 'page');
      assert.equal(s.doc.title, `${name} \u00b7 Settings \u00b7 nika`);
      assert.equal(focused, s.node(`#s-${id}`).heading);
      assert.equal(s.node(`#s-${id}`).heading.tabIndex, -1);
    }
  });

  test('(\u2212) a middle or modifier click on a section link is left to the browser: nothing is replaced and the page stays', async () => {
    const s = settingsRig({ settings: { defaults: DEFAULTS } });
    await s.enter();
    await settle();
    const link = s.links.find((a) => a.dataset.sec === 'skills');
    for (const extra of [{ button: 1 }, { button: 0, metaKey: true }, { button: 0, ctrlKey: true }, { button: 0, shiftKey: true }, { button: 0, altKey: true }]) {
      const e = link.fire('click', extra);
      assert.equal(e.defaultPrevented, false, JSON.stringify(extra));
      assert.deepEqual(s.replaced, [], JSON.stringify(extra));
      assert.equal(s.node('#s-skills').hidden, true, JSON.stringify(extra));
    }
    link.fire('click', { button: 0 }); // control: the same link with a plain click switches
    assert.deepEqual(s.replaced.at(-1).slice(1), ['', '#settings/skills']);
  });

  test('(\u2212) a pick is saved at once with PUT /api/app/settings/item and is no unsaved change; a later Save still sends no defaults', async () => {
    const s = settingsRig({ settings: { defaults: DEFAULTS } });
    await s.enter();
    await settle();
    s.node('#ps-set-plugins').byFk(`ps-pick:plugin:${A}:off`).click();
    await settle();
    assert.deepEqual(s.calls.at(-1), { method: 'PUT', url: '/api/app/settings/item', json: { kind: 'plugin', name: A, state: 'off' } });
    assert.equal(s.bar().hidden, true, 'the Save bar stays hidden');
    assert.deepEqual(plain(s.state.settings.defaults), { plugins: { [A]: 'off' }, skills: DEFAULTS.skills });
    assert.equal(s.calls.filter((c) => c.url === '/api/app/settings').length, 0);
    s.type('#set-max', '5');
    assert.equal(s.bar().hidden, false);
    s.submit();
    await settle();
    const put = s.calls.find((c) => c.method === 'PUT' && c.url === '/api/app/settings');
    assert.equal('defaults' in put.json, false);
    assert.equal(put.json.limits.maxAgents, 5);
  });

  test('(+) a saved Settings page shows no unsaved changes: the bar is hidden after the first draw', async () => {
    const s = settingsRig({});
    await s.enter();
    assert.equal(s.bar().hidden, true);
  });
});

describe('Settings Save bar only on a real change', () => {
  test('(+) a change shows the bar and says so once; changing it back hides the bar again', async () => {
    const s = settingsRig({});
    await s.enter();
    s.type('#set-max', '5');
    assert.equal(s.bar().hidden, false);
    assert.deepEqual(s.announced, ['Unsaved changes. Save or discard them at the bottom.']);
    s.type('#set-max', '6');
    assert.deepEqual(s.announced.length, 1, 'still shown: no second announcement');
    s.type('#set-max', '3');
    assert.equal(s.bar().hidden, true, 'back to the saved value');
    s.pick('perm', 'plan');
    assert.equal(s.bar().hidden, false);
    s.pick('perm', 'default');
    assert.equal(s.bar().hidden, true);
    assert.equal(s.announced.length, 2, 'announced again for the second change');
  });

  test('(−) typing the value that is already saved, or only spaces around it, never shows the bar', async () => {
    const s = settingsRig({ settings: { remoteControl: { enabled: true, prefix: 'team' } } });
    await s.enter();
    s.type('#set-max', '3');
    s.type('#set-rc-prefix', 'team');
    s.type('#set-rc-prefix', '  team ');
    s.pick('theme', 'system');
    s.pick('perm', 'default');
    s.pick('place', 'beside');
    assert.equal(s.bar().hidden, true);
    assert.deepEqual(s.announced, []);
  });

  test('(+) every group counts: theme, key shortcuts, a model, Remote Control, mode, placement, limit, template', async () => {
    const edits = [
      (s) => s.pick('theme', 'dark'),
      (s) => { s.node('#set-singlekey').checked = false; s.form.fire('change'); },
      (s) => { s.node('#set-model-scout').value = 'opus'; s.form.fire('change'); },
      (s) => { s.node('#set-rc').checked = true; s.form.fire('change'); },
      (s) => s.type('#set-rc-prefix', 'x1'),
      (s) => s.pick('perm', 'auto'),
      (s) => s.pick('place', 'under-last'),
      (s) => s.type('#set-max', '8'),
      (s) => { s.node('#set-tpl').value = 'mine.md'; s.form.fire('change'); },
    ];
    for (const [i, edit] of edits.entries()) {
      const s = settingsRig({});
      await s.enter();
      edit(s);
      assert.equal(s.bar().hidden, false, `edit ${i}`);
    }
  });

  test('(+) Discard puts the saved values back, hides the bar, moves focus to the heading and says so', async () => {
    const s = settingsRig({});
    await s.enter();
    s.type('#set-max', '7');
    s.pick('theme', 'dark');
    s.node('#set-discard').click();
    assert.equal(String(s.node('#set-max').value), '3');
    assert.equal(s.radios.theme.find((r) => r.checked).value, 'system');
    assert.equal(s.bar().hidden, true);
    assert.equal(focused, s.node('#set-h'));
    assert.equal(s.announced.at(-1), 'Changes discarded.');
    s.type('#set-max', '3');
    assert.equal(s.bar().hidden, true, 'the snapshot is the discarded state');
  });

  test('(+) a saved change: the PUT carries formValue, Save says "Saving…" and Discard is off meanwhile; on 200 the toast shows, the bar hides and focus goes to the heading', async () => {
    const s = settingsRig({ putHold: true });
    await s.enter();
    s.type('#set-max', '4');
    s.submit();
    await settle();
    assert.equal(s.node('#set-save').busy, 'Saving…');
    assert.equal(s.node('#set-discard').disabled, true);
    s.release.fn();
    await settle();
    assert.deepEqual(s.toasts, ['Settings saved']);
    assert.equal(s.bar().hidden, true, 'the saved state is the new snapshot');
    assert.equal(s.node('#set-save').disabled, false);
    assert.equal(s.node('#set-discard').disabled, false);
    assert.equal(focused, s.node('#set-h'));
    assert.deepEqual(s.renders, [true]);
    s.type('#set-max', '4');
    assert.equal(s.bar().hidden, true);
  });

  test('(−) a refused save keeps the bar, shows the summary and focuses it; the edit is still there', async () => {
    const s = settingsRig({ put: { status: 400, body: { message: 'limits.maxAgents must be 1 to 8' } } });
    await s.enter();
    s.type('#set-max', '4');
    s.submit();
    await settle();
    assert.equal(s.bar().hidden, false);
    assert.equal(s.node('#set-sum-text').textContent, 'limits.maxAgents must be 1 to 8');
    assert.equal(s.node('#set-sum').hidden, false);
    assert.equal(focused, s.node('#set-sum'));
    assert.equal(s.node('#set-max').value, '4');
    assert.equal(s.node('#set-save').disabled, false);
    assert.deepEqual(s.toasts, []);
  });

  test('(−) with the bar hidden a submit (Enter in a field) sends nothing', async () => {
    const s = settingsRig({});
    await s.enter();
    const e = s.submit();
    await settle();
    assert.equal(e.defaultPrevented, true, 'the form never navigates');
    assert.deepEqual(s.calls.filter((c) => c.method === 'PUT'), []);
    s.type('#set-max', '4');
    s.type('#set-max', '3');
    s.submit();
    await settle();
    assert.deepEqual(s.calls.filter((c) => c.method === 'PUT'), [], 'changed and changed back is the same');
  });

  test('(−) a field that fails its check blocks the save and the bar stays', async () => {
    const s = settingsRig({});
    await s.enter();
    s.type('#set-max', '99');
    s.submit();
    await settle();
    assert.deepEqual(s.calls.filter((c) => c.method === 'PUT'), []);
    assert.equal(s.bar().hidden, false);
  });
});

describe('Mod+Enter and Enter (app.js initKeys)', () => {
  const rig = ({ route = 'settings', barHidden = true, dialog = null } = {}) => {
    const app = read('app.js');
    const at = app.indexOf('function initKeys() {');
    const src = app.slice(at, app.indexOf('\n}\n', at) + 2);
    let handler;
    const save = new El('button');
    const clicks = [];
    save.click = () => clicks.push('set-save');
    const bar = new El('div');
    bar.hidden = barHidden;
    const dlgGo = new El('button');
    dlgGo.click = () => clicks.push('dialog-primary');
    const ctx = {
      isApp: true, MAC: false, state: { route: { name: route }, settings: {} }, hooks: {}, wantsHelp: () => false, wantsBack: () => false, isTextEntry: () => false,
      singleKey: () => true, location: {}, openKbd() {},
      $: (sel, root) => (sel === 'dialog[open]' ? dialog : sel === '#set-save' ? save : sel === '#set-bar' ? bar : sel === '.btn.primary:not(:disabled)' && root === dialog ? dlgGo : null),
      document: { activeElement: null, addEventListener: (type, fn) => { if (type === 'keydown') handler = fn; } },
    };
    vm.runInNewContext(`${src}\ninitKeys()`, ctx);
    return {
      clicks,
      press: (extra = {}) => {
        const e = { key: 'Enter', ctrlKey: true, metaKey: false, altKey: false, shiftKey: false, target: new El('input'), preventDefault() { this.prevented = true; }, ...extra };
        handler(e);
        return e;
      },
    };
  };

  test('(+) on Settings with unsaved changes Mod+Enter clicks Save', () => {
    const r = rig({ barHidden: false });
    assert.equal(r.press().prevented, true);
    assert.deepEqual(r.clicks, ['set-save']);
  });

  test('(−) on Settings with the bar hidden Mod+Enter sends nothing', () => {
    const r = rig({ barHidden: true });
    r.press();
    assert.deepEqual(r.clicks, []);
  });

  test('(−) on other screens Mod+Enter does not reach Settings Save', () => {
    const r = rig({ route: 'dashboard', barHidden: false });
    r.press();
    assert.deepEqual(r.clicks, []);
  });

  test('(+) with a dialog open Mod+Enter presses the dialog\'s primary button (such as the Configure modal\'s Save), not Settings Save', () => {
    const r = rig({ route: 'project', barHidden: false, dialog: new El('dialog') });
    r.press();
    assert.deepEqual(r.clicks, ['dialog-primary']);
  });
});
