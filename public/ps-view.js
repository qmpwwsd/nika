// 0.6.0 (PS, P2a): the pure model behind the plugin and skill rows, on Settings (the defaults for every project) and in a project's
// "Plugins and skills" dialog: the items of a row's state menu, the state chips (an own state, or "Use Settings" with its result), the
// install and source chips, the rows with their filter and counts, the card's summary lines and the menu button's name (ps.js and
// project.js draw them). No DOM and no requests, so test/ps-view.test.js runs it in Node. Names and ids have been checked by the
// server; the page only ever renders them as text.
// 0.6.0 (PSUX, 2a): the table's whole model lives here too, as pure functions: the exception chips, the filters with their counts, the
// sorts (rows and plugin-skill groups), the pages and their numbers, and the words of the caption, the Sort menu, the pages bar and the
// live messages. ps.js only draws what these give. Design: design-060-psux.md 2.2 to 2.6, 2.12.
import { sortIds } from './plugin-view.js';

const DOT = '\u00b7';

/** The stored values of a plugin, and of a user or project skill (a plugin skill has none: it follows its plugin). */
export const PLUGIN_STATES = Object.freeze(['on', 'off']);
export const SKILL_STATES = Object.freeze(['on', 'name-only', 'user-invocable-only', 'off']);

// Each state's own data-st, sprite icon and label (design 6.6); app.css gives every data-st its own colour tokens.
const CHIP = {
  on: ['check', 'On'],
  off: ['x', 'Off'],
  'name-only': ['eye-off', 'Name only'],
  'user-invocable-only': ['kbd', 'Slash only'],
  unset: ['m-unknown', 'Not set'],
  inherit: ['gear', 'Use Settings'],
};
const chipOf = (st) => ({ st, icon: CHIP[st][0], label: CHIP[st][1] });

const statesOf = (kind) => (kind === 'plugin' ? PLUGIN_STATES : kind === 'skill' ? SKILL_STATES : []);
const valid = (kind, v) => typeof v === 'string' && statesOf(kind).includes(v);
const isObj = (v) => typeof v === 'object' && v !== null && !Array.isArray(v);
const own = (map, key) => (isObj(map) && Object.hasOwn(map, key) ? map[key] : undefined);
const lower = (s) => s.toLowerCase();
const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const cmpText = (a, b) => cmp(lower(a), lower(b)) || cmp(a, b); // the A to Z compare of plugin-view sortIds, on any text
const saved = (map, kind, key) => (Object.hasOwn(map, key) && valid(kind, map[key]) ? map[key] : null);

/**
 * The items of a row's state menu: Not set (Settings) or Use Settings (a project), then the kind's stored values. A plugin skill, or
 * any other kind, has none.
 * @param {'settings'|'project'} level @param {'plugin'|'skill'|'plugin-skill'} kind
 * @returns {{ value: string|null, st: string }[]}
 */
export function stateItems(level, kind) {
  const states = statesOf(kind);
  if (states.length === 0) return [];
  return [{ value: null, st: level === 'project' ? 'inherit' : 'unset' }, ...states.map((v) => ({ value: v, st: v }))];
}

/**
 * The chip of a row's state. An own state is its own chip. With none, a project row is "Use Settings" with the chip of the value it
 * takes from Settings (`eff.from === 'settings'`) as `result`, or Not set; a Settings row is Not set. A value that is not one of this
 * kind's states counts as none.
 * @returns {{ st: string, icon: string, label: string, srText: string, result?: { st: string, icon: string, label: string } }}
 */
export function stateChip(level, kind, ownState, eff) {
  if (valid(kind, ownState)) {
    const c = chipOf(ownState);
    return { ...c, srText: c.label };
  }
  if (level !== 'project') {
    const c = chipOf('unset');
    return { ...c, srText: c.label };
  }
  const from = isObj(eff) && eff.from === 'settings' && valid(kind, eff.state) ? eff.state : 'unset';
  const result = chipOf(from);
  return { ...chipOf('inherit'), result, srText: `Use Settings ${DOT} ${result.label}` };
}

// ---- the state switcher's values and words (0.6.0, PSUX, 2b; design 3.1, 3.3)

/**
 * The values of a switcher, in order (design 3.1): Not set (Settings) or Use Settings (a project), then the kind's stored values, each
 * with its own data-st, sprite icon and label. A plugin skill, or any other kind, has none. `value` is what the save sends (null for
 * Not set / Use Settings).
 * @returns {{ value: string|null, st: string, icon: string, label: string }[]}
 */
export function switchValues(level, kind) {
  return stateItems(level, kind).map((v) => ({ ...v, icon: CHIP[v.st][0], label: CHIP[v.st][1] }));
}

const deepFreeze = (o) => {
  for (const v of Object.values(o)) if (typeof v === 'object' && v !== null) deepFreeze(v);
  return Object.freeze(o);
};
const SKILL_LINES = {
  on: 'In your / menu; Claude may also use it by itself.',
  'name-only': 'In your / menu; Claude sees only its name, so uses it less.',
  'user-invocable-only': 'Only when you type /{name}; Claude never uses it by itself.',
  off: "Not in your / menu, and Claude can't see it.",
};
const FOLLOWS = 'Follows Settings. Settings gives the value after the arrow.';
/**
 * Every explanation, one frozen map keyed by level, kind and state (design 3.3). The segments' titles, the legend, the details
 * dialog and the tests read this one map. `{name}` in the Slash only line is the row's menu name (explainLine fills it in).
 */
