// 0.6.0 (PS, P2a): the plugin and skill lists and the Configure modal of one plugin or skill (#dlg-ps-item). One panel draws the two
// sections, Plugins and Skills, for one level: Settings (the defaults for every project, settings.js) or a project (its "Plugins and
// skills" dialog, project.js). A pick in a row's state switcher is saved at once (PUT .../item). App tier only: every request goes through
// appFetch(), and every server string (names, ids, descriptions, messages, SKILL.md) is set as text through h(); SKILL.md is only ever
// a textarea value and the diff's lines.
// 0.6.0 (PSUX, 2a): each list is one native table, sortable by column, paged, with a sticky filter bar and a Configure button on every
// row. ps-view.js decides everything (the filter, the sort, the page, the words); this file only draws it. The sort, the page, the page
// size, the filters and the groups' open state last for the panel's life and are never stored. Design: design-060-psux.md 2.2 to 2.13.
// 0.6.0 (PSUX, 2b): the State cell is a state switcher (a radio group of native radios, switcherEl), in the rows and in the details
// dialog. Every pick saves at once, everywhere (no Save in the details); a pointer pick sends now, an arrow pick after 400 ms of quiet or
// when the focus leaves the group, one request at a time per item, and only the last pick's answer is applied (design 3.5 and 4).
// The words come from ps-view.js (EXPLAIN, explainLine, addsLine, skillFlags, savedLine). Design: design-060-psux.md 3 to 5.
import { appFetch } from './api.js';
import { h, icon, setDirtyCheck } from './dom.js';
import { $, errText, announce } from './ui.js';
import { diffEl, saveErrorText } from './save-view.js';
import {
  switchValues, explainLine, addsLine, skillFlags, longText, savedLine, stateChip, installChip, rowsView, rowChips, listEntries, entryMap,
  entriesByKeys, movesOnPick, pageEntries, pageNumbers, pageSize, firstIndex, pageOfIndex, PAGE_SIZES, showFilter, showPages, countsLine,
  showingText, filterNoteFor, sortColumns, dirWord, sortCaption, sortAnnounce, sortItems, sortButtonText, stateOptions, sourceOptions,
  listNotes, rangeText, rangeSr, pageAnnounce, READ_ONLY, NOT_FOUND,
} from './ps-view.js';

const UNREACHABLE = 'Could not reach the nika server.';
const LEGEND = { settings: 'Default for every project', project: 'In this project' };
const EMPTY = {
  plugins: 'No plugins installed yet. Install one in Claude Code with /plugin, then come back here.',
  skills: { settings: 'No skills found in your skills folder.', project: 'No skills found in your skills folder or this project.' },
  own: 'No skills of your own yet. Skills you add to your skills folder show here.',
};
const isObj = (v) => typeof v === 'object' && v !== null && !Array.isArray(v);
const mapOr = (v) => (isObj(v) ? v : {});
const ownOf = (map, key) => (isObj(map) && Object.hasOwn(map, key) ? map[key] : undefined); // never an inherited key such as constructor
const SEC = { plugin: 'plugins', skill: 'skills' };
const KIND = { plugins: 'plugin', skills: 'skill' };
const SECS = ['plugins', 'skills'];
const COL_CLASS = { name: 'col-name', market: 'col-mkt', source: 'col-src', state: 'col-state' };
const STALE = 'Rows stay in place until you press Update list.';
const PICK_MS = 400; // an arrow pick waits this long for the next arrow before it saves (design 3.5)
const PICK_KEYS = ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', ' ', 'Spacebar'];
let swCount = 0; // the radio groups' names: every group on the page has its own, so a row's group and the same item's group in details never share one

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

/* ---------- the panel: two lists for one level ---------- */

const newUi = () => ({
  sort: { col: 'name', dir: 'asc' }, page: 1, size: 10, filters: { query: '', state: '', source: '' },
  open: new Map(), stale: false, snap: null, timer: null,
});

/**
 * A panel for `level` ('settings' or 'project', with `project` { key, name }), drawn into `hosts.plugins` and `hosts.skills` (the
 * bodies of the two sections: each becomes a list host). `onSaved(body)` runs after every saved pick with the server's answer;
 * `onApply()` is the status line's Apply rules button (project level); `onCount(section, total)` tells a tab how many rows its list holds
 * (null while the list is not ready). Nothing is requested until loadPanel().
 */
export function createPanel({ level, project = null, hosts, onSaved = null, onApply = null, busyHost = null, onCount = null }) {
  const p = {
    level, project, onSaved, onApply, busyHost, onCount,
    phase: { plugins: 'loading', skills: 'loading' }, fail: { plugins: '', skills: '' },
    installed: [], skills: [], states: { plugins: {}, skills: {} }, effective: null,
    ui: { plugins: newUi(), skills: newUi() },
    saving: new Set(), fks: { plugins: new Map(), skills: new Map() }, seq: 0, swallow: false, el: {},
    // 0.6.0 (PSUX, 2b): `picks` the pick of each item that is waiting or on the way; `sw` the row switchers of the drawn page by item;
    // `gend` the plugin chip of each drawn group row by plugin id; `sig` what the drawn table holds (a pick redraws it only when that changes)
    picks: new Map(), sw: { plugins: new Map(), skills: new Map() }, gend: { plugins: new Map(), skills: new Map() }, sig: { plugins: '', skills: '' },
  };
  for (const sec of SECS) p.el[sec] = buildHost(p, sec, hosts[sec]);
  return p;
}

/** The data-fk registry of one list: a redraw gives the focus back to the control (found by its key) that had it. */
const reg = (p, sec, fk, node) => { p.fks[sec].set(fk, node); return node; };
/** A control of either list by its data-fk, or undefined. */
const fkGet = (p, fk) => p.fks.plugins.get(fk) ?? p.fks.skills.get(fk);
const focusedFk = (p, sec) => {
  const el = document.activeElement;
  for (const [fk, node] of p.fks[sec]) if (node === el) return fk;
  return null;
};

const resortBtn = (p, sec) => h('button', { type: 'button', class: 'btn link ps-resort', hidden: true, onclick: () => updateList(p, sec) }, icon('sort'), h('span', { text: 'Update list' }));

/** The Sort menu of the fold step: a button and a menu of `menuitemradio` items, one per column and direction (design 2.5). */
function sortMenuEl(p, sec) {
  const kind = KIND[sec];
  const id = `ps-sortmenu-${sec}-${p.level}`;
  const items = sortItems(kind).map((it) => {
    const fk = `ps-sortitem:${sec}:${it.col}:${it.dir}`;
    const mark = h('span', { class: 'menu-chk', 'aria-hidden': 'true' });
    const b = h('button', { type: 'button', role: 'menuitemradio', 'aria-checked': 'false', 'data-fk': fk, onclick: () => { setSort(p, sec, it.col, it.dir); p.el[sec].sortBtn.focus(); } },
      mark, h('span', { text: it.label }));
    return { ...it, b, mark, fk, li: h('li', { role: 'none' }, b) };
  });
  const menu = h('ul', { class: 'menu', id, role: 'menu', 'aria-label': 'Sort order', hidden: true, onkeydown: (ev) => menuKey(items.map((i) => i.b), ev) }, items.map((i) => i.li));
  const text = h('span', { class: 'ps-sorttext' });
  const btn = h('button', { type: 'button', class: 'btn ps-sortbtn', 'data-menu-btn': true, 'data-fk': `ps-sortbtn:${sec}`, 'aria-haspopup': 'menu', 'aria-expanded': 'false', 'aria-controls': id },
    icon('sort'), text, icon('chev'));
  return { wrap: h('div', { class: 'ps-sortctl' }, h('div', { class: 'menu-wrap' }, btn, menu)), btn, items, text };
}

