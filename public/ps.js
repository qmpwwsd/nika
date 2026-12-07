// 0.6.0 (PS, P2a): the plugin and skill lists and the Configure modal of one plugin or skill (#dlg-ps-item). One panel draws the two
// sections, Plugins and Skills, for one level: Settings (the defaults for every project, settings.js) or a project (its "Plugins and
// skills" dialog, project.js). A pick in a row's state menu is saved at once (PUT .../item). App tier only: every request goes through
// appFetch(), and every server string (names, ids, descriptions, messages, SKILL.md) is set as text through h(); SKILL.md is only ever
// a textarea value and the diff's lines.
// 0.6.0 (PSUX, 2a): each list is one native table, sortable by column, paged, with a sticky filter bar and a Configure button on every
// row. ps-view.js decides everything (the filter, the sort, the page, the words); this file only draws it. The sort, the page, the page
// size, the filters and the groups' open state last for the panel's life and are never stored. Design: design-060-psux.md 2.2 to 2.13.
import { appFetch } from './api.js';
import { h, icon, setDirtyCheck } from './dom.js';
import { $, menuEl, errText, announce } from './ui.js';
import { diffEl, saveErrorText } from './save-view.js';
import {
  stateItems, stateChip, installChip, rowsView, menuName, rowNote, rowChips, listEntries, entryMap, entriesByKeys, movesOnPick, pageEntries,
  pageNumbers, pageSize, firstIndex, pageOfIndex, PAGE_SIZES, showFilter, showPages, countsLine, showingText, filterNoteFor, sortColumns,
  dirWord, sortCaption, sortAnnounce, sortItems, sortButtonText, stateOptions, sourceOptions, listNotes, rangeText, rangeSr, pageAnnounce, READ_ONLY,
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
const yesNo = (b) => (b ? 'Yes' : 'No');
const SEC = { plugin: 'plugins', skill: 'skills' };
const KIND = { plugins: 'plugin', skills: 'skill' };
const SECS = ['plugins', 'skills'];
const COL_CLASS = { name: 'col-name', market: 'col-mkt', source: 'col-src', state: 'col-state' };
const STALE = 'Rows stay in place until you press Update list.';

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

function buildHost(p, sec, host) {
  const kind = KIND[sec];
  const e = { sec, kind, host };
  e.sum = h('p', { class: 'ps-sum' });
  e.sumrow = h('div', { class: 'ps-sumrow' }, e.sum); // the row a later slot (Install a plugin, New skill) joins on its right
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
  host.replaceChildren(e.sumrow, e.alert, e.status, e.filter, e.meta, e.list, e.pages, e.notes, e.live);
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

/** Drops a panel whose dialog closed: a late answer draws nothing and its spoken filter notes are cancelled. 0.6.0 (PS, P2a). */
export function dropPanel(p) {
  p.seq += 1;
  for (const sec of SECS) {
    clearTimeout(p.ui[sec].timer);
    p.ui[sec].timer = null;
  }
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

/** Redraws both lists from the panel's data; the control that had the focus gets it back in its new place. */
export function drawPanel(p) {
  for (const sec of SECS) drawList(p, sec);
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
function drawList(p, sec) {
  const e = p.el[sec];
  const ui = p.ui[sec];
  const kind = e.kind;
  const had = focusedFk(p, sec);
  p.fks[sec] = new Map();
  const phase = p.phase[sec];
  e.list.setAttribute('aria-busy', String(phase === 'loading'));
  if (phase !== 'ready') {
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

  drawBar(p, sec, v, bar);
  drawMeta(p, sec, v, bar);
  let body;
  if (totalRows === 0) body = h('p', { class: 'muted', text: kind === 'plugin' ? EMPTY.plugins : EMPTY.skills[level] ?? EMPTY.skills.project });
  else if (entries.length === 0) body = noMatchEl(p, sec, v);
  else body = tableEl(p, sec, v, pg.items);
  e.list.replaceChildren(body);
  drawPages(p, sec, pg, all.size);
  drawNotes(p, sec, v, pg.items);
  if (had) p.fks[sec].get(had)?.focus();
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
  const open = ui.open.has(g.plugin) ? ui.open.get(g.plugin) : g.hit;
  const fk = `ps-tog:${g.plugin}`;
  const count = g.shown === g.total ? `${g.total} skill${g.total === 1 ? '' : 's'}` : `${g.shown} of ${g.total} skills`;
  const tog = h('button', { type: 'button', class: 'ps-tog', 'data-fk': fk, 'aria-expanded': String(open), onclick: () => { ui.open.set(g.plugin, !open); drawList(p, sec); } },
    icon('chev'), h('span', { class: 'ps-nm', text: g.name }), h('span', { class: 'sr-only', text: ':' }), h('span', { class: 'ps-gcount', text: count }),
    h('span', { class: 'ps-gend' }, h('span', { text: 'Follows its plugin' }), chipEl(g.chip)));
  reg(p, sec, fk, tog);
  return h('tbody', { class: 'ps-plgrp', 'data-plugin': g.plugin }, h('tr', { class: 'ps-grprow' }, h('th', { scope: 'rowgroup', colspan: '4' }, tog)),
    ...(open ? g.rows.filter((r) => r.shown).map((r) => pluginSkillTr(p, sec, r)) : []));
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

/** The Configure button of a row (design 2.13): a wrench, named "Configure <id or name>", the only way into the details. */
function configureEl(p, sec, row, kind, label) {
  const fk = `ps-cfg:${row.key}`;
  return reg(p, sec, fk, h('button', { type: 'button', class: 'btn icon ghost ps-cfg', 'data-fk': fk, 'aria-label': label, title: 'Configure', 'aria-haspopup': 'dialog', onclick: () => openItem(p, kind, row) }, icon('wrench')));
}

function stateMenuEl(p, sec, kind, name, row, eff) {
  const fk = `ps-st:${kind}:${name}`;
  const wrap = menuEl(menuName(p.level, name, row.chip), itemsFor(p, kind, name, row.state, eff), fk, [chipEl(row.chip), icon('chev')]);
  reg(p, sec, fk, wrap.firstElementChild);
  return wrap;
}

// 0.6.0 (PS, P2AF): a user or project skill is named by its folder (the key Claude's skillOverrides matches); `menuName` is the
// frontmatter name when it differs and the / menu lists it, so a row (and the Configure title) says it on a muted line of its own.
const menuLine = (row) => (row.menuName ? h('span', { class: 'muted ps-also', text: `In the / menu as /${row.menuName}` }) : null);
const menuMark = (row) => (row.menuName ? h('span', { class: 'ps-mn muted' }, h('span', { class: 'sr-only', text: 'in the / menu as ' }), `/${row.menuName}`) : null);
const descEl = (row) => (row.description ? h('span', { class: 'ps-desc', title: row.description, text: row.description }) : null);

function pluginTr(p, sec, r) {
  return h('tr', { class: 'ps-row', 'data-key': r.key },
    h('th', { scope: 'row', class: 'col-name' }, h('div', { class: 'ps-namecell' },
      h('span', { class: 'ps-nm', text: r.name }), h('span', { class: 'ps-chips' }, rowChips(r).map(placeEl)), h('span', { class: 'ps-fold muted', text: r.market ? `@${r.market}` : '' }))),
    h('td', { class: 'col-mkt', text: r.market }),
    h('td', { class: 'col-state' }, stateMenuEl(p, sec, 'plugin', r.id, r, ownOf(p.effective?.plugins, r.id)), noteEl(p, r.state)),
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
      : h('td', { class: 'col-state' }, stateMenuEl(p, sec, 'skill', r.name, r, ownOf(p.effective?.skills, r.name)), noteEl(p, r.state)),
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

/** The section's live lines: "Saved." (with Apply rules on a project) in the status line, or the error in the alert line. */
function say(p, sec, error) {
  const e = p.el[sec];
  if (error) {
    e.status.replaceChildren();
    e.alert.replaceChildren(icon('warn'), h('span', { text: error }));
    return;
  }
  e.alert.replaceChildren();
  const stale = p.ui[sec].stale ? ` ${STALE}` : '';
  if (p.level !== 'project') {
    e.status.replaceChildren(h('span', { text: `Saved.${stale}` }));
    return;
  }
  const apply = h('button', { type: 'button', class: 'btn link', 'data-fk': `ps-apply:${sec}`, text: 'Apply rules\u2026', onclick: () => p.onApply?.() });
  e.status.replaceChildren(h('span', { text: `Saved. Apply rules to write it into the project's files.${stale}` }), ' ', apply);
}

const itemUrl = (p) => (p.level === 'project' ? `/api/app/projects/${encodeURIComponent(p.project.key)}/item` : '/api/app/settings/item');

/**
 * Saves one item's state (null: Not set / Use Settings) with PUT .../item and redraws; a refusal (the server's own text: 409
 * config-full, not-installed, skill-missing, plugin-skill, 400 invalid) or a lost connection goes to the section's alert line and the
 * old state stays. A second pick of the same item is ignored until the first answers. Resolves with the answer (null when none).
 * 0.6.0 (PSUX): a pick never moves a row. Under the State sort or with a State filter the list keeps its rows where they are (and on
 * their page) until Update list, and says so in its status line.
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
  const ui = p.ui[sec];
  if (movesOnPick(ui.sort, ui.filters)) ui.stale = true;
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
    if (item.panel) fkGet(item.panel, item.opener)?.focus();
  });
}

/** Opens the modal for one row and loads its details. It is shown with showModal() over whatever is open; nothing else is closed. */
export function openItem(p, kind, row) {
  const dlg = $('#dlg-ps-item');
  wireItem(dlg);
  const name = itemName(kind, row);
  Object.assign(item, { panel: p, kind, row, edit: null, editor: null, opener: `ps-cfg:${row.key}` });
  $('#psi-h').textContent = name;
  describeItem(kind, row);
  if (!dlg.open) dlg.showModal();
  $('#psi-h').focus();
  if (kind === 'skill' && row.settable === false) return showReadOnly(row); // nika has no details to read for a folder it cannot name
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
  const fresh = viewOf(p, 'skills').skills.rows.find((x) => x.name === name);
  if (!fresh) return;
  item.row = fresh;
  describeItem('skill', fresh);
}

/** The details of a skill nika cannot set: what its row says, from the listing already on the page, and why it has no state. */
function showReadOnly(row) {
  const body = $('#psi-body');
  body.setAttribute('aria-busy', 'false');
  body.replaceChildren(
    ...[h('div', { class: 'ps-head' }, h('span', { class: 'ps-chips' }, (row.source ?? []).map(placeEl))),
      row.description ? h('p', { text: row.description }) : null,
      h('p', { class: 'help', text: `${READ_ONLY} Rename the folder to set it.` })].filter(Boolean));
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
