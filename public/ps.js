// 0.6.0 (PS, P2a): the plugin and skill rows and the Configure modal of one plugin or skill (#dlg-ps-item). One panel draws the two
// sections, Plugins and Skills, for one level: Settings (the defaults for every project, settings.js) or a project (its "Plugins and
// skills" dialog, project.js). A pick in a row's state menu is saved at once (PUT .../item). App tier only: every request goes through
// appFetch(), and every server string (names, ids, descriptions, messages, SKILL.md) is set as text through h(); SKILL.md is only ever
// a textarea value and the diff's lines. Design: design-060-ps.md section 6.
import { appFetch } from './api.js';
import { h, icon, setDirtyCheck } from './dom.js';
import { $, menuEl, errText, announce } from './ui.js';
import { diffEl, saveErrorText } from './save-view.js';
import { stateItems, stateChip, installChip, rowsView, menuName, rowNote } from './ps-view.js';
import { countText, filterNote } from './plugin-view.js';

const FILTER_MIN = 8; // the plugin filter shows with more than this many rows (design 6.1)
const UNREACHABLE = 'Could not reach the nika server.';
const LEGEND = { settings: 'Default for every project', project: 'In this project' };
const EMPTY = {
  plugins: 'No plugins installed.',
  skills: { settings: 'No skills found in your skills folder.', project: 'No skills found in your skills folder or this project.' },
};
const isObj = (v) => typeof v === 'object' && v !== null && !Array.isArray(v);
const mapOr = (v) => (isObj(v) ? v : {});
const ownOf = (map, key) => (isObj(map) && Object.hasOwn(map, key) ? map[key] : undefined); // never an inherited key such as constructor
const yesNo = (b) => (b ? 'Yes' : 'No');
const SEC = { plugin: 'plugins', skill: 'skills' };

/* ---------- chips ---------- */

/** One state chip: `span.ps-st[data-st]` with its icon and its word, so the colour is never the only sign (design 6.6). */
function stEl(c) {
  return h('span', { class: 'ps-st', 'data-st': c.st }, icon(c.icon), h('span', { text: c.label }));
}

/** A state chip from ps-view stateChip(): an own state alone, or the "Use Settings" gear segment followed by the result's own chip. */
export function chipEl(chip) {
  if (!chip.result) return stEl(chip);
  return h('span', { class: 'ps-pair' }, stEl(chip), h('span', { class: 'sr-only', text: ' \u00b7 ' }), stEl(chip.result));
}

/** An install or source chip from ps-view installChip() or a row's `source`: `.chip`, dashed `.chip.missing` when it is not there. */
export function placeEl(c) {
  return h('span', { class: c.missing ? 'chip missing' : 'chip' }, icon(c.icon), h('span', { text: c.label }));
}

/* ---------- the panel: two sections of rows for one level ---------- */

/**
 * A panel for `level` ('settings' or 'project', with `project` { key, name }), drawn into `hosts.plugins` and `hosts.skills`
 * (the bodies of the two sections). `sub` is the heading element of the plugin skills' subheading (one below the section title).
 * `onSaved(body)` runs after every saved pick with the server's answer; `onApply()` is the status line's Apply rules button
 * (project level). Nothing is requested until loadPanel().
 */
export function createPanel({ level, project = null, hosts, sub = 'h3', onSaved = null, onApply = null, busyHost = null }) {
  const p = {
    level, project, sub, onSaved, onApply, busyHost,
    phase: { plugins: 'loading', skills: 'loading' }, fail: { plugins: '', skills: '' },
    installed: [], skills: [], states: { plugins: {}, skills: {} }, effective: null, query: '',
    saving: new Set(), fks: new Map(), seq: 0, timer: null, swallow: false, el: {},
  };
  for (const sec of ['plugins', 'skills']) {
    const e = {
      alert: h('div', { class: 'ps-alert', role: 'alert' }), // divs, always in the tree: empty means no text (tokens.css hides an empty p)
      status: h('div', { class: 'ps-status', role: 'status' }),
      list: h('div', { class: 'ps-list', 'aria-busy': 'true' }),
    };
    if (sec === 'plugins') {
      e.filter = h('input', {
        type: 'search', 'data-fk': 'ps-filter', placeholder: 'Filter plugins', autocomplete: 'off', spellcheck: 'false',
        oninput: () => setQuery(p, e.filter.value), onkeydown: (ev) => filterKey(p, ev),
      });
      e.search = h('label', { class: 'search ps-search', hidden: true }, h('span', { class: 'sr-only', text: 'Filter plugins' }), icon('search'), e.filter);
      e.count = h('p', { class: 'help ps-count' });
    }
    p.el[sec] = e;
    hosts[sec].replaceChildren(...(sec === 'plugins' ? [e.search, e.count] : []), e.alert, e.status, e.list);
  }
  return p;
}