/** Arrow keys, Home and End move between the items of the Sort menu. */
function menuKey(buttons, ev) {
  const at = buttons.indexOf(document.activeElement);
  const to = ev.key === 'ArrowDown' ? at + 1 : ev.key === 'ArrowUp' ? at - 1 : ev.key === 'Home' ? 0 : ev.key === 'End' ? buttons.length - 1 : null;
  if (to === null) return;
  ev.preventDefault();
  buttons[(to + buttons.length) % buttons.length].focus();
}

/**
 * The legend "What each state does" (design 3.3): the list's values, each as its chip and its explanation. It is made once with the
 * list host and is never drawn again, so a legend the user closed stays closed (and is the same node) after a sort, a filter or a page.
 */
function legendEl(p, kind) {
  const terms = switchValues(p.level, kind).flatMap((v) => [h('dt', null, stEl(v)), h('dd', { text: explainLine(p.level, kind, v.st, {}) })]);
  const k = h('details', { class: 'ps-key' }, h('summary', null, icon('chev'), h('span', { text: 'What each state does' })), h('dl', null, terms));
  k.open = true;
  return k;
}

function buildHost(p, sec, host) {
  const kind = KIND[sec];
  const e = { sec, kind, host };
  e.sum = h('p', { class: 'ps-sum' });
  e.sumrow = h('div', { class: 'ps-sumrow' }, e.sum); // the row a later slot (Install a plugin, New skill) joins on its right
  e.key = legendEl(p, kind);
  e.alert = h('div', { class: 'ps-alert', role: 'alert' }); // divs, always in the tree: empty means no text (tokens.css hides an empty p)
  e.status = h('div', { class: 'ps-status', role: 'status' });
  e.search = h('input', {
    type: 'search', 'data-fk': `ps-filter:${sec}`, placeholder: `Filter ${sec}`, autocomplete: 'off', spellcheck: 'false',
    oninput: () => setFilter(p, sec, { query: e.search.value }), onkeydown: (ev) => filterKey(p, sec, ev),
  });
  e.resort = resortBtn(p, sec);
  e.selState = h('select', { 'data-fk': `ps-state:${sec}`, onchange: () => setFilter(p, sec, { state: e.selState.value }) });
  e.selSource = h('select', { 'data-fk': `ps-source:${sec}`, onchange: () => setFilter(p, sec, { source: e.selSource.value }) });
  const sm = sortMenuEl(p, sec);
  Object.assign(e, { sortBtn: sm.btn, sortItems: sm.items, sortText: sm.text });
  e.filter = h('div', { class: 'ps-filter', role: 'search', hidden: true },
    h('div', { class: 'ps-qrow' }, h('label', { class: 'search ps-search' }, h('span', { class: 'sr-only', text: `Filter ${sec}` }), icon('search'), e.search), e.resort),
    h('label', { class: 'ps-sel' }, h('span', { class: 'sr-only', text: 'State' }), e.selState),
    h('label', { class: 'ps-sel' }, h('span', { class: 'sr-only', text: kind === 'plugin' ? 'Marketplace' : 'Source' }), e.selSource),
    sm.wrap);
  e.showing = h('span', { class: 'ps-showing' });
  e.clear = h('button', { type: 'button', class: 'btn link', 'data-fk': `ps-clear:${sec}`, text: 'Clear', hidden: true, onclick: () => clearFilters(p, sec) });
  e.resortMeta = resortBtn(p, sec);
  e.meta = h('div', { class: 'ps-meta', hidden: true }, e.showing, e.clear, e.resortMeta);
  e.list = h('div', { class: 'ps-list', 'aria-busy': 'true' });
  e.per = h('select', { 'data-fk': `ps-per:${sec}`, onchange: () => setSize(p, sec, e.per.value) }, PAGE_SIZES.map((n) => h('option', { value: String(n), text: String(n) })));
  e.range = h('p', { class: 'ps-range' });
  e.pgs = h('ul', { class: 'ps-pgs' });
  e.pages = h('nav', { class: 'ps-pages', 'aria-label': `${kind === 'plugin' ? 'Plugin' : 'Skill'} list pages`, hidden: true },
    h('label', { class: 'ps-per' }, h('span', { text: 'Per page' }), e.per), e.range, e.pgs);
  e.notes = h('ul', { class: 'ps-notes' });
  e.live = h('div', { class: 'sr-only ps-live', 'aria-live': 'polite', 'aria-atomic': 'true' });
  host.className = 'ps-host';
  host.setAttribute('data-kind', kind);
  host.setAttribute('data-level', p.level);
  host.replaceChildren(e.sumrow, e.key, e.alert, e.status, e.filter, e.meta, e.list, e.pages, e.notes, e.live);
  return e;
}

/* ---------- what a person does: filter, sort, page, Update list ---------- */

// Any change of the filters or the sort returns to page 1 and drops the stale cue; a page or size change keeps them (design 2.12).
function reset(p, sec) {
  const ui = p.ui[sec];
  ui.page = 1;
  ui.stale = false;
}

function setFilter(p, sec, patch) {
  const ui = p.ui[sec];
  Object.assign(ui.filters, patch);
  reset(p, sec);
  drawList(p, sec);
  clearTimeout(ui.timer);
  ui.timer = setTimeout(() => announce(filterNoteFor(KIND[sec], viewOf(p, sec)[sec])), 400);
}

function clearFilters(p, sec) {
  p.ui[sec].filters = { query: '', state: '', source: '' };
  reset(p, sec);
  drawList(p, sec);
  p.fks[sec].get(`ps-filter:${sec}`)?.focus();
  announce(filterNoteFor(KIND[sec], viewOf(p, sec)[sec]));
}

/** Esc in a filter that has text clears it; with no text it is left to the page (Settings) or the dialog, which closes. */
function filterKey(p, sec, ev) {
  if (ev.key !== 'Escape' || !ev.target.value) return;
  ev.preventDefault();
  ev.stopPropagation();
  p.swallow = true; // a web view that still sends "cancel" for this Esc must not close the dialog
  setTimeout(() => { p.swallow = false; }, 0);
  ev.target.value = '';
  setFilter(p, sec, { query: '' });
}

/** A column's header (col only: the same column again reverses it) or the Sort menu (col and dir). */
function setSort(p, sec, col, dir) {
  const ui = p.ui[sec];
  ui.sort = { col, dir: dir ?? (ui.sort.col === col && ui.sort.dir === 'asc' ? 'desc' : 'asc') };
  reset(p, sec);
  drawList(p, sec);
  p.el[sec].live.textContent = sortAnnounce(KIND[sec], ui.sort);
}

function updateList(p, sec) {
  const ui = p.ui[sec];
  reset(p, sec);
  p.el[sec].status.replaceChildren();
  drawList(p, sec);
  (p.fks[sec].get(`ps-sort:${sec}:${ui.sort.col}`) ?? p.fks[sec].get(`ps-filter:${sec}`))?.focus();
  p.el[sec].live.textContent = 'List updated.';
}

function goPage(p, sec, n) {
  const e = p.el[sec];
  const ui = p.ui[sec];
  ui.page = n;
  drawList(p, sec);
  e.live.textContent = pageAnnounce(e.pg);
}