export const EXPLAIN = deepFreeze({
  settings: {
    plugin: {
      unset: 'nika writes nothing and clears what it wrote before. The plugin follows your own install and enable.',
      on: 'Turned on in your nika projects.',
      off: 'Turned off in your nika projects.',
    },
    skill: { unset: "nika writes nothing and clears what it wrote before. Claude's default applies (on).", ...SKILL_LINES },
  },
  project: {
    plugin: { inherit: FOLLOWS, on: 'Turned on in this project.', off: 'Turned off in this project.' },
    skill: { inherit: FOLLOWS, ...SKILL_LINES },
  },
});

/**
 * The explanation of one state (design 3.3). `name` fills the Slash only line (the legend has no row: it says /name). For Use Settings,
 * `result` (the chip of the value Settings gives) makes "Follows Settings: now On."; with no result the legend's line. A state or
 * kind that is not offered gives ''.
 * @param {{ name?: string, result?: { st?: string, label?: string } }} [row]
 */
export function explainLine(level, kind, st, row) {
  const line = own(own(own(EXPLAIN, level), kind), st);
  if (typeof line !== 'string') return '';
  if (st === 'inherit' && isObj(row?.result)) {
    const label = typeof row.result.label === 'string' && row.result.label ? row.result.label : Object.hasOwn(CHIP, row.result.st) ? CHIP[row.result.st][1] : 'Not set';
    return row.result.st === 'unset' ? `Follows Settings: now ${label} (nika writes nothing, clears what it wrote).` : `Follows Settings: now ${label}.`;
  }
  return line.replace('{name}', typeof row?.name === 'string' && row.name ? row.name : 'name');
}

// ---- the details dialog's words (design 5.2, 5.3)

const count = (v, one, many) => (Number.isInteger(v) && v > 0 ? `${v} ${v === 1 ? one : many}` : null);
/** "What it adds" as one line of the non-zero items; "Nothing listed." when there are none (design 5.2.4). */
export function addsLine(c) {
  const o = isObj(c) ? c : {};
  const parts = [count(o.skills, 'skill', 'skills'), count(o.commands, 'command', 'commands'), count(o.agents, 'agent', 'agents'),
    o.hooks === true ? 'hooks' : null, o.mcpServers === true ? 'MCP servers' : null, o.lspServers === true ? 'LSP servers' : null].filter(Boolean);
  return parts.length ? parts.join(` ${DOT} `) : 'Nothing listed.';
}

/** A skill's flag lines, only the ones that are not the default (design 5.3.4): { icon, text }. */
export function skillFlags(row) {
  const o = isObj(row) ? row : {};
  return [
    ...(o.userInvocable === false ? [{ icon: 'eye-off', text: 'Hidden from the / menu (user-invocable: false)' }] : []),
    ...(o.modelInvocable === false ? [{ icon: 'x', text: "Claude can't use it by itself (disable-model-invocation)" }] : []),
  ];
}

/** A description is long (cut at 4 lines with Show more) past 280 characters or 4 lines (design 5.2.2). */
export const longText = (s) => typeof s === 'string' && (s.length > 280 || s.split('\n').length > 4);

/** The status line after a saved pick (design 2.7): Settings names the item and its value, a project says where Apply writes it. */
export function savedLine(level, name, chip) {
  return level === 'project' ? "Saved. Apply rules to write it into the project's files." : `Saved: ${name} is ${isObj(chip) ? chip.label : ''}.`;
}

const HERE = ['local', 'project'];
const INSTALL = {
  here: ['folder', 'In this project', false],
  user: ['apps', 'Installed for you', false],
  other: ['warn', 'Only in another project', true],
  projects: ['folder', 'In projects only', false],
  missing: ['warn', 'Not installed', true],
};
const installOf = (kind) => ({ kind, icon: INSTALL[kind][0], label: INSTALL[kind][1], missing: INSTALL[kind][2] });

/**
 * Where a plugin is installed, as chips (design 6, the install table). A project: In this project (local or project scope, one label),
 * Installed for you (both when both), else Only in another project, else Not installed. Settings: Installed for you, else In projects
 * only, else Not installed.
 * @param {{ user?: boolean, here?: string|null, other?: boolean }|undefined} rec  the plugin's record from /plugins/installed
 * @param {'settings'|'project'} level
 */
export function installChip(rec, level) {
  if (!isObj(rec)) return [installOf('missing')];
  const here = HERE.includes(rec.here);
  if (level === 'project') {
    const chips = [];
    if (here) chips.push(installOf('here'));
    if (rec.user === true) chips.push(installOf('user'));
    if (chips.length) return chips;
    return [installOf(rec.other === true ? 'other' : 'missing')];
  }
  if (rec.user === true) return [installOf('user')];
  return [installOf(here || rec.other === true ? 'projects' : 'missing')];
}

const SOURCE = { user: ['apps', 'Yours'], project: ['folder', 'This project'] };
const sourceChips = (sources) => sources.filter((s) => Object.hasOwn(SOURCE, s)).map((s) => ({ kind: s, icon: SOURCE[s][0], label: SOURCE[s][1], missing: false }));
export const NOT_FOUND = () => ({ kind: 'missing', icon: 'warn', label: 'Not found', missing: true });