function setQuery(p, value) {
  p.query = value;
  drawPanel(p);
  clearTimeout(p.timer);
  p.timer = setTimeout(() => announce(filterNote(view(p).plugins)), 400);
}

/** Esc in a filter that has text clears it; with no text it is left to the page (Settings) or the dialog, which closes. */
function filterKey(p, e) {
  if (e.key !== 'Escape' || !e.target.value) return;
  e.preventDefault();
  e.stopPropagation();
  p.swallow = true; // a web view that still sends "cancel" for this Esc must not close the dialog
  setTimeout(() => { p.swallow = false; }, 0);
  e.target.value = '';
  setQuery(p, '');
}

/** Drops a panel whose dialog closed: a late answer draws nothing and its spoken filter note is cancelled. 0.6.0 (PS, P2a). */
export function dropPanel(p) {
  p.seq += 1;
  clearTimeout(p.timer);
  p.timer = null;
}

const view = (p) => rowsView({ level: p.level, installed: p.installed, skills: p.skills, states: p.states, effective: p.effective, query: p.query });

/**
 * Asks for the installed plugins and the skills (and, for a project, its saved choices with their effective values) and draws them.
 * At Settings the saved defaults come in `states` (settings.js has them from GET /api/app/settings). Resolves with the project's
 * config answer (or null), so project.js can refresh its card.
 */
export async function loadPanel(p, { states } = {}) {
  const my = ++p.seq;
  p.phase = { plugins: 'loading', skills: 'loading' };
  drawPanel(p);
  const key = p.project ? encodeURIComponent(p.project.key) : null;
  const q = key ? `?project=${key}` : '';
  const get = (url) => appFetch(url).catch(() => null);
  const [plugins, skills, cfg] = await Promise.all([
    get(`/api/app/plugins/installed${q}`),
    get(`/api/app/skills${q}`),
    p.level === 'project' ? get(`/api/app/projects/${key}/config`) : null,
  ]);
  if (my !== p.seq) return null;
  const why = (r) => (r ? errText(r) : UNREACHABLE);
  let cfgFail = '';
  if (p.level === 'project') {
    if (cfg?.status === 200 && isObj(cfg.body)) {
      p.states = { plugins: mapOr(cfg.body.plugins), skills: mapOr(cfg.body.skills) };
      p.effective = mapOr(cfg.body.effective);
    } else cfgFail = why(cfg);
  } else p.states = { plugins: mapOr(states?.plugins), skills: mapOr(states?.skills) };
  // sec: the section; r: its listing's answer; field: the panel's copy and the answer's list
  for (const [sec, r, field] of [['plugins', plugins, 'installed'], ['skills', skills, 'skills']]) {
    const list = r?.status === 200 && Array.isArray(r.body?.[sec]) ? r.body[sec] : null;
    if (list && !cfgFail) p[field] = list;
    p.phase[sec] = list && !cfgFail ? 'ready' : 'error';
    p.fail[sec] = list && !cfgFail ? '' : cfgFail || why(r);
  }
  drawPanel(p);
  return cfg?.status === 200 ? cfg.body : null;
}

/** The data-fk of the panel control that has the focus, or null. */
function focusedFk(p) {
  const el = document.activeElement;
  for (const [fk, node] of p.fks) if (node === el) return fk;
  return null;
}

/** Redraws both lists from the panel's data; the control that had the focus gets it back in its new row. */
export function drawPanel(p) {
  const had = focusedFk(p);
  p.fks = new Map();
  const v = view(p);
  drawPlugins(p, v.plugins);
  drawSkills(p, v);
  if (had) p.fks.get(had)?.focus();
}

function loadFailEl(p, sec) {
  const what = sec === 'plugins' ? 'the plugins' : 'the skills';
  const retry = h('button', { type: 'button', class: 'btn', 'data-fk': `ps-retry:${sec}`, text: 'Retry', onclick: () => loadPanel(p, { states: p.states }) });
  p.fks.set(`ps-retry:${sec}`, retry);
  return h('div', { class: 'alert', 'data-kind': 'danger', role: 'alert' }, icon('warn'), h('p', { text: `Could not load ${what}: ${p.fail[sec]}` }), retry);
}