/** A page-size change keeps the entry that was first on screen visible. */
function setSize(p, sec, value) {
  const ui = p.ui[sec];
  const size = pageSize(value);
  ui.page = pageOfIndex(firstIndex(ui.page, ui.size), size);
  ui.size = size;
  drawList(p, sec);
  p.el[sec].live.textContent = pageAnnounce(p.el[sec].pg);
}

/**
 * Drops a panel whose dialog closed: a late answer draws nothing and its spoken filter notes are cancelled. 0.6.0 (PS, P2a).
 * 0.6.0 (PSUX, 2b): an arrow pick that still waits for its 400 ms is sent now, so closing never loses a pick.
 */
export function dropPanel(p) {
  p.seq += 1;
  for (const sec of SECS) {
    clearTimeout(p.ui[sec].timer);
    p.ui[sec].timer = null;
  }
  for (const r of [...p.picks.values()]) flush(p, r);
}

// rowsView takes one set of filters for both lists; the panel keeps one per list, so each list's view is made with its own
const viewOf = (p, sec) => rowsView({ level: p.level, installed: p.installed, skills: p.skills, states: p.states, effective: p.effective, filters: p.ui[sec].filters });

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

/**
 * Redraws both lists from the panel's data; the control that had the focus gets it back in its new place. `inPlace` (a saved pick):
 * a table that would hold the same rows keeps its nodes, so the focus never leaves the radio the user is on.
 */
export function drawPanel(p, inPlace = false) {
  for (const sec of SECS) drawList(p, sec, inPlace);
}

function loadFailEl(p, sec) {
  const what = sec === 'plugins' ? 'the plugins' : 'the skills';
  const retry = h('button', { type: 'button', class: 'btn', 'data-fk': `ps-retry:${sec}`, text: 'Retry', onclick: () => loadPanel(p, { states: p.states }) });
  reg(p, sec, `ps-retry:${sec}`, retry);
  return h('div', { class: 'alert', 'data-kind': 'danger', role: 'alert' }, icon('warn'), h('p', { text: `Could not load ${what}: ${p.fail[sec]}` }), retry);
}

/** Puts `options` into a select: [{ value, label, group }]; the value stays when it is still offered. */
function fillSelect(sel, options, value) {
  const groups = new Map();
  const out = [];
  for (const o of options) {
    const opt = h('option', { value: o.value, text: o.label });
    if (!o.group) out.push(opt);
    else {
      if (!groups.has(o.group)) {
        groups.set(o.group, h('optgroup', { label: o.group }));
        out.push(groups.get(o.group));
      }
      groups.get(o.group).append(opt);
    }
  }
  sel.replaceChildren(...out);
  sel.value = options.some((o) => o.value === value) ? value : '';
}

/**
 * One list, drawn from the panel's data: filter, then sort, then page (design 2.12). The filter bar, the Per page select and the
 * Sort menu stay in the page between draws (typing and the keyboard keep their place); the table and the pages are made again.
 */
function drawList(p, sec, inPlace = false) {
  const e = p.el[sec];
  const ui = p.ui[sec];
  const kind = e.kind;
  const had = focusedFk(p, sec);
  const phase = p.phase[sec];
  e.list.setAttribute('aria-busy', String(phase === 'loading'));
  if (phase !== 'ready') {
    p.fks[sec] = new Map();
    p.sw[sec] = new Map();
    p.gend[sec] = new Map();
    p.sig[sec] = '';
    e.key.hidden = true;
    for (const n of [e.filter, e.meta, e.pages]) n.hidden = true;
    e.sum.textContent = '';
    p.onCount?.(sec, null);
    e.notes.replaceChildren();
    e.list.replaceChildren(phase === 'loading' ? h('p', { class: 'muted', text: `Loading ${sec}\u2026` }) : loadFailEl(p, sec));
    if (had) p.fks[sec].get(had)?.focus();
    return;
  }
  const v = viewOf(p, sec);
  const level = p.level;
  const all = entryMap(v, kind);
  const totalRows = kind === 'plugin' ? v.plugins.rows.length : v.skills.counts.total;
  const bar = showFilter(totalRows);
  if (bar) e.host.removeAttribute('data-filter');
  else e.host.setAttribute('data-filter', 'off');
  e.sum.textContent = countsLine(level, kind, v);
  p.onCount?.(sec, totalRows);

  // the entries of this list: the filter and the sort, or, while the list is stale, the order it had before the pick
  let entries;
  if (ui.stale && ui.snap) entries = entriesByKeys(ui.snap, all);
  else {
    entries = listEntries(v, kind, ui.sort, level);
    ui.snap = entries.map((x) => x.key);
  }
  const pg = pageEntries(entries, ui.page, ui.size);
  ui.page = pg.page;
  e.pg = pg;

  // a saved pick that leaves the page with the same rows (and the same open groups) changes nothing the table holds but its switchers,
  // which the pick has already updated: the table keeps its nodes (design 3.5, item 4)
  const sig = tableSig(ui, totalRows, entries.length, pg.items);
  const keep = inPlace && sig === p.sig[sec];
  p.sig[sec] = sig;
  if (!keep) {
    p.fks[sec] = new Map();
    p.sw[sec] = new Map();
    p.gend[sec] = new Map();
  }
  e.key.hidden = totalRows === 0;
  drawBar(p, sec, v, bar);
  drawMeta(p, sec, v, bar);
  if (keep) syncGroups(p, sec, v);
  else {
    let body;
    if (totalRows === 0) body = h('p', { class: 'muted', text: kind === 'plugin' ? EMPTY.plugins : EMPTY.skills[level] ?? EMPTY.skills.project });
    else if (entries.length === 0) body = noMatchEl(p, sec, v);
    else body = tableEl(p, sec, v, pg.items);
    e.list.replaceChildren(body);
  }
  drawPages(p, sec, pg, all.size);
  drawNotes(p, sec, v, pg.items);
  if (had && !keep) p.fks[sec].get(had)?.focus();
}

const groupOpen = (ui, g) => (ui.open.has(g.plugin) ? ui.open.get(g.plugin) : g.hit);

/** What the drawn table holds, as one string: the page's rows, the open groups with the skills they show, and the sort that names the header. */
function tableSig(ui, totalRows, matches, items) {
  if (totalRows === 0 || matches === 0) return `none:${totalRows}:${matches}`;
  const parts = items.map((it) => (it.type === 'row' ? it.row.key : `${it.group.key}:${groupOpen(ui, it.group) ? it.group.rows.filter((r) => r.shown).map((r) => r.key).join(',') : '-'}`));
  return `${ui.sort.col}:${ui.sort.dir}|${parts.join('|')}`;
}

/** After a pick in place: each drawn group row says the state its plugin has now. */
function syncGroups(p, sec, v) {
  for (const g of v.pluginSkills.groups) p.gend[sec].get(g.plugin)?.replaceChildren(...gendKids(g));
}

