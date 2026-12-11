// nika's own config (`configDir()/config.json`, 0600) and project registry (ADR 0006, 0008). The file is user-owned but
// lives in a dir agents can write to: loading never throws on garbage, it falls back to defaults and reports warnings.
import crypto from 'node:crypto';
import fs from 'node:fs/promises';
import path from 'node:path';
import { configDir } from './paths.js';
import { ensureDir, writeAtomic } from './fwrite.js';
import { readHead } from './fsafe.js';
import { clean } from './text.js';
import { PROJECT_KEY, UUID, RUN_ID, MODEL_ID, RC_PREFIX, PLUGIN_NAME, SKILL_NAME, PLUGIN_STATES, SKILL_STATES, PERMISSION_MODES, PANE_PLACEMENTS, FIT_MODES, sortIds } from './ids.js';

const CONFIG_MAX = 256 * 1024;
const PLUGINS_MAX = 200;
const SKILLS_MAX = 200; // 0.6.0 (PS, P2a)
const CONFIG_FULL = "nika's settings file is full (256 KB). Remove some plugin or skill choices."; // 0.6.0 (PS, P2a)
const PROJECTS_MAX = 100;
const ROLES = ['orchestrator', 'reasoner', 'builder', 'scout']; // the keys of `models`, in the order the page lists them
export const TEMPLATE_NAME = /^[A-Za-z0-9_-]{1,64}\.md$/;
const THEMES = ['system', 'light', 'dark']; // system = follow prefers-color-scheme
const SIDEBARS = ['full', 'rail']; // 0.6.0 (NAV): the app tier's sidebar, remembered across launches (design-060-nav 3.1)
const hasOwn = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
const isPlainObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const bad = (m) => Object.assign(new Error(m), { code: 'EINVAL' });
const isProjectKey = (k) => typeof k === 'string' && PROJECT_KEY.test(k);
// 0.6.0 (RES): the run of one orchestrator conversation (see setOrchestrator and ensureRun)
const newRun = () => crypto.randomBytes(8).toString('hex');

export function defaults() {
  return {
    models: { orchestrator: 'claude-fable-5-1', reasoner: 'claude-opus-5-5', builder: 'claude-sonnet-5-5', scout: 'claude-haiku-5-5' },
    remoteControl: { enabled: false, prefix: '' },
    permissionMode: 'default',
    panePlacement: 'beside',
    limits: { maxAgents: 3 },
    defaults: { plugins: {}, skills: {} }, // 0.6.0 (PS, P2a): the Settings states of plugins and skills; an absent name is Not set
    perProject: {},
    projects: [],
    rules: { localTemplate: null },
    ui: { theme: 'system', singleKeyShortcuts: true, sidebar: 'full' },
    compaction: { enabled: true, pct: 80, window: 400000 }, // auto-compact for the sessions nika starts (src/compact.js)
    attachments: { keepDays: 7 }, // days an attachment of the session window stays on disk (src/attachments.js)
    fit: { mode: 'auto' }, // how a session window fits Claude's pane to its panel; read by src/fit.js through setMode (0.5.4)
  };
}

// Each leaf returns the accepted value or undefined (→ default + warning).
const str = (re) => (v) => (typeof v === 'string' && re.test(v) ? v : undefined);
const oneOf = (list) => (v) => (list.includes(v) ? v : undefined);
const intIn = (lo, hi) => (v) => (Number.isInteger(v) && v >= lo && v <= hi ? v : undefined);
const bool = (v) => (typeof v === 'boolean' ? v : undefined);

// The three agent items Settings holds (top level and `limits`) and a project may override in `perProject[key]`: one validator each,
// so the two places cannot disagree. PERMISSION_MODES has no bypassPermissions (rules constraint 12).
const AGENT_ITEMS = { permissionMode: oneOf(PERMISSION_MODES), panePlacement: oneOf(PANE_PLACEMENTS), maxAgents: intIn(1, 8) };
const AGENT_ITEM_HINT = {
  permissionMode: `permissionMode must be one of ${PERMISSION_MODES.join(', ')}, or null`,
  panePlacement: `panePlacement must be one of ${PANE_PLACEMENTS.join(', ')}, or null`,
  maxAgents: 'maxAgents must be a whole number from 1 to 8, or null',
};