function drawPlugins(p, v) {
  const e = p.el.plugins;
  const phase = p.phase.plugins;
  const filtering = phase === 'ready' && v.counts.total > FILTER_MIN;
  e.search.hidden = !filtering;
  e.count.textContent = filtering ? countText(v, p.query) : '';
  e.list.setAttribute('aria-busy', String(phase === 'loading'));
  let body;
  if (phase === 'loading') body = h('p', { class: 'muted', text: 'Loading plugins\u2026' });
  else if (phase === 'error') body = loadFailEl(p, 'plugins');
  else if (v.rows.length === 0) body = h('p', { class: 'muted', text: EMPTY.plugins });
  else if (v.counts.shown === 0) body = h('p', { class: 'muted', text: `No plugin matches \u201c${p.query.trim()}\u201d.` });
  else body = h('ul', { class: 'ps-rows', 'aria-label': 'Plugins' }, v.rows.filter((r) => r.shown).map((r) => pluginRowEl(p, r)));
  e.list.replaceChildren(body);
}

function drawSkills(p, v) {
  const e = p.el.skills;
  const phase = p.phase.skills;
  e.list.setAttribute('aria-busy', String(phase === 'loading'));
  let body;
  if (phase === 'loading') body = [h('p', { class: 'muted', text: 'Loading skills\u2026' })];
  else if (phase === 'error') body = [loadFailEl(p, 'skills')];
  else if (v.skills.rows.length === 0 && v.pluginSkills.rows.length === 0) body = [h('p', { class: 'muted', text: EMPTY.skills[p.level] ?? EMPTY.skills.project })];
  else {
    body = [
      v.skills.rows.length ? h('ul', { class: 'ps-rows', 'aria-label': 'Skills' }, v.skills.rows.map((r) => skillRowEl(p, r))) : null,
      v.pluginSkills.rows.length ? [
        h(p.sub, { class: 'ps-sub', text: 'From plugins (follow their plugin)' }),
        h('ul', { class: 'ps-rows', 'aria-label': 'Skills from plugins' }, v.pluginSkills.rows.map((r) => pluginSkillRowEl(p, r))),
      ] : null,
    ];
  }
  e.list.replaceChildren(...body.flat().filter(Boolean));
}

/** The menu items of a row: Not set / Use Settings (with what it gives), then the kind's states; the current one is marked. */
function itemsFor(p, kind, name, own, eff) {
  return stateItems(p.level, kind).map((it, i) => {
    const chip = it.value === null ? stateChip(p.level, kind, null, eff) : stateChip(p.level, kind, it.value);
    return { text: chip.srText, content: chipEl(chip), current: it.value === own, group: i === 1, fk: `ps-pick:${kind}:${name}:${it.st}`, run: () => pickState(p, kind, name, it.value) };
  });
}

function noteEl(p, own) {
  const note = rowNote(p.level, own);
  if (!note) return null;
  return h('span', { class: own ? 'muted ps-note' : 'muted from-set', text: note });
}

function configureEl(p, fk, label, run) {
  const b = h('button', { type: 'button', class: 'btn icon ghost ps-cfg', 'data-fk': fk, 'aria-label': label, title: label, 'aria-haspopup': 'dialog', onclick: run }, icon('panel'));
  p.fks.set(fk, b);
  return b;
}

function stateMenuEl(p, kind, name, row, eff) {
  const fk = `ps-st:${kind}:${name}`;
  const wrap = menuEl(menuName(p.level, name, row.chip), itemsFor(p, kind, name, row.state, eff), fk, [chipEl(row.chip), icon('chev')]);
  p.fks.set(fk, wrap.firstElementChild);
  return wrap;
}

// A row is the name block and then one tail (the chips, the state and Configure). The name block always takes the whole first line and
// the tail sits under it, in every row, in Settings and the dialog alike (app.css .ps-row). 0.6.0 (PS, P2a; always stacked since P2AF,
// owner answer 2026-11-30).
const tailEl = (...parts) => h('span', { class: 'ps-tail' }, ...parts);

// 0.6.0 (PS, P2AF): a user or project skill is named by its folder (the key Claude's skillOverrides matches); `menuName` is the
// frontmatter name when it differs and the / menu lists it, so a row (and the Configure title) says it on a muted line of its own.
const menuLine = (row) => (row.menuName ? h('span', { class: 'muted ps-also', text: `In the / menu as /${row.menuName}` }) : null);
const READ_ONLY = 'nika can set a skill only when its folder name is plain letters, digits, dots, underscores and dashes, with no space or hidden character.';