/** The state a row shows: its own value, or at a project the value Use Settings gives; null for a row with no state chip. */
export function stateKey(row) {
  const chip = isObj(row) ? row.chip : null;
  if (!isObj(chip)) return null;
  return isObj(chip.result) ? chip.result.st : chip.st;
}

/** The exception chips of a plugin row (design 2.3): where it is installed, except "Installed for you", which a row never says. */
export function rowChips(row) {
  return isObj(row) && Array.isArray(row.install) ? row.install.filter((c) => c.kind !== 'user') : [];
}

// ---- filters (design 2.6)
const STATE_FILTERS = Object.freeze([...['on', 'name-only', 'user-invocable-only', 'off', 'unset']]);
const SKILL_SOURCES = Object.freeze(['project', 'user', 'plugin', 'readonly', 'missing']);

/**
 * A request's filters, made safe: the text; the State value (a stored value, or at a project also `here` and `inherit`); the Marketplace
 * (`market:<name>` or `missing`) or Source (`project`, `user`, `plugin`, `readonly`, `missing`). Anything else counts as All ('').
 */
export function cleanFilters(level, kind, f) {
  const o = isObj(f) ? f : {};
  const query = typeof o.query === 'string' ? o.query : '';
  const states = level === 'project' ? [...STATE_FILTERS, 'here', 'inherit'] : STATE_FILTERS;
  const state = typeof o.state === 'string' && states.includes(o.state) ? o.state : '';
  const src = typeof o.source === 'string' ? o.source : '';
  const okSrc = kind === 'plugin' ? src === 'missing' || (src.startsWith('market:') && src.length > 7) : SKILL_SOURCES.includes(src);
  return { query, needle: lower(query.trim()), state, source: okSrc ? src : '' };
}

const textHit = (haystack, needle) => !needle || haystack.some((t) => typeof t === 'string' && lower(t).includes(needle));
const stateHit = (row, state) => {
  if (!state) return true;
  if (!isObj(row.chip)) return false;
  if (state === 'here') return row.chip.st !== 'inherit';
  if (state === 'inherit') return row.chip.st === 'inherit';
  return stateKey(row) === state;
};
const pluginSourceHit = (row, src) => !src || (src === 'missing' ? !row.installed : row.market === src.slice(7));
const skillSourceHit = (row, src) => {
  if (!src) return true;
  if (src === 'readonly') return row.settable === false;
  if (src === 'missing') return row.found === false;
  return src === 'plugin' ? false : row.source.some((c) => c.kind === src);
};
const SKILL_LABEL = { user: 'Yours', project: 'This project' };

// the skills listing's two flags (design 5.3.4): a missing flag is the default, true
const flagsOf = (s) => ({ userInvocable: s.userInvocable !== false, modelInvocable: s.modelInvocable !== false });

/**
 * The rows of both sections. Plugins: every installed plugin plus every plugin with a saved choice that is no longer installed, A to
 * Z; each carries `shown` (the text, State and Marketplace filters together; `query` or `filters.query` is a case-insensitive
 * substring of the id). Skills: the user and project skills plus every saved key (a skill's folder) nika no longer finds, A to Z.
 * Plugin skills: apart, in the server's order, with no state (they follow their plugin), and grouped by plugin in `groups`, each with
 * the plugin's own chip at this level. `options` holds what each filter option would show given the other filters, `counts` what the
 * list shows now, both over the whole list and never over a page.
 * 0.6.0 (PS, P2AF): a skill row's `name` is its folder (the key); `menuName` (the frontmatter name the / menu lists, or null) is
 * shown only; a read-only row (`settable: false`, a folder nika cannot name) has no state and no chip and never takes a saved state: a
 * saved key with the same name is its own row, after which the read-only rows of that name follow.
 * 0.6.0 (PSUX): every row has a `key` (unique in its list), skill rows their `sourceLabel` and `alsoYours`, groups their `hit`.
 * 0.6.0 (PSUX, 2b): every skill row also carries `userInvocable` and `modelInvocable` from the listing (a missing flag is true).
 * @param {{ level?: 'settings'|'project', installed?: object[], skills?: object[], states?: { plugins?: object, skills?: object },
 *   effective?: { plugins?: object, skills?: object }, query?: string, filters?: { query?: string, state?: string, source?: string } }} o
 */