/** A deduplicated list of at most PLUGINS_MAX plugin names, or undefined when v is anything else. */
function pluginList(v) {
  const ok = Array.isArray(v) && v.length <= PLUGINS_MAX && v.every((p) => typeof p === 'string' && PLUGIN_NAME.test(p));
  return ok ? [...new Set(v)] : undefined;
}

// 0.6.0 (PS, P2a): the two kinds of item that have a state at Settings and at a project. A Map, so no kind can come from the prototype.
const ITEM_KINDS = new Map([
  ['plugin', { field: 'plugins', name: PLUGIN_NAME, states: PLUGIN_STATES, max: PLUGINS_MAX }],
  ['skill', { field: 'skills', name: SKILL_NAME, states: SKILL_STATES, max: SKILLS_MAX }],
]);

// 0.6.0 (PS, P2a): an Object.prototype key never names an item; Apply would refuse the whole settings.local.json for it
const RESERVED_NAMES = new Set(['__proto__', 'constructor', 'prototype']);
const itemName = (spec, name) => typeof name === 'string' && spec.name.test(name) && !RESERVED_NAMES.has(name);

/**
 * 0.6.0 (PS, P2a): a `{ name: state }` map of one kind, or undefined (the whole map is dropped) when v is not a plain object or holds
 * more than the kind's maximum. A bad name or state drops that entry, with a warning `<at>.<name> invalid, dropped`. A name is only
 * ever a regex-checked own key that is not reserved, so `__proto__`, `constructor` and `prototype` cannot pass.
 */
function itemMap(spec, v, warn, at) {
  if (!isPlainObject(v)) return undefined;
  const names = Object.keys(v);
  if (names.length > spec.max) return undefined;
  const out = {};
  for (const name of names) {
    if (itemName(spec, name) && spec.states.includes(v[name])) out[name] = v[name];
    else warn(`${at}.${clean(name, 40) ?? '?'} invalid, dropped`);
  }
  return out;
}

/** 0.6.0 (PS, P2a): a project's plugins: a 0.3.4 list becomes `{ id: 'on' }` (undefined when the list fails pluginList), a map goes through itemMap. */
function projectPlugins(v, warn, at) {
  if (!Array.isArray(v)) return itemMap(ITEM_KINDS.get('plugin'), v, warn, at);
  const list = pluginList(v);
  return list && Object.fromEntries(list.map((id) => [id, 'on']));
}

/**
 * perProject: { <PROJECT_KEY>: { plugins?: { id: state }, skills?: { name: state }, orchestratorSessionId?: UUID, orchestratorRun?: RUN_ID (0.6.0, RES; only beside an id), models?: { <role>:
 * MODEL_ID }, permissionMode?, panePlacement?, maxAgents? } }. A bad key or an entry that is not an object drops that entry; a
 * plugins or skills map that is not an object or too long drops just that map, a bad entry in it just that entry (0.6.0, PS, P2a; a
 * 0.3.4 plugins list becomes `{ id: 'on' }`, a bad list is dropped), a bad id just the id, a `models` that is not an object just
 * `models`, an unknown role or a bad model id just that role, a bad permissionMode (also bypassPermissions), panePlacement or
 * maxAgents just that key (each with a warning); other inner keys are dropped. An entry that holds no non-empty map, no id, no model
 * and none of the three agent items is "none" and is not kept; neither is an empty map.
 */