function noMatchEl(p, sec, v) {
  const ui = p.ui[sec];
  const f = ui.filters;
  const word = KIND[sec];
  const bits = [];
  if (f.query.trim()) bits.push(`\u201c${f.query.trim()}\u201d`);
  const list = word === 'plugin' ? v.plugins : v.skills;
  const label = (opts) => opts.find((o) => o.value === f.state || o.value === f.source)?.label.replace(/\s*\(\d+\)$/, '');
  if (f.state) bits.push(`State: ${label(stateOptions(p.level, word, list.options.state)) ?? f.state}`);
  if (f.source) bits.push(`${word === 'plugin' ? 'Marketplace' : 'Source'}: ${label(sourceOptions(p.level, word, list.options.source, v.plugins.markets)) ?? f.source}`);
  const clear = h('button', { type: 'button', class: 'btn', 'data-fk': `ps-clearall:${sec}`, text: 'Clear filters', onclick: () => clearFilters(p, sec) });
  reg(p, sec, `ps-clearall:${sec}`, clear);
  return h('div', { class: 'ps-nomatch' }, h('p', { class: 'muted', text: `No ${word} matches ${bits.join(' with ') || 'the filters'}.` }), clear);
}

/** The filter bar: shown with more than 8 rows; its selects hold what each option would show; the Sort menu says the sort. */
function drawBar(p, sec, v, bar) {
  const e = p.el[sec];
  const ui = p.ui[sec];
  const kind = e.kind;
  e.filter.hidden = !bar;
  if (e.search.value !== ui.filters.query) e.search.value = ui.filters.query;
  const list = kind === 'plugin' ? v.plugins : v.skills;
  fillSelect(e.selState, stateOptions(p.level, kind, list.options.state), ui.filters.state);
  fillSelect(e.selSource, sourceOptions(p.level, kind, list.options.source, v.plugins.markets), ui.filters.source);
  e.sortText.textContent = sortButtonText(kind, ui.sort);
  for (const it of e.sortItems) {
    const on = it.col === ui.sort.col && it.dir === ui.sort.dir;
    it.b.setAttribute('aria-checked', String(on));
    it.mark.replaceChildren(...(on ? [icon('check')] : []));
  }
  e.resort.hidden = !(bar && ui.stale);
  for (const [fk, node] of [[`ps-filter:${sec}`, e.search], [`ps-state:${sec}`, e.selState], [`ps-source:${sec}`, e.selSource], [`ps-sortbtn:${sec}`, e.sortBtn], [`ps-resort:${sec}`, e.resort]]) reg(p, sec, fk, node);
  for (const it of e.sortItems) reg(p, sec, it.fk, it.b);
}

/** The meta line: "Showing 19 of 25" and Clear while a filter is set; Update list here when the list has no filter bar. */
function drawMeta(p, sec, v, bar) {
  const e = p.el[sec];
  const ui = p.ui[sec];
  const counts = (e.kind === 'plugin' ? v.plugins : v.skills).counts;
  const text = showingText(counts, ui.filters);
  e.showing.textContent = text;
  e.clear.hidden = text === '';
  e.resortMeta.hidden = !(!bar && ui.stale);
  e.meta.hidden = e.showing.textContent === '' && e.resortMeta.hidden;
  reg(p, sec, `ps-clear:${sec}`, e.clear);
  reg(p, sec, `ps-resort-meta:${sec}`, e.resortMeta);
}

function drawPages(p, sec, pg, total) {
  const e = p.el[sec];
  const ui = p.ui[sec];
  e.pages.hidden = !showPages(total);
  if (e.pages.hidden) return;
  e.per.value = String(ui.size);
  reg(p, sec, `ps-per:${sec}`, e.per);
  e.range.replaceChildren(h('span', { 'aria-hidden': 'true', text: rangeText(pg) }), h('span', { class: 'sr-only', text: rangeSr(pg, e.kind) }));
  const step = (fk, label, to, off) => reg(p, sec, fk, h('button', {
    type: 'button', class: 'btn icon ghost ps-step', 'data-fk': fk, 'aria-label': label, title: label, 'aria-disabled': off ? 'true' : null, onclick: () => { if (!off) goPage(p, sec, to); },
  }, icon('chev')));
  const num = (n) => reg(p, sec, `ps-pg:${sec}:${n}`, h('button', {
    type: 'button', class: 'btn ghost ps-pg', 'data-fk': `ps-pg:${sec}:${n}`, 'aria-label': `Page ${n}`, 'aria-current': n === pg.page ? 'page' : null, text: String(n), onclick: () => goPage(p, sec, n),
  }));
  const prev = step(`ps-prev:${sec}`, 'Previous page', pg.page - 1, pg.page <= 1);
  prev.className = 'btn icon ghost ps-step ps-prev';
  const next = step(`ps-next:${sec}`, 'Next page', pg.page + 1, pg.page >= pg.pages);
  next.className = 'btn icon ghost ps-step ps-next';
  e.pgs.replaceChildren(
    h('li', null, prev),
    ...pageNumbers(pg.page, pg.pages).map((n) => h('li', null, n === 0 ? h('span', { class: 'ps-gap', 'aria-hidden': 'true', text: '\u2026' }) : num(n))),
    h('li', null, next));
}

/** The footnotes: each sentence once, only while a row of its kind is on the page (design 2.3). */
function drawNotes(p, sec, v, items) {
  const e = p.el[sec];
  const rows = items.flatMap((it) => (it.type === 'row' ? [it.row] : []));
  const notes = listNotes(p.level, rows, e.kind === 'skill' && v.pluginSkills.hiddenByState);
  e.notes.replaceChildren(...notes.map((n) => h('li', null, icon(n.icon), h('b', { text: n.lead }), ' ', n.text)));
}

/* ---------- the table ---------- */

function tableEl(p, sec, v, items) {
  const e = p.el[sec];
  const ui = p.ui[sec];
  const kind = e.kind;
  const head = h('tr', null,
    sortColumns(kind).map(({ col, label }) => {
      const on = ui.sort.col === col;
      const fk = `ps-sort:${sec}:${col}`;
      const b = h('button', { type: 'button', class: 'ps-sort', 'data-fk': fk, 'data-dir': on ? ui.sort.dir : null, onclick: () => setSort(p, sec, col) },
        h('span', { text: label }), icon(on ? 'chev' : 'sort'), on ? h('span', { class: 'ps-dir', 'aria-hidden': 'true', text: dirWord(col, ui.sort.dir) }) : null);
      reg(p, sec, fk, b);
      return h('th', { scope: 'col', class: COL_CLASS[col], 'aria-sort': on ? (ui.sort.dir === 'desc' ? 'descending' : 'ascending') : null }, b);
    }),
    h('th', { scope: 'col', class: 'col-act' }, h('span', { class: 'sr-only', text: 'Configure' })));
  const rowItems = items.filter((it) => it.type === 'row');
  const groups = items.filter((it) => it.type === 'group').map((it) => it.group);
  const main = rowItems.map((it) => (kind === 'plugin' ? pluginTr(p, sec, it.row) : skillTr(p, sec, it.row)));
  if (kind === 'skill' && v.skills.rows.length === 0 && groups.length) main.push(h('tr', { class: 'ps-row ps-empty' }, h('td', { colspan: '4', class: 'muted', text: EMPTY.own })));
  const bodies = [h('tbody', { class: 'ps-main' }, main)];
  if (groups.length) {
    const ps = v.pluginSkills.rows;
    const n = ps.filter((r) => r.shown).length;
    bodies.push(h('tbody', { class: 'ps-sep' }, h('tr', { class: 'ps-band' }, h('th', { scope: 'rowgroup', colspan: '4' },
      h('b', { text: 'From plugins' }), ` ${n === ps.length ? n : `${n} of ${ps.length}`} \u00b7 Each follows its plugin.`))));
    for (const g of groups) bodies.push(groupBody(p, sec, g));
  }
  return h('table', { class: 'ps-table' }, h('caption', { class: 'sr-only', text: sortCaption(kind, ui.sort) }), h('thead', null, head), ...bodies);
}