function pluginRowEl(p, r) {
  return h('li', { class: 'ps-row', 'data-fk': `ps-row:plugin:${r.id}` },
    h('span', { class: 'ps-name mono' }, r.name, r.market ? h('span', { class: 'muted', text: `@${r.market}` }) : null),
    tailEl(
      h('span', { class: 'ps-chips' }, r.install.map(placeEl)),
      h('span', { class: 'ps-ctl' }, stateMenuEl(p, 'plugin', r.id, r, ownOf(p.effective?.plugins, r.id)), noteEl(p, r.state)),
      configureEl(p, `ps-cfg:plugin:${r.id}`, `Configure ${r.id}`, () => openItem(p, 'plugin', r))));
}

function skillRowEl(p, r) {
  const name = h('span', { class: 'ps-name mono' }, r.name, menuLine(r));
  if (r.settable === false) { // a folder nika cannot name: no state and no Configure (0.6.0, PS, P2AF)
    return h('li', { class: 'ps-row', 'data-fk': `ps-row:skill:${r.name}` }, name,
      tailEl(h('span', { class: 'ps-chips' }, r.source.map(placeEl)), h('span', { class: 'ps-ctl muted', text: READ_ONLY })));
  }
  return h('li', { class: 'ps-row', 'data-fk': `ps-row:skill:${r.name}` },
    name,
    tailEl(
      h('span', { class: 'ps-chips' }, r.source.map(placeEl)),
      h('span', { class: 'ps-ctl' }, stateMenuEl(p, 'skill', r.name, r, ownOf(p.effective?.skills, r.name)), noteEl(p, r.state)),
      configureEl(p, `ps-cfg:skill:${r.name}`, `Configure ${r.name}`, () => openItem(p, 'skill', r))));
}

/** A plugin's skill: read-only (no state menu); it follows its plugin, whose id is its source chip. */
function pluginSkillRowEl(p, r) {
  return h('li', { class: 'ps-row', 'data-fk': `ps-row:plugin-skill:${r.plugin}:${r.name}` },
    h('span', { class: 'ps-name mono', text: r.name }),
    tailEl(
      h('span', { class: 'ps-chips' }, r.source.map(placeEl)),
      h('span', { class: 'ps-ctl muted', text: 'Follows its plugin' }),
      configureEl(p, `ps-cfg:plugin-skill:${r.plugin}:${r.name}`, `Configure ${r.name} from ${r.plugin}`, () => openItem(p, 'plugin-skill', r))));
}

/** The section's live lines: "Saved." (with Apply rules on a project) in the status line, or the error in the alert line. */
function say(p, sec, error) {
  const e = p.el[sec];
  if (error) {
    e.status.replaceChildren();
    e.alert.replaceChildren(icon('warn'), h('span', { text: error }));
    return;
  }
  e.alert.replaceChildren();
  if (p.level !== 'project') {
    e.status.replaceChildren(h('span', { text: 'Saved.' }));
    return;
  }
  const apply = h('button', { type: 'button', class: 'btn link', 'data-fk': `ps-apply:${sec}`, text: 'Apply rules\u2026', onclick: () => p.onApply?.() });
  e.status.replaceChildren(h('span', { text: "Saved. Apply rules to write it into the project's files." }), ' ', apply);
}

const itemUrl = (p) => (p.level === 'project' ? `/api/app/projects/${encodeURIComponent(p.project.key)}/item` : '/api/app/settings/item');

/**
 * Saves one item's state (null: Not set / Use Settings) with PUT .../item and redraws; a refusal (the server's own text: 409
 * config-full, not-installed, skill-missing, plugin-skill, 400 invalid) or a lost connection goes to the section's alert line and the
 * old state stays. A second pick of the same item is ignored until the first answers. Resolves with the answer (null when none).
 */
export async function pickState(p, kind, name, value) {
  const id = `${kind}:${name}`;
  const sec = SEC[kind];
  if (!sec || p.saving.has(id)) return null;
  p.saving.add(id);
  if (p.busyHost) p.busyHost.dataset.busy = '1'; // the host dialog stays open until the pick is answered (0.6.0, SF2)
  let r = null;
  try {
    r = await appFetch(itemUrl(p), { method: 'PUT', json: { kind, name, state: value } });
  } catch {
    // handled below as "could not reach"
  }
  p.saving.delete(id);
  if (p.busyHost && p.saving.size === 0) delete p.busyHost.dataset.busy;
  if (r?.status !== 200 || !isObj(r.body)) {
    say(p, sec, r ? errText(r) : UNREACHABLE);
    return r;
  }
  p.states = { plugins: mapOr(r.body.plugins), skills: mapOr(r.body.skills) };
  if (p.level === 'project' && isObj(r.body.effective)) p.effective = r.body.effective;
  drawPanel(p);
  say(p, sec, null);
  p.onSaved?.(r.body);
  return r;
}