function perProject(v, warn) {
  if (!isPlainObject(v)) return undefined;
  const out = {};
  for (const key of Object.keys(v)) {
    const at = `perProject.${clean(key, 40) ?? '?'}`;
    const entry = v[key];
    if (!isProjectKey(key) || !isPlainObject(entry)) {
      warn(`${at} dropped`);
      continue;
    }
    const maps = {};
    for (const field of ['plugins', 'skills']) {
      if (!hasOwn(entry, field)) continue;
      const map = field === 'plugins' ? projectPlugins(entry.plugins, warn, `${at}.plugins`) : itemMap(ITEM_KINDS.get('skill'), entry.skills, warn, `${at}.skills`);
      if (map === undefined) warn(`${at}.${field} invalid, dropped`);
      else if (Object.keys(map).length) maps[field] = map;
    }
    for (const k of Object.keys(entry)) if (k !== 'plugins' && k !== 'skills' && k !== 'orchestratorSessionId' && k !== 'orchestratorRun' && k !== 'models' && !hasOwn(AGENT_ITEMS, k)) warn(`unknown key ${at}.${clean(k, 40) ?? '?'} dropped`);
    const id = hasOwn(entry, 'orchestratorSessionId') ? entry.orchestratorSessionId : undefined;
    const idOk = typeof id === 'string' && UUID.test(id);
    if (hasOwn(entry, 'orchestratorSessionId') && !idOk) warn(`${at}.orchestratorSessionId invalid, dropped`);
    const run = hasOwn(entry, 'orchestratorRun') ? entry.orchestratorRun : undefined; // 0.6.0 (RES): kept only beside a valid pick
    const runOk = idOk && typeof run === 'string' && RUN_ID.test(run);
    if (hasOwn(entry, 'orchestratorRun') && !runOk) warn(`${at}.orchestratorRun ${idOk ? 'invalid' : 'has no orchestrator'}, dropped`);
    const models = {};
    if (hasOwn(entry, 'models')) {
      if (!isPlainObject(entry.models)) warn(`${at}.models invalid, dropped`);
      else {
        for (const role of Object.keys(entry.models)) {
          if (!ROLES.includes(role)) warn(`unknown key ${at}.models.${clean(role, 40) ?? '?'} dropped`);
          else if (typeof entry.models[role] === 'string' && MODEL_ID.test(entry.models[role])) models[role] = entry.models[role];
          else warn(`${at}.models.${role} invalid, dropped`);
        }
      }
    }
    const hasModels = Object.keys(models).length > 0;
    const items = {};
    for (const [item, ok] of Object.entries(AGENT_ITEMS)) {
      if (!hasOwn(entry, item)) continue;
      const value = ok(entry[item]);
      if (value === undefined) warn(`${at}.${item} invalid, dropped`);
      else items[item] = value;
    }
    if (Object.keys(maps).length || idOk || hasModels || Object.keys(items).length) {
      out[key] = { ...maps, ...(idOk ? { orchestratorSessionId: id } : {}), ...(runOk ? { orchestratorRun: run } : {}), ...(hasModels ? { models } : {}), ...items };
    }
  }
  return out;
}

export function keyFor(realDir) {
  return crypto.createHash('sha256').update(realDir).digest('hex').slice(0, 16);
}

/**
 * The test "is this group a project added to nika", by key or folder, the same as the app's sidebar (public/dash-model.js
 * sidebarModel): a folder never added shows in the default view only while something runs there. It lives here since 0.5.4
 * (moved from src/cli.js, which re-exports it): the collector uses the same test to leave a removed folder's rows out only while the
 * folder is not a project.
 */
export function addedTo(projects) {
  const keys = new Set(projects.map((p) => p.key));
  const dirs = new Set(projects.map((p) => p.dir));
  return (g) => keys.has(g.key) || dirs.has(g.root);
}

function projects(v, warn) {
  if (!Array.isArray(v) || v.length > PROJECTS_MAX) return undefined;
  const out = [];
  for (const p of v) {
    const ok = isPlainObject(p) && typeof p.dir === 'string' && path.isAbsolute(p.dir) && p.key === keyFor(p.dir)
      && typeof p.name === 'string' && clean(p.name, 255) === p.name && (p.addedAt === undefined || typeof p.addedAt === 'string');
    if (!ok) {
      warn('projects entry dropped');
      continue;
    }
    out.push({ key: p.key, dir: p.dir, name: p.name, ...(p.addedAt ? { addedAt: p.addedAt } : {}) });
  }
  return out;
}