/** A plugin skill group: its toggle row, and its skills while it is open (a filter that matches one opens it; a click lasts for the panel's life). */
function groupBody(p, sec, g) {
  const ui = p.ui[sec];
  const open = groupOpen(ui, g);
  const fk = `ps-tog:${g.plugin}`;
  const count = g.shown === g.total ? `${g.total} skill${g.total === 1 ? '' : 's'}` : `${g.shown} of ${g.total} skills`;
  const gend = h('span', { class: 'ps-gend' }, gendKids(g));
  p.gend[sec].set(g.plugin, gend);
  const tog = h('button', { type: 'button', class: 'ps-tog', 'data-fk': fk, 'aria-expanded': String(open), onclick: () => { ui.open.set(g.plugin, !open); drawList(p, sec); } },
    icon('chev'), h('span', { class: 'ps-nm', text: g.name }), h('span', { class: 'sr-only', text: ':' }), h('span', { class: 'ps-gcount', text: count }), gend);
  reg(p, sec, fk, tog);
  return h('tbody', { class: 'ps-plgrp', 'data-plugin': g.plugin }, h('tr', { class: 'ps-grprow' }, h('th', { scope: 'rowgroup', colspan: '4' }, tog)),
    ...(open ? g.rows.filter((r) => r.shown).map((r) => pluginSkillTr(p, sec, r)) : []));
}

/** A group row's end: "Follows its plugin" and the state its plugin has (the value Use Settings gives, when the plugin takes it). */
const gendKids = (g) => [h('span', { text: 'Follows its plugin' }), stEl(g.chip.result ?? g.chip)];

/** The Configure button of a row (design 2.13): a wrench, named "Configure <id or name>", the only way into the details. */
function configureEl(p, sec, row, kind, label) {
  const fk = `ps-cfg:${row.key}`;
  return reg(p, sec, fk, h('button', { type: 'button', class: 'btn icon ghost ps-cfg', 'data-fk': fk, 'aria-label': label, title: 'Configure', 'aria-haspopup': 'dialog', onclick: () => openItem(p, kind, row) }, icon('wrench')));
}

/**
 * The State cell's content: the row's switcher and, at a project, what Use Settings gives. Its radios are registered by data-fk, so a
 * redraw of the table gives the focus back to the radio that had it; the switcher itself is kept by item for the in-place update.
 */
function stateCellEl(p, sec, kind, name, row) {
  const own = ownOf(p.states[SEC[kind]], name);
  const rec = switcherEl(p, { kind, name, where: 'row', menuName: row.menuName ?? null, own, eff: ownOf(p.effective?.[SEC[kind]], name) });
  p.sw[sec].set(itemId(kind, name), rec);
  for (const input of rec.inputs.values()) reg(p, sec, input.getAttribute('data-fk'), input);
  return rec.nodes;
}

// 0.6.0 (PS, P2AF): a user or project skill is named by its folder (the key Claude's skillOverrides matches); `menuName` is the
// frontmatter name when it differs and the / menu lists it, so a row (and the details head) says it on a muted line of its own.
const menuMark = (row) => (row.menuName ? h('span', { class: 'ps-mn muted' }, h('span', { class: 'sr-only', text: 'in the / menu as ' }), `/${row.menuName}`) : null);
const descEl = (row) => (row.description ? h('span', { class: 'ps-desc', title: row.description, text: row.description }) : null);

function pluginTr(p, sec, r) {
  return h('tr', { class: 'ps-row', 'data-key': r.key },
    h('th', { scope: 'row', class: 'col-name' }, h('div', { class: 'ps-namecell' },
      h('span', { class: 'ps-nm', text: r.name }), h('span', { class: 'ps-chips' }, rowChips(r).map(placeEl)), h('span', { class: 'ps-fold muted', text: r.market ? `@${r.market}` : '' }))),
    h('td', { class: 'col-mkt', text: r.market }),
    h('td', { class: 'col-state' }, stateCellEl(p, sec, 'plugin', r.id, r)),
    h('td', { class: 'col-act' }, configureEl(p, sec, r, 'plugin', `Configure ${r.id}`)));
}

function sourceCell(p, r) {
  if (!r.found) return r.source.map(placeEl);
  return [r.sourceLabel, r.alsoYours && p.level === 'project' ? h('span', { class: 'muted', text: ' \u00b7 also yours' }) : null];
}

function skillTr(p, sec, r) {
  const readOnly = r.settable === false;
  return h('tr', { class: 'ps-row', 'data-key': r.key },
    h('th', { scope: 'row', class: 'col-name' }, h('div', { class: 'ps-namecell' },
      h('span', { class: 'ps-nm', text: r.name }), menuMark(r), descEl(r), h('span', { class: 'ps-fold muted' }, sourceCell(p, r)))),
    h('td', { class: 'col-src' }, sourceCell(p, r)),
    readOnly
      ? h('td', { class: 'col-state muted', text: "Can't be set" })
      : h('td', { class: 'col-state' }, stateCellEl(p, sec, 'skill', r.name, r)),
    h('td', { class: 'col-act' }, configureEl(p, sec, r, 'skill', `Configure ${r.name}`)));
}

/** A plugin's skill: no state of its own; it follows its plugin, whose id is its source. */
function pluginSkillTr(p, sec, r) {
  return h('tr', { class: 'ps-row ps-in', 'data-key': r.key },
    h('th', { scope: 'row', class: 'col-name' }, h('div', { class: 'ps-namecell' }, h('span', { class: 'ps-nm', text: r.name }), descEl(r), h('span', { class: 'ps-fold muted mono', text: r.plugin }))),
    h('td', { class: 'col-src mono', text: r.plugin }),
    h('td', { class: 'col-state muted', text: 'Follows plugin' }),
    h('td', { class: 'col-act' }, configureEl(p, sec, r, 'plugin-skill', `Configure ${r.name} from ${r.plugin}`)));
}

/* ---------- the state switcher (design 3.1) and the pick that saves at once (design 3.5 and 4) ---------- */

const itemId = (kind, name) => `${kind}:${name}`;
/** The name a saved line says: a plugin's id without its marketplace. */
const shortName = (kind, name) => (kind === 'plugin' && name.includes('@') ? name.slice(0, name.indexOf('@')) : name);
const spinEl = () => h('span', { class: 'spin', 'aria-hidden': 'true' });
/** The data-st a saved value has in its switcher: Not set / Use Settings is `null`. */
const stOfValue = (p, value) => (value === null ? (p.level === 'project' ? 'inherit' : 'unset') : value);

/** The item the open details dialog shows, when it is `kind` `name` of panel `p`. */
const openFor = (p, kind, name) => item.panel === p && item.sw !== null && item.sw.kind === kind && item.sw.name === name;

/** The switchers that show one item now: its row on the drawn page and the open details dialog. */
function switchersOf(p, kind, name) {
  const row = p.sw[SEC[kind]].get(itemId(kind, name));
  return [...(row ? [row] : []), ...(openFor(p, kind, name) ? [item.sw] : [])];
}

/**
 * One state switcher: a `radiogroup` of native radios, one label (segment) per value in the order of ps-view's switchValues() (design
 * 3.1). The radio covers its segment and is invisible, so a click anywhere on the segment picks it and the native focus and arrow keys
 * stay. `where` is 'row' or 'details'. It returns the record the pipeline keeps: `nodes` (what the cell holds), the radios and segments
 * by state, `sync()` (show the value the server holds), `show()` (the details' explanation) and `busy()` (the spinner). A pick made
 * with an arrow or Space is a key pick; any other is a pointer pick.
 */