export function rowsView({ level = 'settings', installed, skills, states, effective, query, filters } = {}) {
  const recs = new Map();
  for (const r of Array.isArray(installed) ? installed : []) if (isObj(r) && typeof r.id === 'string' && !recs.has(r.id)) recs.set(r.id, r);
  const savedPlugins = isObj(states?.plugins) ? states.plugins : {};
  const savedSkills = isObj(states?.skills) ? states.skills : {};
  const raw = { ...(isObj(filters) ? filters : {}) };
  if (typeof raw.query !== 'string') raw.query = query;
  const pf = cleanFilters(level, 'plugin', raw);
  const sf = cleanFilters(level, 'skill', raw);
  const stateValues = level === 'project' ? [...STATE_FILTERS, 'here', 'inherit'] : STATE_FILTERS;

  const pluginRows = sortIds([...new Set([...recs.keys(), ...Object.keys(savedPlugins)])]).map((id) => {
    const at = id.indexOf('@');
    const state = saved(savedPlugins, 'plugin', id);
    return {
      key: `plugin:${id}`,
      id,
      name: at < 0 ? id : id.slice(0, at),
      market: at < 0 ? '' : id.slice(at + 1),
      state,
      chip: stateChip(level, 'plugin', state, own(effective?.plugins, id)),
      install: installChip(recs.get(id), level),
      installed: recs.has(id),
    };
  });
  const isOn = (r) => r.chip.st === 'on' || r.chip.result?.st === 'on';
  // a plugin row's hit with one filter left out (the options show what they would give with the others kept)
  const pluginHit = (r, skip) => textHit([r.id], pf.needle) && (skip === 'state' || stateHit(r, pf.state)) && (skip === 'source' || pluginSourceHit(r, pf.source));
  for (const r of pluginRows) r.shown = pluginHit(r);
  const markets = sortIds([...new Set(pluginRows.map((r) => r.market).filter(Boolean))]);
  const pluginOptions = {
    state: Object.fromEntries([['', pluginRows.filter((r) => pluginHit(r, 'state')).length], ...stateValues.map((v) => [v, pluginRows.filter((r) => pluginHit(r, 'state') && stateHit(r, v)).length])]),
    source: Object.fromEntries(['', 'missing', ...markets.map((m) => `market:${m}`)].map((v) => [v, pluginRows.filter((r) => pluginHit(r, 'source') && pluginSourceHit(r, v)).length])),
  };

  const found = new Map();
  const readOnly = new Map(); // shown name -> read-only rows, in the server's order
  const pluginSkillRows = [];
  for (const s of Array.isArray(skills) ? skills : []) {
    if (!isObj(s) || typeof s.name !== 'string' || !Array.isArray(s.sources)) continue;
    const description = typeof s.description === 'string' ? s.description : '';
    const menuName = typeof s.menuName === 'string' && s.menuName ? s.menuName : null;
    if (typeof s.plugin === 'string') {
      pluginSkillRows.push({ key: `plugin-skill:${s.plugin}:${s.name}`, name: s.name, plugin: s.plugin, description, ...flagsOf(s), source: [{ kind: 'plugin', icon: 'grid', label: s.plugin, missing: false }] });
    } else if (s.settable === false) {
      const list = readOnly.get(s.name) ?? [];
      list.push({ key: `readonly:${s.name}:${list.length}`, name: s.name, menuName, settable: false, state: null, source: sourceChips(s.sources), sourceLabel: sourceLabel(s.sources), alsoYours: false, found: true, description, ...flagsOf(s) });
      readOnly.set(s.name, list);
    } else if (!found.has(s.name)) found.set(s.name, { sources: s.sources, description, menuName, ...flagsOf(s) });
  }
  const keyRow = (name) => {
    const state = saved(savedSkills, 'skill', name);
    const f = found.get(name);
    return {
      key: `skill:${name}`,
      name,
      menuName: f ? f.menuName : null,
      settable: true,
      state,
      chip: stateChip(level, 'skill', state, own(effective?.skills, name)),
      source: f ? sourceChips(f.sources) : [NOT_FOUND()],
      sourceLabel: f ? sourceLabel(f.sources) : 'Not found',
      alsoYours: f ? f.sources.includes('user') && f.sources.includes('project') : false,
      found: Boolean(f),
      description: f ? f.description : '',
      userInvocable: f ? f.userInvocable : true,
      modelInvocable: f ? f.modelInvocable : true,
    };
  };
  const keys = new Set([...found.keys(), ...Object.keys(savedSkills)]);
  const skillRows = sortIds([...new Set([...keys, ...readOnly.keys()])]).flatMap((name) => [...(keys.has(name) ? [keyRow(name)] : []), ...(readOnly.get(name) ?? [])]);

  // a skill's own rows and its plugin skills, each judged by the text, State and Source filters (a plugin skill has no state: any State filter hides it)
  const ownHit = (r, skip) => textHit([r.name, r.menuName, r.description], sf.needle) && (skip === 'state' || stateHit(r, sf.state)) && (skip === 'source' || skillSourceHit(r, sf.source));
  const pluginSkillHit = (r, skip) => textHit([r.name, r.description, r.plugin], sf.needle) && (skip === 'state' || !sf.state) && (skip === 'source' || sf.source === '' || sf.source === 'plugin');
  for (const r of skillRows) r.shown = ownHit(r);
  for (const r of pluginSkillRows) r.shown = pluginSkillHit(r);
  const groupMap = new Map();
  for (const r of pluginSkillRows) {
    if (!groupMap.has(r.plugin)) {
      const at = r.plugin.indexOf('@');
      groupMap.set(r.plugin, { key: `group:${r.plugin}`, plugin: r.plugin, name: at < 0 ? r.plugin : r.plugin.slice(0, at), chip: stateChip(level, 'plugin', saved(savedPlugins, 'plugin', r.plugin), own(effective?.plugins, r.plugin)), rows: [] });
    }
    groupMap.get(r.plugin).rows.push(r);
  }
  const groups = [...groupMap.values()].map((g) => {
    const shown = g.rows.filter((r) => r.shown).length;
    return { ...g, shown, total: g.rows.length, hit: sf.needle !== '' && shown > 0 };
  });
  const countSkills = (skip, pred) => skillRows.filter((r) => ownHit(r, skip) && pred(r)).length + pluginSkillRows.filter((r) => pluginSkillHit(r, skip) && pred(r)).length;
  const skillOptions = {
    state: Object.fromEntries([['', countSkills('state', () => true)], ...stateValues.map((v) => [v, skillRows.filter((r) => ownHit(r, 'state') && stateHit(r, v)).length])]),
    source: Object.fromEntries(['', ...SKILL_SOURCES].map((v) => [v, skillRows.filter((r) => ownHit(r, 'source') && skillSourceHit(r, v)).length + (v === '' || v === 'plugin' ? pluginSkillRows.filter((r) => pluginSkillHit(r, 'source')).length : 0)])),
  };

  return {
    plugins: {
      rows: pluginRows,
      markets,
      options: pluginOptions,
      counts: { shown: pluginRows.filter((r) => r.shown).length, total: pluginRows.length, on: pluginRows.filter(isOn).length, installed: recs.size },
    },
    skills: {
      rows: skillRows,
      options: skillOptions,
      counts: { shown: skillRows.filter((r) => r.shown).length + pluginSkillRows.filter((r) => r.shown).length, total: skillRows.length + pluginSkillRows.length },
    },
    pluginSkills: { rows: pluginSkillRows, groups, hiddenByState: sf.state !== '' && pluginSkillRows.length > 0 },
  };
}