const SCHEMA = {
  models: { orchestrator: str(MODEL_ID), reasoner: str(MODEL_ID), builder: str(MODEL_ID), scout: str(MODEL_ID) },
  remoteControl: { enabled: bool, prefix: (v) => (v === '' ? v : str(RC_PREFIX)(v)) },
  permissionMode: AGENT_ITEMS.permissionMode,
  panePlacement: AGENT_ITEMS.panePlacement,
  limits: { maxAgents: AGENT_ITEMS.maxAgents },
  defaults: { // 0.6.0 (PS, P2a)
    plugins: (v, warn) => itemMap(ITEM_KINDS.get('plugin'), v, warn, 'defaults.plugins'),
    skills: (v, warn) => itemMap(ITEM_KINDS.get('skill'), v, warn, 'defaults.skills'),
  },
  perProject,
  projects,
  rules: { localTemplate: (v) => (v === null ? v : str(TEMPLATE_NAME)(v)) },
  ui: { theme: oneOf(THEMES), singleKeyShortcuts: bool, sidebar: oneOf(SIDEBARS) },
  compaction: { enabled: bool, pct: intIn(20, 95), window: oneOf([200000, 400000, 1000000, 'model']) },
  attachments: { keepDays: intIn(1, 30) },
  fit: { mode: oneOf(FIT_MODES) },
};

/** Walks SCHEMA: unknown keys dropped, bad values replaced by defaults; every deviation is a warning. */
function validate(raw, schema = SCHEMA, dflt = defaults(), warnings = [], prefix = '') {
  const warn = (m) => warnings.push(m);
  const out = {};
  const src = isPlainObject(raw) ? raw : {};
  for (const k of Object.keys(src)) if (!hasOwn(schema, k)) warn(`unknown key ${prefix}${clean(k, 40) ?? '?'} dropped`);
  for (const k of Object.keys(schema)) {
    const node = schema[k];
    if (typeof node === 'function') {
      const v = hasOwn(src, k) ? node(src[k], warn) : undefined;
      if (v === undefined) {
        if (hasOwn(src, k)) warn(`${prefix}${k} invalid, default used`);
        out[k] = dflt[k];
      } else out[k] = v;
    } else {
      if (hasOwn(src, k) && !isPlainObject(src[k])) warn(`${prefix}${k} invalid, default used`);
      out[k] = validate(src[k], node, dflt[k], warnings, `${prefix}${k}.`);
    }
  }
  return out;
}

function configFile(env) {
  return path.join(configDir(env), 'config.json');
}

/**
 * 0.3.3 and older kept plugin lists in `plugins.perProject: { key: [names] }`; 0.3.4 keeps them in `perProject[key].plugins`.
 * The legacy group is converted when `perProject` is absent and dropped silently either way; the next save writes the new shape.
 */
function migrate(raw) {
  if (!isPlainObject(raw) || !hasOwn(raw, 'plugins') || !isPlainObject(raw.plugins)) return raw;
  const { plugins: legacy, ...rest } = raw;
  if (!hasOwn(rest, 'perProject') && isPlainObject(legacy.perProject)) {
    rest.perProject = Object.fromEntries(Object.entries(legacy.perProject).map(([k, list]) => [k, Array.isArray(list) ? { plugins: list } : list]));
  }
  return rest;
}

/** Never throws: a missing, unreadable or tampered file yields defaults plus warnings. */
export async function loadConfig(env = process.env) {
  const file = configFile(env);
  const warnings = [];
  let raw = {};
  try {
    raw = JSON.parse(await readHead(file, CONFIG_MAX));
  } catch (err) {
    if (err.code !== 'ENOENT') warnings.push(`config.json unreadable (${err.code || 'invalid JSON'}), defaults used`);
  }
  return { config: validate(migrate(raw), SCHEMA, defaults(), warnings), warnings, file };
}