function switcherEl(p, { kind, name, where, menuName = null, own, eff }) {
  const group = `ps-sw-${++swCount}`;
  const resId = `res-${group}`;
  const base = where === 'details' ? 'psi-sw' : `ps-sw:${kind}:${name}`;
  const rec = { kind, name, where, menuName, inputs: new Map(), segs: new Map(), res: null, explain: null, result: undefined, mode: 'pointer' };
  const segs = switchValues(p.level, kind).map((v) => {
    const input = h('input', {
      type: 'radio', name: group, value: v.value ?? '', 'data-fk': `${base}:${v.st}`,
      onkeydown: (ev) => { if (PICK_KEYS.includes(ev.key)) rec.mode = 'key'; },
      onpointerdown: () => { rec.mode = 'pointer'; },
      onchange: () => {
        const via = rec.mode;
        rec.mode = 'pointer';
        rec.show(v.st); // the details' explanation follows the pick at once
        pickState(p, kind, name, v.value, via);
      },
      onfocusout: (ev) => { if (![...rec.inputs.values()].includes(ev.relatedTarget)) flushItem(p, kind, name); }, // focus left the group
    });
    const ic = icon(v.icon);
    const lab = h('span', { class: 'ps-lab', 'data-text': v.label, text: v.label }); // ::after reserves the bold width
    const face = h('span', { class: 'ps-face' }, ic, lab);
    rec.inputs.set(v.st, input);
    rec.segs.set(v.st, { face, ic, lab, v, seg: h('label', { class: 'ps-seg', 'data-st': v.st }, input, face) });
    return rec.segs.get(v.st).seg;
  });
  rec.root = h('div', { class: 'ps-sw', role: 'radiogroup', 'aria-label': `State of ${name}` }, segs);
  if (p.level === 'project') {
    rec.res = h('span', { class: 'ps-res', id: resId });
    rec.inputs.get('inherit').setAttribute('aria-describedby', resId);
  }
  rec.nodes = rec.res ? [rec.root, rec.res] : [rec.root];
  rec.checked = () => [...rec.inputs].find(([, input]) => input.checked)?.[0] ?? null;
  rec.show = (st) => {
    if (!rec.explain) return;
    const o = rec.segs.get(st);
    rec.explain.textContent = o ? `${o.v.label}: ${explainLine(p.level, kind, st, { name: rec.menuName ?? name, result: st === 'inherit' ? rec.result : undefined })}` : '';
  };
  rec.sync = (value, eff2, menu = rec.menuName) => {
    rec.menuName = menu;
    const chip = stateChip(p.level, kind, value, eff2);
    rec.result = p.level === 'project' ? stateChip(p.level, kind, undefined, eff2).result : undefined;
    for (const [st, input] of rec.inputs) input.checked = st === chip.st;
    for (const [st, o] of rec.segs) o.seg.setAttribute('title', explainLine(p.level, kind, st, { name: menu ?? name, result: st === 'inherit' ? rec.result : undefined }));
    if (rec.res && rec.result) {
      rec.res.replaceChildren(h('span', { 'aria-hidden': 'true', text: '\u2192' }), h('span', { class: 'sr-only', text: 'Settings gives ' }), stEl(rec.result));
      rec.res.hidden = chip.st !== 'inherit'; // shown only while Use Settings is the picked value
    }
    rec.show(chip.st);
  };
  rec.busy = (on, st) => {
    if (on) rec.root.setAttribute('aria-busy', 'true');
    else rec.root.removeAttribute('aria-busy');
    for (const [s, o] of rec.segs) o.face.replaceChildren(on && s === st ? spinEl() : o.ic, o.lab);
  };
  rec.sync(own, eff);
  return rec;
}

/** The status and alert lines of a save: Saving..., the saved line (with Apply rules on a project's list) or the server's own text. */
function putLine(p, status, alert, line, applyFk) {
  if (line.error) {
    status.replaceChildren();
    alert.replaceChildren(icon('warn'), h('span', { text: line.error }));
    return;
  }
  alert.replaceChildren();
  if (line.saving) {
    status.replaceChildren(h('span', { text: 'Saving\u2026' }));
    return;
  }
  const text = h('span', { text: `${line.saved}${line.stale ? ` ${STALE}` : ''}` });
  if (!applyFk || p.level !== 'project') status.replaceChildren(text);
  else status.replaceChildren(text, ' ', h('button', { type: 'button', class: 'btn link', 'data-fk': applyFk, text: 'Apply rules\u2026', onclick: () => p.onApply?.() }));
}

/** A save's line, in the section's status and alert lines and, for the item the details dialog shows, in the dialog too. */
function say(p, kind, name, line) {
  const e = p.el[SEC[kind]];
  putLine(p, e.status, e.alert, line, `ps-apply:${SEC[kind]}`);
  if (openFor(p, kind, name) && item.live) putLine(p, item.live.status, item.live.alert, line, null);
}

const itemUrl = (p) => (p.level === 'project' ? `/api/app/projects/${encodeURIComponent(p.project.key)}/item` : '/api/app/settings/item');

/** The saved states (and, at a project, what they give) from a PUT answer. */
function take(p, body) {
  p.states = { plugins: mapOr(body.plugins), skills: mapOr(body.skills) };
  if (p.level === 'project' && isObj(body.effective)) p.effective = body.effective;
}

/**
 * A pick: `value` is the state to save (null: Not set / Use Settings). A key pick (an arrow) waits 400 ms for the next one; any other pick
 * saves now. One request runs at a time per item, and a pick made while it runs is sent after it; only the last pick's answer is applied
 * (design 3.5). Resolves with the answer of the request it sent, or null when it sent none.
 */
export function pickState(p, kind, name, value, via = 'pointer') {
  if (!SEC[kind]) return Promise.resolve(null);
  const id = itemId(kind, name);
  if (!p.picks.has(id)) p.picks.set(id, { kind, name, want: null, has: false, timer: null, busy: false, held: null });
  const r = p.picks.get(id);
  r.want = value;
  r.has = true;
  clearTimeout(r.timer);
  r.timer = null;
  if (via === 'key') {
    r.timer = setTimeout(() => flush(p, r), PICK_MS);
    return Promise.resolve(null);
  }
  return flush(p, r);
}

/** Sends the waiting pick of one item now (the focus left its group). */
function flushItem(p, kind, name) {
  const r = p.picks.get(itemId(kind, name));
  if (r) flush(p, r);
}

async function flush(p, r) {
  clearTimeout(r.timer);
  r.timer = null;
  if (!r.has || r.busy) return null; // nothing waits, or the request that runs will come back here
  const { kind, name } = r;
  const sec = SEC[kind];
  const value = r.want;
  r.has = false;
  if (value === (ownOf(p.states[sec], name) ?? null)) { // the server already holds it: nothing to send, nothing to say
    const held = r.held;
    r.held = null;
    if (held) applyAnswer(p, r, held); // an older answer that was left unsaid says what was saved
    else syncItem(p, kind, name);
    return null;
  }
  const id = itemId(kind, name);
  r.busy = true;
  p.saving.add(id);
  working(p, r, true, value);
  let res = null;
  try {
    res = await appFetch(itemUrl(p), { method: 'PUT', json: { kind, name, state: value } });
  } catch {
    // handled below as "could not reach"
  }
  r.busy = false;
  p.saving.delete(id);
  working(p, r, false, value);
  const ok = res?.status === 200 && isObj(res.body);
  if (r.has) { // a newer pick is waiting: its answer decides, so this one only brings the saved data up to date
    if (ok) {
      take(p, res.body);
      r.held = res.body;
    }
    return r.timer ? res : flush(p, r);
  }
  r.held = null;
  if (ok) {
    applyAnswer(p, r, res.body);
    return res;
  }
  syncItem(p, kind, name); // the checked radio goes back to the server's value
  say(p, kind, name, { error: res ? errText(res) : UNREACHABLE });
  return res;
}