/* ---------- the Configure modal (#dlg-ps-item): stacks on the page, the Settings drawer or the project dialog ---------- */

// kind: 'plugin' | 'skill' | 'plugin-skill'. `opener` is the data-fk of the Configure button, which gets the focus back on close
// (the dialog has data-own-focus). `edit` holds the reviewed SKILL.md text and its hash between Review changes and Save. `editor` (0.6.0, DLG)
// is the open SKILL.md editor, `{ area, loaded }`: `loaded` is the text it was opened with, or the text saved last.
const item = { panel: null, kind: null, row: null, opener: null, seq: 0, edit: null, editor: null, wired: false };

const itemName = (kind, row) => (kind === 'plugin' ? row.id : row.name);

/** 0.6.0 (DLG): a click outside the modal asks first while the SKILL.md text in the editor differs from the text loaded (or saved last). */
function skillDirty() {
  return item.editor !== null && item.editor.area.value !== item.editor.loaded;
}

function wireItem(dlg) {
  if (item.wired) return;
  item.wired = true;
  setDirtyCheck(dlg, skillDirty);
  dlg.addEventListener('close', () => {
    item.seq += 1; // an answer still on the way is dropped
    item.edit = null;
    item.editor = null;
    item.panel?.fks.get(item.opener)?.focus();
  });
}

/** Opens the modal for one row and loads its details. It is shown with showModal() over whatever is open; nothing else is closed. */
export function openItem(p, kind, row) {
  const dlg = $('#dlg-ps-item');
  wireItem(dlg);
  const name = itemName(kind, row);
  Object.assign(item, { panel: p, kind, row, edit: null, editor: null, opener: kind === 'plugin-skill' ? `ps-cfg:plugin-skill:${row.plugin}:${row.name}` : `ps-cfg:${kind}:${name}` });
  $('#psi-h').textContent = name;
  describeItem(kind, row);
  if (!dlg.open) dlg.showModal();
  $('#psi-h').focus();
  return loadItem();
}

/** The modal's description (#psi-d): the kind, and for a skill with a menuName the muted "In the / menu as" line. */
function describeItem(kind, row) {
  $('#psi-d').textContent = kind === 'plugin' ? 'Plugin' : kind === 'plugin-skill' ? `Skill from ${row.plugin}` : 'Skill';
  // 0.6.0 (PS, P2AF): a text node ' ' between the two, so the dialog's description is read apart
  if (kind === 'skill' && row.menuName) $('#psi-d').replaceChildren(h('span', { text: 'Skill' }), ' ', menuLine(row));
}

/**
 * 0.6.0 (PS, P2AU, LC-P2AF K3): after a SKILL.md save, a fresh listing of the skills gives the panel's rows and the open modal's menu line
 * the skill's menuName as the server lists it now (a changed `name:` shows at once; no line when the / menu lists the folder). A failed
 * listing leaves both as they were; an answer that comes after the panel loaded again (`p.seq`) never replaces the newer list, and one that
 * comes after the modal closed or moved to another item never reaches it.
 */
async function refreshSkill(p, name) {
  const my = item.seq;
  const mine = p.seq;
  let r = null;
  try {
    r = await appFetch(`/api/app/skills?project=${encodeURIComponent(p.project.key)}`);
  } catch {
    return;
  }
  const list = r?.status === 200 && Array.isArray(r.body?.skills) ? r.body.skills : null;
  if (!list || mine !== p.seq) return;
  p.skills = list;
  drawPanel(p);
  if (my !== item.seq || item.panel !== p || item.kind !== 'skill' || item.row?.name !== name) return;
  const fresh = view(p).skills.rows.find((x) => x.name === name);
  if (!fresh) return;
  item.row = fresh;
  describeItem('skill', fresh);
}

function infoUrl() {
  const { panel: p, kind, row } = item;
  const q = new URLSearchParams();
  q.set('name', kind === 'plugin' ? row.id : row.name);
  if (p.level === 'project') q.set('project', p.project.key);
  if (kind === 'plugin-skill') q.set('plugin', row.plugin);
  return `/api/app/${kind === 'plugin' ? 'plugins' : 'skills'}/info?${q}`;
}