// Mutations (read-modify-write of config.json) of this process run one at a time, so concurrent API calls cannot lose
// each other's update. Across processes the last atomic rename wins.
let queue = Promise.resolve();
function serial(fn) {
  const run = queue.then(fn);
  queue = run.catch(() => {}); // a failed mutation must not block the next one
  return run;
}

/** Re-validates and writes config.json (0600) through fwrite; returns the file path. Runs inside the queue. */
async function writeConfig(config, env) {
  const warnings = [];
  const valid = validate(config, SCHEMA, defaults(), warnings);
  if (warnings.length) throw Object.assign(new Error(warnings.join('; ')), { code: 'EINVAL', warnings });
  const text = `${JSON.stringify(valid, null, 2)}\n`;
  // 0.6.0 (PS, P2a): loadConfig reads at most CONFIG_MAX bytes, so a larger file would load as garbage and reset every setting.
  // `configFull` tells this refusal apart from any other EFBIG.
  if (Buffer.byteLength(text) > CONFIG_MAX) throw Object.assign(new Error(CONFIG_FULL), { code: 'EFBIG', configFull: true });
  const dir = await ensureDir(configDir(env));
  return writeAtomic(dir, 'config.json', text);
}

/** Re-validates and writes config.json (0600) through fwrite; returns the file path. */
export function saveConfig(config, env = process.env) {
  return serial(() => writeConfig(config, env));
}

/** Registers a project dir (realpath; existing dir); returns the existing entry on a duplicate. */
export function addProject(dir, env = process.env) {
  return serial(async () => {
    if (typeof dir !== 'string' || !path.isAbsolute(dir)) throw Object.assign(new Error('project dir must be absolute'), { code: 'EPATH' });
    const real = await fs.realpath(dir);
    if (!(await fs.stat(real)).isDirectory()) throw Object.assign(new Error('not a directory'), { code: 'ENOTDIR' });
    const key = keyFor(real);
    const { config } = await loadConfig(env);
    const existing = config.projects.find((p) => p.key === key);
    if (existing) return existing;
    const name = clean(path.basename(real), 255) ?? key;
    const project = { key, dir: real, name, addedAt: new Date().toISOString() };
    config.projects.push(project);
    await writeConfig(config, env);
    return project;
  });
}

/** Removes a project and its per-project config; true when something was removed. */
export function removeProject(key, env = process.env) {
  return serial(async () => {
    if (!isProjectKey(key)) throw bad('invalid project key');
    const { config } = await loadConfig(env);
    const before = config.projects.length;
    config.projects = config.projects.filter((p) => p.key !== key);
    delete config.perProject[key];
    if (config.projects.length === before) return false;
    await writeConfig(config, env);
    return true;
  });
}

export async function listProjects(env = process.env) {
  return (await loadConfig(env)).config.projects;
}

/**
 * Merges a settings patch (every top-level key except `projects` and `perProject`; object groups merge one level deep)
 * and saves it. Throws EINVAL on any invalid or unknown value.
 */
export function updateSettings(patch, env = process.env) {
  return serial(async () => {
    if (!isPlainObject(patch)) throw bad('settings must be an object');
    if (hasOwn(patch, 'projects')) throw bad('projects are managed with nika projects add|remove');
    if (hasOwn(patch, 'perProject')) throw bad('per-project settings are saved on the project page');
    if (hasOwn(patch, 'defaults')) throw bad('plugin and skill defaults are saved one at a time'); // 0.6.0 (PS, P2a): setItemState
    if (patch.permissionMode === 'bypassPermissions') throw bad('bypassPermissions is never allowed');
    // own keys only: `__proto__` from JSON.parse must never reach the `next[k] =` assignment below
    for (const k of Object.keys(patch)) if (!hasOwn(SCHEMA, k)) throw bad(`unknown key ${clean(k, 40) ?? '?'}`);
    const { config } = await loadConfig(env);
    const next = { ...config };
    for (const k of Object.keys(patch)) {
      const node = SCHEMA[k];
      next[k] = typeof node !== 'function' && isPlainObject(patch[k]) && isPlainObject(config[k]) ? { ...config[k], ...patch[k] } : patch[k];
    }
    await writeConfig(next, env);
    return (await loadConfig(env)).config;
  });
}