/** The request of one item starts or ends: the spinner, the Saving line and the dialogs that stay open until the answer (0.6.0, SF2). */
function working(p, r, on, value) {
  const st = stOfValue(p, value);
  for (const rec of switchersOf(p, r.kind, r.name)) rec.busy(on, st);
  if (on) say(p, r.kind, r.name, { saving: true });
  if (p.busyHost) {
    if (p.saving.size > 0) p.busyHost.dataset.busy = '1';
    else delete p.busyHost.dataset.busy;
  }
  if (on && openFor(p, r.kind, r.name)) {
    $('#dlg-ps-item').dataset.busy = '1';
    r.dlgBusy = true;
  } else if (!on && r.dlgBusy) { // also when the dialog closed meanwhile
    delete $('#dlg-ps-item').dataset.busy;
    r.dlgBusy = false;
  }
}

/** Shows the value the server holds in every switcher of an item (the row and the open details). */
function syncItem(p, kind, name, menu) {
  const sec = SEC[kind];
  for (const rec of switchersOf(p, kind, name)) rec.sync(ownOf(p.states[sec], name), ownOf(p.effective?.[sec], name), menu);
}

/**
 * The answer of the last pick: the switchers are updated in place (never drawn again, so the focus stays on the radio the user is on), the
 * lists redraw only what a pick changes, and the line says it. A pick never moves a row: under the State sort or with a State filter the
 * list keeps its rows where they are (and on their page) until Update list, and says so in its status line (0.6.0, PSUX).
 */
function applyAnswer(p, r, body) {
  const sec = SEC[r.kind];
  take(p, body);
  const ui = p.ui[sec];
  if (movesOnPick(ui.sort, ui.filters)) ui.stale = true;
  syncItem(p, r.kind, r.name);
  drawPanel(p, true);
  const chip = stateChip(p.level, r.kind, ownOf(p.states[sec], r.name), ownOf(p.effective?.[sec], r.name));
  say(p, r.kind, r.name, { saved: savedLine(p.level, shortName(r.kind, r.name), chip), stale: ui.stale });
  p.onSaved?.(body);
}

/* ---------- the details dialog (#dlg-ps-item): stacks on the page, the Settings drawer or the project dialog (design 5) ---------- */

// kind: 'plugin' | 'skill' | 'plugin-skill'. `opener` is the data-fk of the Configure button, which gets the focus back on close
// (the dialog has data-own-focus). `edit` holds the reviewed SKILL.md text and its hash between Review changes and Save. `editor` (0.6.0, DLG)
// is the open SKILL.md editor, `{ area, loaded }`: `loaded` is the text it was opened with, or the text saved last.
// 0.6.0 (PSUX, 2b): `sw` is the open state switcher and `live` its status and alert lines; `info` the skill's loaded header fields;
// `keep` the nodes of a skill's body that a redraw after a SKILL.md save keeps (the state block and the closed SKILL.md editor).
const item = { panel: null, kind: null, row: null, opener: null, seq: 0, edit: null, editor: null, wired: false, sw: null, live: null, info: null, keep: null };

const itemName = (kind, row) => (kind === 'plugin' ? row.id : row.name);
const stKind = (kind) => (kind === 'plugin' ? 'plugin' : 'skill');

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
    if (item.panel && item.row && item.kind !== 'plugin-skill' && !(item.kind === 'skill' && item.row.settable === false)) flushItem(item.panel, stKind(item.kind), itemName(item.kind, item.row)); // a waiting arrow pick is sent now
    item.edit = null;
    item.editor = null;
    item.sw = null;
    item.live = null;
    item.keep = null;
    if (item.panel) fkGet(item.panel, item.opener)?.focus();
  });
}

/** Opens the modal for one row and loads its details. It is shown with showModal() over whatever is open; nothing else is closed. */
export function openItem(p, kind, row) {
  const dlg = $('#dlg-ps-item');
  wireItem(dlg);
  Object.assign(item, { panel: p, kind, row, edit: null, editor: null, sw: null, live: null, info: null, keep: null, opener: `ps-cfg:${row.key}` });
  $('#psi-h').textContent = row.name;
  describeItem(kind, row);
  if (!dlg.open) dlg.showModal();
  $('#psi-h').focus();
  if (kind === 'skill' && row.settable === false) return showReadOnly(row); // nika has no details to read for a folder it cannot name
  return loadItem();
}

/** The modal's description (#psi-d): what it is, with the plugin's full id in mono or, for a skill, the name the / menu lists when it differs. */
function describeItem(kind, row) {
  const d = $('#psi-d');
  if (kind === 'plugin') d.replaceChildren('Plugin \u00b7 ', h('span', { class: 'mono', text: row.id }));
  else if (kind === 'plugin-skill') d.textContent = `Skill from ${row.plugin}`;
  else if (row.menuName) d.replaceChildren('Skill \u00b7 in the / menu as ', h('span', { class: 'mono', text: `/${row.menuName}` }));
  else d.textContent = 'Skill';
}

/**
 * 0.6.0 (PS, P2AU, LC-P2AF K3): after a SKILL.md save, a fresh listing of the skills gives the panel's rows and the open modal's head, facts,
 * flags and switcher words the skill's menuName and flags as the server lists them now (a changed `name:` shows at once; no line when the
 * / menu lists the folder). The SKILL.md editor is never drawn again. A failed listing leaves everything as it was; an answer that comes
 * after the panel loaded again (`p.seq`) never replaces the newer list, and one that comes after the modal closed or moved to another
 * item never reaches it.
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
  const fresh = viewOf(p, 'skills').skills.rows.find((x) => x.name === name);
  if (!fresh) return;
  item.row = fresh;
  describeItem('skill', fresh);
  syncItem(p, 'skill', name, fresh.menuName);
  if (item.info) $('#psi-body').replaceChildren(...skillNodes().filter(Boolean));
}

const factsEl = (...parts) => h('p', { class: 'ps-facts' }, parts);

/** The description (design 5.2.2): the whole text is in the page; past 4 lines or 280 characters it is cut, and Show more opens it. */
function descrEl(text) {
  if (typeof text !== 'string' || !text) return null;
  if (!longText(text)) return h('div', { class: 'ps-descr' }, h('span', { class: 'ps-text', text }));
  const block = h('div', { class: 'ps-descr ps-clamp' }, h('span', { class: 'ps-text', text }));
  const more = h('button', { type: 'button', class: 'btn link', 'aria-expanded': 'false', text: 'Show more' });
  more.addEventListener('click', () => {
    const open = more.getAttribute('aria-expanded') !== 'true';
    block.className = open ? 'ps-descr' : 'ps-descr ps-clamp';
    more.setAttribute('aria-expanded', String(open));
    more.textContent = open ? 'Show less' : 'Show more';
  });
  block.append(more);
  return block;
}