const sourceLabel = (sources) => (sources.includes('project') ? SKILL_LABEL.project : sources.includes('user') ? SKILL_LABEL.user : '');

/**
 * The project card's two summary lines from `effective`: "2 on DOT 1 off (1 from Settings)" and "3 set (2 from Settings)", or
 * "none set". Entries whose state is not one of the kind's are not counted.
 */
export function summaryText(effective) {
  const entries = (kind, map) => Object.values(isObj(map) ? map : {}).filter((e) => isObj(e) && valid(kind, e.state));
  const fromSet = (list) => list.filter((e) => e.from === 'settings').length;
  const tail = (k) => (k ? ` (${k} from Settings)` : '');
  const p = entries('plugin', effective?.plugins);
  const on = p.filter((e) => e.state === 'on').length;
  const off = p.length - on;
  const parts = [on ? `${on} on` : '', off ? `${off} off` : ''].filter(Boolean);
  const s = entries('skill', effective?.skills);
  return {
    plugins: p.length ? `${parts.join(` ${DOT} `)}${tail(fromSet(p))}` : 'none set',
    skills: s.length ? `${s.length} set${tail(fromSet(s))}` : 'none set',
  };
}

/** A project row's note: "set for this project" (an own state) or "from Settings"; a Settings row has none. */
export function rowNote(level, ownState) {
  if (level !== 'project') return null;
  return ownState ? 'set for this project' : 'from Settings';
}

/** The state menu button's accessible name (design 6.7): "<name>: <state>, <from Settings | set for this project | default>". */
export function menuName(level, name, chip) {
  const where = rowNote(level, chip.st === 'inherit' ? null : chip.st) ?? 'default';
  return `${name}: ${chip.srText}, ${where}`;
}

// ---- sort (design 2.4)

/** State order, first to last ("On first"); the Not set row comes last. */
export const STATE_ORDER = Object.freeze(['on', 'name-only', 'user-invocable-only', 'off', 'unset']);
const COLS = {
  plugin: [['name', 'Plugin'], ['market', 'Marketplace'], ['state', 'State']],
  skill: [['name', 'Skill'], ['source', 'Source'], ['state', 'State']],
};
const ALL_COLS = ['name', 'market', 'source', 'state'];

/** The sortable columns of a list, in order: `{ col, label }`. There is no Description column. */
export const sortColumns = (kind) => (Object.hasOwn(COLS, kind) ? COLS[kind].map(([col, label]) => ({ col, label })) : []);

// A sort that is not a known column (of this kind, when it is given) of a known direction is name A to Z.
function normSort(sort, kind) {
  const cols = kind && Object.hasOwn(COLS, kind) ? COLS[kind].map((c) => c[0]) : ALL_COLS;
  if (!isObj(sort) || typeof sort.col !== 'string' || !cols.includes(sort.col)) return { col: 'name', dir: 'asc' };
  return { col: sort.col, dir: sort.dir === 'desc' ? 'desc' : 'asc' };
}