async function loadItem() {
  const my = ++item.seq;
  item.editor = null; // the body is drawn again: the editor of the last load is gone with it
  const body = $('#psi-body');
  body.setAttribute('aria-busy', 'true');
  body.replaceChildren(h('p', { class: 'muted', text: item.kind === 'plugin' ? 'Loading plugin details\u2026' : 'Loading skill details\u2026' }));
  let r = null;
  try {
    r = await appFetch(infoUrl());
  } catch {
    // shown as the load error
  }
  if (my !== item.seq) return;
  body.setAttribute('aria-busy', 'false');
  let nodes;
  if (r?.status === 200 && isObj(r.body)) nodes = item.kind === 'plugin' ? pluginBody(r.body) : skillBody(r.body);
  else if (item.kind === 'plugin' && r?.status === 404 && r.body?.error === 'not-installed') nodes = notInstalledBody();
  else if (item.kind === 'skill' && r?.status === 404) nodes = notFoundBody();
  else {
    const what = item.kind === 'plugin' ? "this plugin's" : "this skill's";
    nodes = [h('div', { class: 'alert', 'data-kind': 'danger', role: 'alert' }, icon('warn'),
      h('p', { text: `Could not read ${what} details: ${r ? errText(r) : UNREACHABLE}` }),
      h('button', { type: 'button', class: 'btn', 'data-fk': 'psi-retry', text: 'Retry', onclick: () => loadItem() }))];
  }
  body.replaceChildren(...nodes.flat().filter(Boolean));
}

const kvEl = (pairs) => h('dl', { class: 'kv' }, pairs.flatMap(([k, v]) => [h('dt', { text: k }), h('dd', { text: v })]));

/** The state radio group with Save (PUT .../item). `disabled`: a plugin skill's group, shown but off, with its sentence. */
function stateGroup(kind, { disabled = false } = {}) {
  const { panel: p, row } = item;
  const stKind = kind === 'plugin' ? 'plugin' : 'skill';
  const name = itemName(kind, row);
  const own = disabled ? undefined : ownOf(p.states[SEC[stKind]], name);
  const eff = ownOf(p.effective?.[SEC[stKind]], name);
  const inputs = [];
  const radios = stateItems(p.level, stKind).map((it) => {
    const chip = it.value === null ? stateChip(p.level, stKind, null, eff) : stateChip(p.level, stKind, it.value);
    const input = h('input', { type: 'radio', name: 'psi-state', value: it.value ?? '', 'data-fk': `psi-st:${it.st}`, checked: !disabled && (own ?? null) === it.value, disabled });
    inputs.push(input);
    return h('label', { class: 'check ps-radio' }, input, chipEl(chip)); // the chip's words are the radio's name, once
  });
  const status = h('div', { class: 'ps-status', role: 'status' });
  const alert = h('div', { class: 'ps-alert', role: 'alert' });
  const save = disabled ? null : h('button', {
    type: 'button', class: 'btn primary', 'data-fk': 'psi-save', text: 'Save',
    onclick: async () => {
      const picked = inputs.find((i) => i.checked);
      if (!picked) return;
      if (p.saving.has(`${stKind}:${name}`)) { // a pick of this item in its row is still on the way: pickState would send nothing
        alert.replaceChildren();
        status.replaceChildren(h('span', { text: 'Still saving\u2026 Press Save again when it is done.' }));
        return;
      }
      const dlg = $('#dlg-ps-item');
      save.disabled = true;
      dlg.dataset.busy = '1';
      status.replaceChildren();
      alert.replaceChildren();
      const r = await pickState(p, stKind, name, picked.value === '' ? null : picked.value);
      delete dlg.dataset.busy;
      save.disabled = false;
      if (r?.status === 200) status.replaceChildren(h('span', { text: 'Saved.' }));
      else alert.replaceChildren(icon('warn'), h('span', { text: r ? errText(r) : UNREACHABLE }));
    },
  });
  return h('fieldset', { class: 'ps-state', disabled },
    h('legend', { text: LEGEND[p.level] ?? LEGEND.project }),
    disabled ? h('p', { class: 'help', text: 'Follows its plugin. Claude ignores visibility settings for plugin skills.' }) : null,
    h('div', { class: 'ps-radios' }, radios),
    save ? h('div', { class: 'ps-save' }, save) : null, liveEl(status, alert));
}

/** The status and alert lines in one block, so in a grid an empty pair adds one gap, not two. 0.6.0 (PS, P2a). */
const liveEl = (status, alert) => h('div', { class: 'ps-live' }, status, alert);