/** The Settings models with the project's own ids laid over them: what nika starts and renders for that project. Pure. */
export function effectiveModels(config, key) {
  return Object.fromEntries(ROLES.map((role) => [role, config.perProject?.[key]?.models?.[role] ?? config.models[role]]));
}

/** The permission mode, pane placement and agent limit nika uses for one project: the project's own value, else Settings'. Pure. */
export function effectiveAgents(config, key) {
  const own = config.perProject?.[key];
  return {
    permissionMode: own?.permissionMode ?? config.permissionMode,
    panePlacement: own?.panePlacement ?? config.panePlacement,
    maxAgents: own?.maxAgents ?? config.limits.maxAgents,
  };
}

/** 0.6.0 (PS, P2a): one field's states for one project: the project's own state wins per item, else the Settings state, else absent. Pure. */
function effective(config, key, field) {
  const own = isProjectKey(key) && isPlainObject(config.perProject) && hasOwn(config.perProject, key) ? config.perProject[key] : undefined;
  const out = new Map();
  for (const [name, state] of Object.entries(config.defaults?.[field] ?? {})) out.set(name, { state, from: 'settings' });
  for (const [name, state] of Object.entries(own?.[field] ?? {})) out.set(name, { state, from: 'project' });
  return Object.fromEntries(sortIds([...out.keys()]).map((name) => [name, out.get(name)]));
}

/** 0.6.0 (PS, P2a): `{ [id]: { state: 'on'|'off', from: 'settings'|'project' } }` of one project, in sortIds order. Pure. */
export const effectivePlugins = (config, key) => effective(config, key, 'plugins');
/** 0.6.0 (PS, P2a): as effectivePlugins, over the skill states (the four SKILL_STATES). Pure. */
export const effectiveSkills = (config, key) => effective(config, key, 'skills');

/**
 * `{ plugins, skills, models, permissionMode, panePlacement, maxAgents }` of one project: `plugins` and `skills` are the project's own
 * state maps, {} when it has none (0.6.0, PS, P2a; a list before); `models` always has the four roles, each an id or null; each of the
 * last three is the project's own value or null ("use Settings").
 */
const projectConfig = (config, key) => ({
  plugins: { ...config.perProject[key]?.plugins },
  skills: { ...config.perProject[key]?.skills },
  models: Object.fromEntries(ROLES.map((role) => [role, config.perProject[key]?.models?.[role] ?? null])),
  ...Object.fromEntries(Object.keys(AGENT_ITEMS).map((item) => [item, config.perProject[key]?.[item] ?? null])),
});

/** Throws EINVAL on a bad key. */
export async function getProjectConfig(key, env = process.env) {
  if (!isProjectKey(key)) throw bad('invalid project key');
  return projectConfig((await loadConfig(env)).config, key);
}

/** The ids of a `{ models }` patch that have a value, in role order; undefined unless it has exactly the four roles, each a MODEL_ID or null. */
function modelPatch(v) {
  const ok = isPlainObject(v) && Object.keys(v).length === ROLES.length && ROLES.every((r) => hasOwn(v, r) && (v[r] === null || (typeof v[r] === 'string' && MODEL_ID.test(v[r]))));
  return ok ? Object.fromEntries(ROLES.filter((r) => v[r] !== null).map((r) => [r, v[r]])) : undefined;
}