/** The column's label ("Plugin", "Marketplace", "Skill", "Source", "State"). */
export const sortLabel = (kind, col) => (COLS[kind] ?? []).find((c) => c[0] === col)?.[1] ?? '';
/** The direction as the header shows it: "A-Z", "Z-A", "On first" or "Not set first". */
export const dirWord = (col, dir) => (col === 'state' ? (dir === 'desc' ? 'Not set first' : 'On first') : dir === 'desc' ? 'Z\u2013A' : 'A\u2013Z');
/** The direction as it is spoken ("A to Z"): the caption, the live message and the Sort menu. */
const dirSpoken = (col, dir) => (col === 'state' ? dirWord(col, dir) : dir === 'desc' ? 'Z to A' : 'A to Z');
const PLURAL = { plugin: 'Plugins', skill: 'Skills' };
/** "Plugins, sorted by State, On first." (the table's caption). */
export function sortCaption(kind, sort) {
  const s = normSort(sort, kind);
  return `${PLURAL[kind] ?? ''}, sorted by ${sortLabel(kind, s.col)}, ${dirSpoken(s.col, s.dir)}.`;
}
/** "Sorted by State, On first." (the list's live message). */
export function sortAnnounce(kind, sort) {
  const s = normSort(sort, kind);
  return `Sorted by ${sortLabel(kind, s.col)}, ${dirSpoken(s.col, s.dir)}.`;
}
/** The Sort menu's items: one per column and direction. */
export function sortItems(kind) {
  return sortColumns(kind).flatMap(({ col, label }) => ['asc', 'desc'].map((dir) => ({ col, dir, label: `${label}, ${dirSpoken(col, dir)}` })));
}
/** The Sort menu button's text: "Sort: Marketplace, A to Z". */
export function sortButtonText(kind, sort) {
  const s = normSort(sort, kind);
  return `Sort: ${sortLabel(kind, s.col)}, ${dirSpoken(s.col, s.dir)}`;
}

// The state column's order key: the state shown, and at a project a value set here before one that Use Settings gives.
const stateRank = (row, level) => {
  const at = STATE_ORDER.indexOf(stateKey(row));
  return (at < 0 ? STATE_ORDER.length : at) * 2 + (level === 'project' && row.chip?.st === 'inherit' ? 1 : 0);
};
const rowId = (r) => (typeof r.id === 'string' ? r.id : typeof r.key === 'string' ? r.key : '');
const byName = (a, b) => cmpText(a.name ?? '', b.name ?? '') || cmpText(rowId(a), rowId(b));

/**
 * The rows in the order of `sort` ({ col: 'name'|'market'|'source'|'state', dir: 'asc'|'desc' }; anything else is name A to Z). State:
 * On, Name only, Slash only, Off, Not set; at a project a value set here before Use Settings with the same result. A descending sort
 * reverses that order; ties go by name A to Z (then id) in both directions; a row that has no switcher stays last in both. A new array.
 */
export function sortRows(rows, sort, level) {
  const { col, dir } = normSort(sort);
  const sign = dir === 'desc' ? -1 : 1;
  const primary = col === 'state' ? (a, b) => stateRank(a, level) - stateRank(b, level)
    : col === 'market' ? (a, b) => cmpText(a.market ?? '', b.market ?? '')
      : col === 'source' ? (a, b) => cmpText(a.sourceLabel ?? '', b.sourceLabel ?? '')
        : (a, b) => cmpText(a.name ?? '', b.name ?? '');
  return (Array.isArray(rows) ? [...rows] : []).sort((a, b) => (a.settable === false) - (b.settable === false) || sign * primary(a, b) || byName(a, b));
}

/**
 * The plugin-skill groups in order: by plugin name (a Skill, Source or Marketplace sort) or by the plugin's own state (a State sort), in
 * the sort's direction, ties by plugin name A to Z; the skills inside follow the direction of a Skill sort and are A to Z otherwise.
 * New groups, the input is not changed.
 */
export function sortGroups(groups, sort, level) {
  const { col, dir } = normSort(sort);
  const sign = dir === 'desc' ? -1 : 1;
  const primary = col === 'state' ? (a, b) => stateRank(a, level) - stateRank(b, level) : (a, b) => cmpText(a.name ?? '', b.name ?? '');
  return (Array.isArray(groups) ? groups : [])
    .map((g) => ({ ...g, rows: sortRows(g.rows, { col: 'name', dir: col === 'name' ? dir : 'asc' }, level) }))
    .sort((a, b) => sign * primary(a, b) || byName(a, b));
}

/**
 * The entries of a list after the filter and the sort, before the page: `{ type: 'row', key, row }` for a plugin or a skill and
 * `{ type: 'group', key, group }` for a plugin's skills. The other rows come first and the groups after them, in both directions.
 * `view` is rowsView(); a plugin skill group with no skill left after the filter is not an entry.
 */
export function listEntries(view, kind, sort, level) {
  if (kind === 'plugin') return sortRows((view?.plugins?.rows ?? []).filter((r) => r.shown), sort, level).map(rowEntry);
  return [
    ...sortRows((view?.skills?.rows ?? []).filter((r) => r.shown), sort, level).map(rowEntry),
    ...sortGroups((view?.pluginSkills?.groups ?? []).filter((g) => g.shown > 0), sort, level).map(groupEntry),
  ];
}
const rowEntry = (row) => ({ type: 'row', key: row.key, row });
const groupEntry = (group) => ({ type: 'group', key: group.key, group });

/** Every row and group of a list by key, filtered or not: where a stale list looks up the entries it keeps in place. */
export function entryMap(view, kind) {
  const entries = kind === 'plugin' ? (view?.plugins?.rows ?? []).map(rowEntry) : [...(view?.skills?.rows ?? []).map(rowEntry), ...(view?.pluginSkills?.groups ?? []).map(groupEntry)];
  return new Map(entries.map((e) => [e.key, e]));
}
/** The entries of `keys`, in that order; a key that is gone is dropped. */
export const entriesByKeys = (keys, map) => (Array.isArray(keys) ? keys.map((k) => map.get(k)).filter(Boolean) : []);