function optionLine(o) {
  const parts = [];
  if (typeof o.title === 'string' && o.title) parts.push(o.title);
  if (typeof o.type === 'string') parts.push(o.type);
  if (Object.hasOwn(o, 'default')) parts.push(`default ${String(o.default)}`);
  if (o.required === true) parts.push('required');
  return parts.join(' \u00b7 ');
}

/** "What it adds", the warning, the state and the read-only options of a plugin (GET /api/app/plugins/info). */
function pluginBody(info) {
  const { panel: p } = item;
  const c = mapOr(info.components);
  const n = (v) => String(Number.isInteger(v) && v >= 0 ? v : 0);
  const options = Array.isArray(info.options) ? info.options.filter((o) => isObj(o) && typeof o.key === 'string') : [];
  const secret = Number.isInteger(info.sensitiveCount) && info.sensitiveCount > 0 ? info.sensitiveCount : 0;
  const meta = [typeof info.version === 'string' && info.version ? `Version ${info.version}` : null, typeof info.marketplace === 'string' && info.marketplace ? `from ${info.marketplace}` : null].filter(Boolean);
  return [
    h('div', { class: 'ps-head' },
      meta.length ? h('p', { class: 'help', text: meta.join(' \u00b7 ') }) : null,
      h('span', { class: 'ps-chips' }, installChip(info.installed, p.level).map(placeEl))),
    typeof info.description === 'string' && info.description ? h('p', { text: info.description }) : null,
    h('h3', { text: 'What it adds' }),
    kvEl([['Skills', n(c.skills)], ['Commands', n(c.commands)], ['Agents', n(c.agents)], ['Hooks', yesNo(c.hooks === true)], ['MCP servers', yesNo(c.mcpServers === true)], ['LSP servers', yesNo(c.lspServers === true)]]),
    c.customPaths === true ? h('p', { class: 'help', text: 'It may add more than listed here.' }) : null,
    info.manifest === false ? h('p', { class: 'help', text: 'No manifest; counted from its folders.' }) : null,
    h('p', { class: 'limit ps-warn' }, icon('warn'), h('span', { text: 'Plugins run code on your computer (hooks, MCP servers).' })),
    stateGroup('plugin'),
    h('h3', { text: 'Options' }),
    options.length ? h('dl', { class: 'kv ps-opts' }, options.flatMap((o) => [h('dt', { class: 'mono', text: o.key }), h('dd', { text: optionLine(o) })])) : null,
    secret ? h('p', { class: 'help ps-secret' }, icon('eye-off'), h('span', { text: `${secret} secret option${secret === 1 ? ': set it' : 's: set them'} in Claude Code with /plugin.` })) : null,
    !options.length && !secret ? h('p', { class: 'muted', text: 'No options.' }) : null,
  ];
}

function notInstalledBody() {
  return [
    h('p', { class: 'ps-gone' }, icon('warn'), h('span', { text: 'Not installed. Its saved choice stays until you set it to Not set / Use Settings.' })),
    stateGroup('plugin'),
  ];
}

/** A skill nika no longer finds (GET .../skills/info 404): its saved choice can still be reset; nothing to retry. 0.6.0 (PS, P2a). */
function notFoundBody() {
  const reset = item.panel.level === 'project' ? 'Use Settings' : 'Not set';
  return [
    h('p', { class: 'ps-gone' }, icon('warn'), h('span', { text: `Not found. Its saved choice stays until you set it to ${reset}.` })),
    stateGroup('skill'),
  ];
}

const SOURCE_WORD = { user: 'Yours', project: 'This project', plugin: 'From its plugin' };

/** A skill's header fields per source, its state, and for a project skill the SKILL.md editor (GET /api/app/skills/info). */
function skillBody(info) {
  const { kind, row } = item;
  const headers = Array.isArray(info.headers) ? info.headers.filter(isObj) : [];
  const fields = (hd) => kvEl([
    ['Description', typeof hd.description === 'string' && hd.description ? hd.description : '\u2013'],
    ...(typeof hd.argumentHint === 'string' && hd.argumentHint ? [['Argument hint', hd.argumentHint]] : []),
    ['Shown in the / menu', yesNo(hd.userInvocable !== false)],
    ['Claude may use it by itself', yesNo(hd.modelInvocable !== false)],
  ]);
  return [
    h('div', { class: 'ps-head' }, h('span', { class: 'ps-chips' }, (row.source ?? []).map(placeEl))),
    headers.flatMap((hd) => [headers.length > 1 ? h('h3', { text: SOURCE_WORD[hd.source] ?? 'Header' }) : null, fields(hd)]),
    stateGroup(kind, { disabled: kind === 'plugin-skill' }),
    Object.hasOwn(info, 'editable') ? editorEl(info) : null,
  ];
}