/** The details of a skill nika cannot set: what its row says, from the listing already on the page, and why it has no state. */
function showReadOnly(row) {
  const body = $('#psi-body');
  body.setAttribute('aria-busy', 'false');
  body.replaceChildren(
    ...[factsEl((row.source ?? []).map(placeEl)), descrEl(row.description), h('p', { class: 'help', text: `${READ_ONLY} Rename the folder to set it.` })].filter(Boolean));
  return Promise.resolve();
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
  item.sw = null;
  item.live = null;
  item.info = null;
  item.keep = null;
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

/**
 * The state block (design 5.2.3): where the choice applies, the item's switcher (its own radio group, saved at once like the row's) and the
 * picked value's explanation, then the lines that say the save. `kind` is 'plugin' or 'skill'.
 */
function stateBlock(kind) {
  const { panel: p, row } = item;
  const name = itemName(kind, row);
  const sec = SEC[kind];
  const rec = switcherEl(p, { kind, name, where: 'details', menuName: row.menuName ?? null, own: ownOf(p.states[sec], name), eff: ownOf(p.effective?.[sec], name) });
  rec.explain = h('p', { class: 'psi-explain' });
  rec.show(rec.checked());
  const status = h('div', { class: 'ps-status', role: 'status' });
  const alert = h('div', { class: 'ps-alert', role: 'alert' });
  item.sw = rec;
  item.live = { status, alert };
  return h('div', { class: 'psi-state' }, h('p', { class: 'psi-lab', text: LEGEND[p.level] ?? LEGEND.project }), h('div', { class: 'psi-sw' }, rec.nodes), rec.explain, liveEl(status, alert));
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

/** A plugin's body (design 5.2): facts, description, the state, what it adds, the warning, and the options and secret count when it has them. */
function pluginBody(info) {
  const { panel: p } = item;
  const c = mapOr(info.components);
  const options = Array.isArray(info.options) ? info.options.filter((o) => isObj(o) && typeof o.key === 'string') : [];
  const secret = Number.isInteger(info.sensitiveCount) && info.sensitiveCount > 0 ? info.sensitiveCount : 0;
  const where = installChip(info.installed, p.level);
  // the default places are words in the line; one that says it is not there (not installed, only in another project) is a chip
  const words = [typeof info.version === 'string' && info.version ? `Version ${info.version}` : null, typeof info.marketplace === 'string' && info.marketplace ? `from ${info.marketplace}` : null,
    ...where.filter((x) => !x.missing).map((x) => x.label)].filter(Boolean);
  const chips = where.filter((x) => x.missing).map(placeEl);
  return [
    factsEl(words.join(' \u00b7 '), words.length && chips.length ? ' \u00b7 ' : null, chips),
    descrEl(info.description),
    stateBlock('plugin'),
    h('p', { class: 'psi-adds' }, h('b', { text: 'What it adds:' }), ' ', addsLine(c), c.customPaths === true ? ' It may add more than listed here.' : null, info.manifest === false ? ' No manifest; counted from its folders.' : null),
    h('p', { class: 'limit ps-warn' }, icon('warn'), h('span', { text: 'Plugins run code on your computer (hooks, MCP servers).' })),
    options.length ? h('dl', { class: 'kv ps-opts' }, options.flatMap((o) => [h('dt', { class: 'mono', text: o.key }), h('dd', { text: optionLine(o) })])) : null,
    secret ? h('p', { class: 'help ps-secret' }, icon('eye-off'), h('span', { text: `${secret} secret option${secret === 1 ? ': set it' : 's: set them'} in Claude Code with /plugin.` })) : null,
  ];
}

function notInstalledBody() {
  return [
    factsEl(placeEl(installChip(null, item.panel.level)[0])),
    h('p', { class: 'help', text: 'nika keeps your choice so Apply can still write it. Pick Not set (or Use Settings) and the next Apply removes it.' }),
    stateBlock('plugin'),
  ];
}

/** A skill nika no longer finds (GET .../skills/info 404): its saved choice can still be reset; nothing to retry. 0.6.0 (PS, P2a). */
function notFoundBody() {
  const reset = item.panel.level === 'project' ? 'Use Settings' : 'Not set';
  return [
    factsEl(placeEl(NOT_FOUND())),
    h('p', { class: 'help', text: `Its saved choice stays until you set it to ${reset}.` }),
    stateBlock('skill'),
  ];
}

/** A skill's body (design 5.3): facts, description, the state, the flags that are not the default, the closed SKILL.md editor, the two-copies line. */
function skillBody(info) {
  const { kind } = item;
  item.info = info;
  const state = kind === 'plugin-skill' ? pluginSkillState() : stateBlock('skill');
  item.keep = { state, edit: Object.hasOwn(info, 'editable') ? editorEl(info) : null };
  return skillNodes();
}

/** The nodes of a skill's body from the row (the listing, as the page holds it now) and the loaded header fields; the state block and the editor are kept. */
function skillNodes() {
  const { row, info, keep } = item;
  const headers = Array.isArray(info.headers) ? info.headers.filter(isObj) : [];
  const hint = [...headers].sort((a, b) => (b.source === 'project') - (a.source === 'project')).map((x) => x.argumentHint).find((x) => typeof x === 'string' && x);
  const head = headers.find((x) => x.source === 'project') ?? headers[0];
  const flags = skillFlags(row);
  return [
    factsEl((row.source ?? []).map(placeEl), hint ? h('span', { class: 'ps-takes', text: `Takes: ${hint}` }) : null),
    descrEl(row.description || (typeof head?.description === 'string' ? head.description : '')),
    keep.state,
    flags.length ? h('ul', { class: 'psi-flags' }, flags.map((f) => h('li', null, icon(f.icon), h('span', { text: f.text })))) : null,
    keep.edit,
    row.alsoYours === true ? h('p', { class: 'psi-copy', text: "There is also a copy in your skills. This project's copy is the one Claude uses here." }) : null,
  ];
}

/** A plugin skill has no state of its own: its block says it follows its plugin and what the plugin is here. */
function pluginSkillState() {
  const { panel: p, row } = item;
  const own = ownOf(p.states.plugins, row.plugin);
  const chip = stateChip(p.level, 'plugin', own, ownOf(p.effective?.plugins, row.plugin));
  return h('div', { class: 'psi-state' }, h('p', { class: 'psi-explain', text: `Follows its plugin: ${row.plugin} is ${(chip.result ?? chip).label}${p.level === 'project' ? ' here' : ''}.` }));
}

/**
 * SKILL.md (design 5.3.5): a closed `details` with a chevron and "Edit SKILL.md"; inside, the text as a textarea value, Review changes (the
 * diff), then Save (SF preview and apply with the hash). It is made once per load and is never drawn again, so what the user typed stays.
 */
function editorEl(info) {
  const wrap = (...inside) => {
    const d = h('details', { class: 'psi-edit' }, h('summary', null, icon('chev'), h('span', { text: 'Edit SKILL.md' })), inside);
    d.open = false;
    return d;
  };
  if (info.editable !== true || typeof info.body !== 'string') {
    // the server's message is a whole sentence that already says where to edit it; the reason's sentence gets the hint
    const why = typeof info.message === 'string' && info.message ? info.message
      : `${saveErrorText({ body: { code: info.reason, message: 'nika cannot keep this file as it is.' } })} Edit it in your editor.`;
    return wrap(h('p', { class: 'ps-gone' }, icon('warn'), h('span', { text: why })));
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
  return wrap(area, h('div', { class: 'ps-save' }, review, save), out, liveEl(status, alert));
}