/** Can a pick move a row? Only under the State sort, or with a State filter: then the list keeps its rows until Update list (design 2.4). */
export function movesOnPick(sort, filters) {
  if (normSort(sort).col === 'state') return true;
  return isObj(filters) && typeof filters.state === 'string' && [...STATE_FILTERS, 'here', 'inherit'].includes(filters.state);
}

// ---- pages (design 2.12)

export const PAGE_SIZES = Object.freeze([10, 25, 50, 100]);
export const DEFAULT_PAGE_SIZE = 10;
/** A filter bar shows with more than this many rows; a pages bar with more than this many entries. */
export const FILTER_MIN = 8;
export const PAGES_MIN = 10;
export const showFilter = (total) => total > FILTER_MIN;
export const showPages = (total) => total > PAGES_MIN;

/** 10, 25, 50 or 100 (a number, or the select's text); anything else is 10. */
export function pageSize(v) {
  const n = typeof v === 'string' && /^\d{1,3}$/.test(v) ? Number(v) : v;
  return PAGE_SIZES.includes(n) ? n : DEFAULT_PAGE_SIZE;
}
/** The entries' index at the top of `page` (0 for page 1). */
export const firstIndex = (page, size) => (Number.isInteger(page) && page > 1 ? (page - 1) * pageSize(size) : 0);
/** The page that shows the entry at `index` (a size change keeps the first visible entry on screen). */
export const pageOfIndex = (index, size) => (Number.isInteger(index) && index > 0 ? Math.floor(index / pageSize(size)) + 1 : 1);

/**
 * One page of `entries` (after the filter and the sort): `{ items, page, pages, from, to, total }`. A page past the end is the last one,
 * a page that is not a whole number from 1 is page 1, a size that is not offered is 10. An entry is one row or one group, so a group is
 * never split and its skills never count. An empty list is page 1 of 1.
 */
export function pageEntries(entries, page, size) {
  const list = Array.isArray(entries) ? entries : [];
  const sz = pageSize(size);
  const pages = Math.max(1, Math.ceil(list.length / sz));
  const pg = Number.isInteger(page) ? Math.min(Math.max(page, 1), pages) : 1;
  const start = (pg - 1) * sz;
  const items = list.slice(start, start + sz);
  return { items, page: pg, pages, from: list.length ? start + 1 : 0, to: start + items.length, total: list.length };
}

/** The slots of the pages bar: the first, the last, the current one and its neighbours, 0 for a gap; at most 7. */
export function pageNumbers(cur, pages) {
  const n = Number.isInteger(pages) && pages > 1 ? pages : 1;
  const c = Number.isInteger(cur) ? Math.min(Math.max(cur, 1), n) : 1;
  if (n <= 7) return Array.from({ length: n }, (_, i) => i + 1);
  let lo = Math.max(2, c - 1);
  let hi = Math.min(n - 1, c + 1);
  if (c <= 3) { lo = 2; hi = 4; }
  if (c >= n - 2) { lo = n - 3; hi = n - 1; }
  const out = [1];
  if (lo > 2) out.push(0);
  for (let p = lo; p <= hi; p += 1) out.push(p);
  if (hi < n - 1) out.push(0);
  out.push(n);
  return out;
}

/** "11-20 of 25" (the visible range). */
export const rangeText = (p) => (p.total ? `${p.from}\u2013${p.to} of ${p.total}` : '0 of 0');
/** The range for a screen reader; for skills it adds once that a plugin's skills count as one entry. */
export const rangeSr = (p, kind) => (p.total ? `Showing ${p.from} to ${p.to} of ${p.total}${kind === 'skill' ? ", a plugin's skills count as one entry" : ''}` : 'Nothing to show');
/** The live message after a page or size change. */
export const pageAnnounce = (p) => (p.total ? `Page ${p.page} of ${p.pages}, entries ${p.from} to ${p.to} of ${p.total}.` : 'No entries.');

// ---- the words of the filter bar and the summary line

/** "Showing 19 of 25" while a filter is set, else nothing. */
export function showingText(counts, filters) {
  const f = isObj(filters) ? filters : {};
  const active = (typeof f.query === 'string' && f.query.trim() !== '') || Boolean(f.state) || Boolean(f.source);
  return active ? `Showing ${counts.shown} of ${counts.total}` : '';
}
/** The sentence read out 400 ms after a filter change (design 2.6): "5 of 25 plugins shown" or "No plugin matches". */
export function filterNoteFor(kind, view) {
  const { shown, total } = view.counts;
  const what = kind === 'skill' ? 'skill' : 'plugin';
  return shown === 0 ? `No ${what} matches` : `${shown} of ${total} ${what}${total === 1 ? '' : 's'} shown`;
}

/**
 * The list's summary line (design 2.4), from the whole list and never from the filter or the page. `view` is rowsView(). Parts that
 * count none are left out; no rows at all give ''.
 */