/** Edit SKILL.md: the text as a textarea value, Review changes (the diff), then Save (SF preview and apply with the hash). */
function editorEl(info) {
  if (info.editable !== true || typeof info.body !== 'string') {
    // the server's message is a whole sentence that already says where to edit it; the reason's sentence gets the hint
    const why = typeof info.message === 'string' && info.message ? info.message
      : `${saveErrorText({ body: { code: info.reason, message: 'nika cannot keep this file as it is.' } })} Edit it in your editor.`;
    return [h('h3', { text: 'Edit SKILL.md' }), h('p', { class: 'ps-gone' }, icon('warn'), h('span', { text: why }))];
  }
  const { panel: p, row } = item;
  const area = h('textarea', { class: 'ps-edit mono', 'data-fk': 'psi-text', 'aria-label': `SKILL.md of ${row.name}`, spellcheck: 'false', rows: '14' });
  area.value = info.body;
  const ed = { area, loaded: area.value }; // the browser's own copy: a CRLF file comes back with LF line ends
  item.editor = ed;
  const out = h('div', { class: 'ps-diff' });
  const status = h('div', { class: 'ps-status', role: 'status' });
  const alert = h('div', { class: 'ps-alert', role: 'alert' });
  const fail = (r) => { alert.replaceChildren(icon('warn'), h('span', { text: r ? saveErrorText(r) : UNREACHABLE })); };
  const url = (step) => `/api/app/projects/${encodeURIComponent(p.project.key)}/skills/${step}`;
  const busy = (on) => {
    const dlg = $('#dlg-ps-item');
    if (on) dlg.dataset.busy = '1';
    else delete dlg.dataset.busy;
    review.disabled = on;
    area.disabled = on;
  };
  const save = h('button', {
    type: 'button', class: 'btn primary', 'data-fk': 'psi-skill-save', text: 'Save', hidden: true,
    onclick: async () => {
      const edit = item.edit;
      if (!edit) return;
      busy(true);
      save.disabled = true;
      alert.replaceChildren();
      let r = null;
      try {
        r = await appFetch(url('apply'), { method: 'POST', json: { op: 'edit', name: row.name, text: edit.text, hash: edit.hash } });
      } catch {
        // shown as could not reach
      }
      busy(false);
      save.disabled = false;
      if (r?.status === 200 && Array.isArray(r.body?.written)) {
        ed.loaded = edit.text; // saved: the box holds what is on disk, so a click outside no longer asks
        item.edit = null;
        save.hidden = true;
        out.replaceChildren();
        status.replaceChildren(h('span', { text: r.body.written.length ? `Saved ${r.body.written.join(', ')}.` : 'Nothing to save.' }));
        if (r.body.written.length) await refreshSkill(p, row.name);
        return;
      }
      fail(r);
    },
  });
  const review = h('button', {
    type: 'button', class: 'btn', 'data-fk': 'psi-review', text: 'Review changes',
    onclick: async () => {
      const text = area.value; // exactly what is in the box: no trim, no clean()
      busy(true);
      alert.replaceChildren();
      status.replaceChildren();
      let r = null;
      try {
        r = await appFetch(url('preview'), { method: 'POST', json: { op: 'edit', name: row.name, text } });
      } catch {
        // shown as could not reach
      }
      busy(false);
      if (r?.status === 200 && Array.isArray(r.body?.files) && typeof r.body.hash === 'string') {
        const files = r.body.files.filter((f) => isObj(f) && typeof f.path === 'string');
        const changed = files.filter((f) => typeof f.diff === 'string' && f.diff);
        item.edit = changed.length ? { text, hash: r.body.hash } : null;
        out.replaceChildren(...(changed.length
          ? changed.flatMap((f) => [h('p', { class: 'help' }, h('code', { text: f.path })), diffEl(f.diff)])
          : [h('p', { class: 'muted', text: 'No changes.' })]));
        save.hidden = !changed.length;
        return;
      }
      item.edit = null;
      save.hidden = true;
      out.replaceChildren();
      fail(r);
    },
  });
  area.addEventListener('input', () => { // a changed text needs a new review
    item.edit = null;
    save.hidden = true;
    out.replaceChildren();
  });
  return [h('h3', { text: 'Edit SKILL.md' }), area, h('div', { class: 'ps-save' }, review, save), out, liveEl(status, alert)];
}
