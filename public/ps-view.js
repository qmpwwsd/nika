// 0.6.0 (PS, P2a): the pure model behind the plugin and skill rows, on Settings (the defaults for every project) and in a project's
// "Plugins and skills" dialog: the items of a row's state menu, the state chips (an own state, or "Use Settings" with its result), the
// install and source chips, the rows with their filter and counts, the card's summary lines and the menu button's name (ps.js and
// project.js draw them). No DOM and no requests, so test/ps-view.test.js runs it in Node. Names and ids have been checked by the
// server; the page only ever renders them as text.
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
const NOT_FOUND = () => ({ kind: 'missing', icon: 'warn', label: 'Not found', missing: true });

/**
 * The rows of both sections. Plugins: every installed plugin plus every plugin with a saved choice that is no longer installed, A to
 * Z; `query` (a case-insensitive substring of the id) sets `shown`. Skills: the user and project skills plus every saved key (a skill's
 * folder) nika no longer finds, A to Z. Plugin skills: apart, in the server's order, with no state (they follow their plugin).
 * 0.6.0 (PS, P2AF): a skill row's `name` is its folder (the key); `menuName` (the frontmatter name the / menu lists, or null) is
 * shown only; a read-only row (`settable: false`, a folder nika cannot name) has no state and no chip and never takes a saved state: a
 * saved key with the same name is its own row, after which the read-only rows of that name follow.
 * @param {{ level?: 'settings'|'project', installed?: object[], skills?: object[], states?: { plugins?: object, skills?: object },
 *   effective?: { plugins?: object, skills?: object }, query?: string }} o
 */
export function rowsView({ level = 'settings', installed, skills, states, effective, query } = {}) {
  const recs = new Map();
  for (const r of Array.isArray(installed) ? installed : []) if (isObj(r) && typeof r.id === 'string' && !recs.has(r.id)) recs.set(r.id, r);
  const savedPlugins = isObj(states?.plugins) ? states.plugins : {};
  const savedSkills = isObj(states?.skills) ? states.skills : {};
  const needle = lower(String(query ?? '').trim());

  const pluginRows = sortIds([...new Set([...recs.keys(), ...Object.keys(savedPlugins)])]).map((id) => {
    const at = id.indexOf('@');
    const state = valid('plugin', savedPlugins[id]) && Object.hasOwn(savedPlugins, id) ? savedPlugins[id] : null;
    return {
      id,
      name: at < 0 ? id : id.slice(0, at),
      market: at < 0 ? '' : id.slice(at + 1),
      state,
      chip: stateChip(level, 'plugin', state, own(effective?.plugins, id)),
      install: installChip(recs.get(id), level),
      installed: recs.has(id),
      shown: lower(id).includes(needle),
    };
  });
  const isOn = (r) => r.chip.st === 'on' || r.chip.result?.st === 'on';

  const found = new Map();
  const readOnly = new Map(); // shown name -> read-only rows, in the server's order
  const pluginSkillRows = [];
  for (const s of Array.isArray(skills) ? skills : []) {
    if (!isObj(s) || typeof s.name !== 'string' || !Array.isArray(s.sources)) continue;
    const description = typeof s.description === 'string' ? s.description : '';
    const menuName = typeof s.menuName === 'string' && s.menuName ? s.menuName : null;
    if (typeof s.plugin === 'string') {
      pluginSkillRows.push({ name: s.name, plugin: s.plugin, description, source: [{ kind: 'plugin', icon: 'grid', label: s.plugin, missing: false }] });
    } else if (s.settable === false) {
      readOnly.set(s.name, [...(readOnly.get(s.name) ?? []), { name: s.name, menuName, settable: false, state: null, source: sourceChips(s.sources), found: true, description }]);
    } else if (!found.has(s.name)) found.set(s.name, { sources: s.sources, description, menuName });
  }
  const keyRow = (name) => {
    const state = valid('skill', savedSkills[name]) && Object.hasOwn(savedSkills, name) ? savedSkills[name] : null;
    const f = found.get(name);
    return {
      name,
      menuName: f ? f.menuName : null,
      settable: true,
      state,
      chip: stateChip(level, 'skill', state, own(effective?.skills, name)),
      source: f ? sourceChips(f.sources) : [NOT_FOUND()],
      found: Boolean(f),
      description: f ? f.description : '',
    };
  };
  const keys = new Set([...found.keys(), ...Object.keys(savedSkills)]);
  const skillRows = sortIds([...new Set([...keys, ...readOnly.keys()])]).flatMap((name) => [...(keys.has(name) ? [keyRow(name)] : []), ...(readOnly.get(name) ?? [])]);

  return {
    plugins: {
      rows: pluginRows,
      counts: { shown: pluginRows.filter((r) => r.shown).length, total: pluginRows.length, on: pluginRows.filter(isOn).length, installed: recs.size },
    },
    skills: { rows: skillRows },
    pluginSkills: { rows: pluginSkillRows },
  };
}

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