export function countsLine(level, kind, view) {
  const n = (k, word, plural = `${word}s`) => `${k} ${k === 1 ? word : plural}`;
  const parts = [];
  if (kind === 'plugin') {
    const rows = view?.plugins?.rows ?? [];
    if (rows.length === 0) return '';
    const by = (st) => rows.filter((r) => r.chip.st === st).length;
    if (level === 'project') parts.push(n(rows.length, 'plugin'), `${rows.filter((r) => r.chip.st !== 'inherit').length} set for this project`, `${by('inherit')} use Settings`);
    else parts.push(`${rows.filter((r) => r.install.some((c) => c.kind === 'user')).length} installed for you`, `${by('on')} on`, `${by('off')} off`, `${by('unset')} not set`);
  } else {
    const rows = view?.skills?.rows ?? [];
    const ps = view?.pluginSkills ?? { rows: [], groups: [] };
    if (rows.length === 0 && ps.rows.length === 0) return '';
    const from = (src) => rows.filter((r) => r.source.some((c) => c.kind === src)).length;
    const set = rows.filter((r) => r.state !== null).length;
    if (level === 'project') parts.push(`${from('project')} in this project`, `${from('user')} yours`, `${ps.rows.length} from plugins`, `${set} set for this project`);
    else parts.push(`${from('user')} yours`, `${ps.rows.length} from ${n(ps.groups.length, 'plugin')}`, `${set} set`);
  }
  return parts.filter((t) => !t.startsWith('0 ') && !/^0 from/.test(t)).join(` ${DOT} `);
}

// ---- the options of the two selects (design 2.6)
const STATE_WORD = { unset: 'Not set', on: 'On', 'name-only': 'Name only', 'user-invocable-only': 'Slash only', off: 'Off' };
/**
 * The State select's options with their counts (`counts` is rowsView() `options.state`): All states, then the kind's values; at a project the
 * values sit in the group "Value" and "Set for this project" and "Use Settings" in the group "Set where".
 * @returns {{ value: string, label: string, group: string|null }[]}
 */
export function stateOptions(level, kind, counts) {
  const c = isObj(counts) ? counts : {};
  const n = (v) => (Number.isInteger(c[v]) ? c[v] : 0);
  const project = level === 'project';
  const values = kind === 'plugin' ? ['unset', 'on', 'off'] : ['unset', 'on', 'name-only', 'user-invocable-only', 'off'];
  return [
    { value: '', label: `All states (${n('')})`, group: null },
    ...values.map((v) => ({ value: v, label: `${STATE_WORD[v]} (${n(v)})`, group: project ? 'Value' : null })),
    ...(project ? [{ value: 'here', label: `Set for this project (${n('here')})`, group: 'Set where' }, { value: 'inherit', label: `Use Settings (${n('inherit')})`, group: 'Set where' }] : []),
  ];
}

/**
 * The Marketplace (plugins) or Source (skills) select's options with their counts (`counts` is rowsView() `options.source`).
 * @returns {{ value: string, label: string }[]}
 */
export function sourceOptions(level, kind, counts, markets) {
  const c = isObj(counts) ? counts : {};
  const n = (v) => (Number.isInteger(c[v]) ? c[v] : 0);
  if (kind === 'plugin') {
    return [
      { value: '', label: `All marketplaces (${n('')})` },
      ...(Array.isArray(markets) ? markets : []).map((m) => ({ value: `market:${m}`, label: `${m} (${n(`market:${m}`)})` })),
      { value: 'missing', label: `Not installed (${n('missing')})` },
    ];
  }
  return [
    { value: '', label: `All sources (${n('')})` },
    ...(level === 'project' ? [{ value: 'project', label: `This project (${n('project')})` }] : []),
    { value: 'user', label: `Yours (${n('user')})` },
    { value: 'plugin', label: `From plugins (${n('plugin')})` },
    { value: 'readonly', label: `Can't be set (${n('readonly')})` },
    { value: 'missing', label: `Not found (${n('missing')})` },
  ];
}

// The footnotes under the pages bar (design 2.3): one sentence per kind of row, each shown only while such a row is on the page.
export const READ_ONLY = 'nika can set a skill only when its folder name is plain letters, digits, dots, underscores and dashes, with no space or hidden character.';
/**
 * The footnotes for the rows on the page: `rows` are the rows on show (plugin and skill rows alike), `hiddenByState` is rowsView()
 * `pluginSkills.hiddenByState`. Each is `{ icon, lead, text }`, in a fixed order, each kind once.
 */
export function listNotes(level, rows, hiddenByState) {
  const list = Array.isArray(rows) ? rows : [];
  const reset = level === 'project' ? 'Use Settings' : 'Not set';
  const out = [];
  if (list.some((r) => r.installed === false)) out.push({ icon: 'warn', lead: 'Not installed:', text: `nika keeps your choice so Apply can still write it. Pick ${reset} and the next Apply removes it.` });
  if (list.some((r) => r.found === false)) out.push({ icon: 'warn', lead: 'Not found:', text: `nika no longer finds these folders. Pick ${reset} to remove the saved choice.` });
  if (list.some((r) => r.settable === false)) out.push({ icon: 'm-unknown', lead: "Can't be set:", text: READ_ONLY });
  if (hiddenByState === true) out.push({ icon: 'm-unknown', lead: 'Plugin skills:', text: 'Plugin skills follow their plugin, so the State filter hides them.' });
  return out;
}