/**
 * Sets one project's config. The patch is exactly one of `{ models: { orchestrator, reasoner, builder, scout } }` (each a MODEL_ID,
 * or null for "use the Settings default"), `{ permissionMode }`, `{ panePlacement }` or `{ maxAgents }` (a value, or null for "use
 * Settings"), so the dialogs never overwrite each other. `{ plugins }` and `{ skills }` are refused: since 0.6.0 (PS, P2a) each item
 * is saved alone with setItemState. Four model nulls and a null item remove their key; the entry goes when nothing is left in it.
 * bypassPermissions is refused. Runs in the serial queue, so two pages saving different projects cannot overwrite each other. Throws
 * EINVAL (bad key or patch) or ENOENT (not a registered project); returns the project's new `{ plugins, skills, models,
 * permissionMode, panePlacement, maxAgents }`.
 */
export function updateProjectConfig(key, patch, env = process.env) {
  return serial(async () => {
    if (!isProjectKey(key)) throw bad('invalid project key');
    // own keys only: an inherited or `__proto__` key never counts as a field
    const field = isPlainObject(patch) && Object.keys(patch).length === 1 ? Object.keys(patch)[0] : null;
    const isItem = field !== null && hasOwn(AGENT_ITEMS, field);
    if (field === 'plugins' || field === 'skills') throw bad('plugins and skills are saved one at a time'); // 0.6.0 (PS, P2a): setItemState
    if (field !== 'models' && !isItem) throw bad('patch must be one of { models }, { permissionMode }, { panePlacement } or { maxAgents }');
    if (field === 'permissionMode' && patch.permissionMode === 'bypassPermissions') throw bad('bypassPermissions is never allowed');
    const value = field === 'models' ? modelPatch(patch.models) : patch[field] === null ? null : AGENT_ITEMS[field](patch[field]); // null = "use Settings"
    if (value === undefined) throw bad(isItem ? AGENT_ITEM_HINT[field] : 'models must have orchestrator, reasoner, builder and scout, each a model id or null');
    const { config } = await loadConfig(env);
    if (!config.projects.some((p) => p.key === key)) throw Object.assign(new Error('project is not registered'), { code: 'ENOENT' });
    const entry = { ...config.perProject[key] };
    if (isItem ? value === null : Object.keys(value).length === 0) delete entry[field];
    else entry[field] = value;
    if (Object.keys(entry).length) config.perProject[key] = entry;
    else delete config.perProject[key];
    await writeConfig(config, env);
    return projectConfig(config, key);
  });
}

/** The project's saved orchestrator session id (a UUID), or null. Throws EINVAL on a bad key. */
export async function getOrchestrator(key, env = process.env) {
  if (!isProjectKey(key)) throw bad('invalid project key');
  return (await loadConfig(env)).config.perProject[key]?.orchestratorSessionId ?? null;
}

/**
 * Saves (a UUID) or forgets (null) the project's orchestrator session id; the plugin list beside it is untouched. Runs in the
 * serial queue. Throws EINVAL (bad key, or an id that is neither null nor a lowercase UUID) or ENOENT (not a registered project);
 * returns the new id or null.
 * 0.6.0 (RES): the run beside the id (`orchestratorRun`) names the conversation. A new id gets a new run; the same id keeps the run
 * it has (a missing one is left to ensureRun); null clears both. `keepRun`: a new id keeps the run in force, for a pick that moves
 * to the session that continues the same conversation.
 */
export function setOrchestrator(key, id, env = process.env, { keepRun = false } = {}) {
  return serial(async () => {
    if (!isProjectKey(key)) throw bad('invalid project key');
    if (id !== null && !(typeof id === 'string' && UUID.test(id))) throw bad('orchestrator must be a session id (a UUID) or null');
    const { config } = await loadConfig(env);
    if (!config.projects.some((p) => p.key === key)) throw Object.assign(new Error('project is not registered'), { code: 'ENOENT' });
    const entry = { ...config.perProject[key] };
    if (id) {
      if (entry.orchestratorSessionId !== id && !keepRun) entry.orchestratorRun = newRun();
      entry.orchestratorSessionId = id;
    } else {
      delete entry.orchestratorSessionId;
      delete entry.orchestratorRun;
    }
    if (Object.keys(entry).length) config.perProject[key] = entry;
    else delete config.perProject[key];
    await writeConfig(config, env);
    return id;
  });
}

/**
 * 0.6.0 (RES): the run of the pick `expectedPick`, made when it has none; null, with nothing written, when that is not the saved pick
 * (any more). It never changes the pick. The comparison and the write are one turn of the queue, so a pick saved or cleared meanwhile
 * is never undone. Throws EINVAL on a bad key.
 */
export function ensureRun(key, expectedPick, env = process.env) {
  return serial(async () => {
    if (!isProjectKey(key)) throw bad('invalid project key');
    if (typeof expectedPick !== 'string' || !UUID.test(expectedPick)) return null; // never `undefined === undefined` of a project with no pick
    const { config } = await loadConfig(env);
    const entry = config.perProject[key];
    if (entry?.orchestratorSessionId !== expectedPick) return null;
    if (entry.orchestratorRun) return entry.orchestratorRun; // loadConfig kept it, so it is a RUN_ID
    const run = newRun();
    config.perProject[key] = { ...entry, orchestratorRun: run };
    await writeConfig(config, env);
    return run;
  });
}

/** 0.6.0 (PS, P2a): an EINVAL whose `detail` (EKIND, ENAME or ESTATE) names the field that is wrong. */
const invalid = (detail, m) => Object.assign(new Error(m), { code: 'EINVAL', detail });

/**
 * 0.6.0 (PS, P2a): sets (a state) or removes (null: Not set at Settings, Use Settings at a project) the state of one plugin or skill.
 * `level` is 'settings' (with `key` null) or 'project' (with a registered PROJECT_KEY); `kind` is 'plugin' or 'skill'. Runs in the
 * serial queue. Throws EINVAL (a bad level or key; `detail` EKIND, ENAME or ESTATE for a bad kind, name or state), ENOENT (not a
 * registered project), ECOUNT (a new item while that map already holds 200) or EFBIG (the file would pass 256 KB); nothing is
 * written then. A project entry is created on its first item; an empty map or entry is not kept. Returns that level's
 * `{ plugins, skills }` after the write. Whether the item is installed or found is the route's check: the store never reads
 * Claude's folder.
 */
export function setItemState(level, key, kind, name, state, env = process.env) {
  return serial(async () => {
    if (level !== 'settings' && level !== 'project') throw bad('level must be settings or project');
    if (level === 'settings' ? key !== null : !isProjectKey(key)) throw bad(level === 'settings' ? 'Settings take no project key' : 'invalid project key');
    const spec = ITEM_KINDS.get(kind);
    if (!spec) throw invalid('EKIND', 'kind must be plugin or skill');
    if (!itemName(spec, name)) throw invalid('ENAME', kind === 'plugin' ? 'name must be a plugin like name@marketplace' : 'name must be a skill name');
    if (state !== null && !spec.states.includes(state)) throw invalid('ESTATE', `state must be one of ${spec.states.join(', ')}, or null`);
    const { config } = await loadConfig(env);
    if (level === 'project' && !config.projects.some((p) => p.key === key)) throw Object.assign(new Error('project is not registered'), { code: 'ENOENT' });
    const holder = level === 'settings' ? { ...config.defaults } : { ...config.perProject[key] };
    const map = { ...holder[spec.field] };
    if (state === null) delete map[name];
    else {
      if (!hasOwn(map, name) && Object.keys(map).length >= spec.max) throw Object.assign(new Error(`at most ${spec.max} ${spec.field} can have a state here`), { code: 'ECOUNT' });
      map[name] = state;
    }
    if (level === 'settings') config.defaults = { ...holder, [spec.field]: map };
    else {
      if (Object.keys(map).length) holder[spec.field] = map;
      else delete holder[spec.field];
      if (Object.keys(holder).length) config.perProject[key] = holder;
      else delete config.perProject[key];
    }
    await writeConfig(config, env);
    const now = level === 'settings' ? config.defaults : config.perProject[key];
    return { plugins: { ...now?.plugins }, skills: { ...now?.skills } };
  });
}
