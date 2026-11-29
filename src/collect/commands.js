// Slash commands and skills for the session window's `/` palette (GET /api/app/commands, contract api-app.md).
// Every folder here is agent-writable (T22): names are checked against COMMAND_NAME, files are read through fsafe
// (no symlinks, regular user-owned files), only the first 4 KB of each, frontmatter only, text through clean().
// Bodies are never read and no path leaves this module.
import fs from 'node:fs/promises';
import path from 'node:path';
import { readHead, isRealDir } from '../fsafe.js';
import { COMMAND_NAME, SKILL_NAME, sortIds } from '../ids.js';
import { clean } from '../text.js';
import { BUILTIN_COMMANDS } from '../commands-builtin.js';
import { listPluginDirs } from './plugins.js';
import { lru } from '../util.js';

const HEAD_BYTES = 4096;
const MAX_FILES = 200; // per folder
const MAX_ENTRIES = 1000; // in total, built-ins included
const MAX_OPENS = 2000; // files opened per scan, whatever they turn out to hold; the entries found so far are returned
const TEXT_MAX = 200;
const CACHE_MS = 10_000;
const CACHE_MAX = 16; // listings kept: a listing is reused for 10 s only, so this is more projects than ever ask within that time
const ORDERINGS_MAX = 8; // orderings kept with one scan (one per applied list asked for within its 10 s)
const SKILL_ROWS_MAX = 500; // 0.6.0 (PS, P2a): rows of listSkills
const SKILL_TEXT_MAX = 300; // 0.6.0 (PS, P2a): a skill's description in listSkills

const KEY_LINE = /^([A-Za-z_][\w-]*):(?:[ \t]+(.*))?$/;
const BLOCK_HEADER = /^[>|][+-]?\d?$/;

function scalar(raw) {
  const v = raw.trim();
  if (BLOCK_HEADER.test(v)) return ''; // only `description` reads its block (see parseFrontmatter)
  const quoted = /^(["'])(.*)\1$/.exec(v);
  return quoted ? quoted[2] : v;
}

/**
 * `key: value` scalars between a leading `---` line and the next `---` line, quotes stripped. `description` may be a
 * folded or literal block (`>`, `>-`, `|`, `|-`): the more-indented lines after it, joined with one space. Indented
 * lines elsewhere, list items, comments and anything else are ignored.
 * Returns {} when the text does not start with `---` (no frontmatter) and null when it does but the block is never
 * closed: a head cut off before the closing line may have hidden a `user-invocable: false`, so the caller skips the file.
 */
export function parseFrontmatter(text) {
  if (typeof text !== 'string') return {};
  const lines = text.split(/\r?\n/);
  if (lines[0].trimEnd() !== '---') return {};
  const end = lines.findIndex((l, i) => i > 0 && l.trimEnd() === '---');
  if (end < 0) return null;
  const block = lines.slice(1, end);
  const pairs = [];
  for (let i = 0; i < block.length; i += 1) {
    const m = KEY_LINE.exec(block[i]);
    if (!m) continue;
    let value = scalar(m[2] ?? '');
    if (m[1] === 'description' && BLOCK_HEADER.test((m[2] ?? '').trim())) {
      const parts = [];
      while (i + 1 < block.length && /^(?:[ \t]|\s*$)/.test(block[i + 1])) parts.push(block[i += 1].trim());
      value = parts.filter(Boolean).join(' ');
    }
    pairs.push([m[1], value]);
  }
  return Object.fromEntries(pairs); // fromEntries defines own properties, so a `__proto__` key cannot change the prototype
}

/**
 * Frontmatter of a safe regular file; null when the file is missing, a symlink, otherwise unsafe, or its frontmatter never
 * closes. Under a `boundary` the folder the file sits in is resolved again after the read: a folder swapped for a link
 * since it was checked (T22) would have let the read leave the boundary, so such an entry is dropped.
 */
async function frontmatterOf(file, scan, boundary) {
  scan.opens += 1;
  try {
    const fm = parseFrontmatter(await readHead(file, HEAD_BYTES));
    return boundary && !(await realInside(path.dirname(file), boundary)) ? null : fm;
  } catch {
    return null;
  }
}

/** Sorted names of the entries of `dir` that pass `keep`, at most MAX_FILES; [] when the folder is missing. */
async function names(dir, keep) {
  try {
    return (await fs.readdir(dir, { withFileTypes: true })).filter(keep).map((d) => d.name).sort().slice(0, MAX_FILES);
  } catch {
    return [];
  }
}

const realOrNull = (p) => fs.realpath(p).catch(() => null);

/** The real path of `p` when it resolves (symlinks followed) strictly inside the real directory `root`, else null. */
async function realInside(p, root) {
  const real = await realOrNull(p);
  return real !== null && real.startsWith(root + path.sep) ? real : null;
}

function entryOf(fm, name) {
  if (!COMMAND_NAME.test(name) || fm['user-invocable']?.toLowerCase() === 'false') return null;
  return { name, description: clean(fm.description, TEXT_MAX) ?? '', argHint: clean(fm['argument-hint'], TEXT_MAX) ?? '' };
}

/**
 * `<src.base>/commands` or `<src.base>/skills`, or null when it may not be read. A source with a `boundary` (project and
 * plugin sources: their folders are agent-writable, T22) must resolve inside it, and the answer is that resolved path, which
 * is what everything below walks from; with `realDirs` the folder must also be a real directory, not a link. Without a
 * boundary (the user's own config dir) links are followed: dotfile managers use them.
 */
async function container(src, name) {
  const dir = path.join(src.base, name);
  if (!src.boundary) return dir;
  if (src.realDirs && !(await isRealDir(dir))) return null;
  return realInside(dir, src.boundary);
}

/**
 * Calls `visit(fm, folder)` for each skill folder of one source (`<base>/skills/<folder>/SKILL.md`), in name order, while
 * `more()` holds. A skill folder may be a symlink (skill installers link folders), but under a boundary it must resolve
 * inside it; its SKILL.md may never be a link (fsafe). The palette and listSkills (0.6.0, PS, P2a) share this walk.
 */
async function eachSkill(src, scan, more, visit) {
  const skills = await container(src, 'skills');
  if (!skills) return;
  for (const folder of await names(skills, (d) => d.isDirectory() || d.isSymbolicLink())) {
    if (!more()) break;
    const dir = src.boundary ? await realInside(path.join(skills, folder), src.boundary) : path.join(skills, folder);
    if (!dir) continue;
    const fm = await frontmatterOf(path.join(dir, 'SKILL.md'), scan, src.boundary);
    if (fm) visit(fm, folder);
  }
}

/**
 * Entries of one source (`<base>/skills/<folder>/SKILL.md`, `<base>/commands/<file>.md`), at most `limit`. A skill wins
 * over a command of the same name; a hidden skill (`user-invocable: false`) is not an entry, so it does not shadow one.
 */
async function readSource(src, scan, limit) {
  const found = new Map();
  const add = (e) => { if (e && !found.has(e.name)) found.set(e.name, e); };
  const spent = () => found.size >= limit || scan.opens >= MAX_OPENS;
  await eachSkill(src, scan, () => !spent(), (fm, folder) => add(entryOf(fm, fm.name || folder)));
  const commands = await container(src, 'commands');
  if (commands) {
    for (const file of await names(commands, (d) => d.isFile() && d.name.endsWith('.md'))) {
      if (spent()) break;
      const fm = await frontmatterOf(path.join(commands, file), scan, src.boundary);
      if (fm) add(entryOf(fm, file.slice(0, -'.md'.length)));
    }
  }
  return [...found.values()];
}

/**
 * Appends the entries of one source to `out`; plugin entries are named `<plugin>:<name>` and the first of a full name wins
 * (`seen`). `plugin` is `{ key, name }` for a plugin source: `key` is the installed `name@marketplace`, which `keys` remembers
 * for each of its entries (outside the entries themselves, so the key never reaches the answer).
 */
async function addSource(out, src, scan, source, plugin, seen, keys) {
  const room = MAX_ENTRIES - out.length;
  if (room <= 0) return;
  for (const e of await readSource(src, scan, room)) {
    const name = plugin ? `${plugin.name}:${e.name}` : e.name;
    if (seen?.has(name) || out.length >= MAX_ENTRIES) continue;
    seen?.add(name);
    const entry = plugin ? { ...e, name, source, plugin: plugin.name } : { ...e, source };
    if (plugin) keys.set(entry, plugin.key);
    out.push(entry);
  }
}

/**
 * What a scan finds: `entries` in scan order (built-ins, user, project, plugins), `keys` (plugin entry → its `name@marketplace`)
 * and `orderings` (applied list → the ordered answer, see `ordered`).
 */
async function scanAll(claudeDir, projectDir) {
  const scan = { opens: 0 };
  const keys = new Map();
  const entries = BUILTIN_COMMANDS.map(({ name, description, argHint, dialog }) => (
    { name, description, argHint: argHint ?? '', source: 'builtin', ...(dialog && { dialog }) }
  ));
  await addSource(entries, { base: claudeDir }, scan, 'user');
  const projectReal = projectDir ? await realOrNull(projectDir) : null;
  if (projectReal) await addSource(entries, { base: path.join(projectDir, '.claude'), boundary: projectReal, realDirs: true }, scan, 'project');
  const cacheReal = await realOrNull(path.join(claudeDir, 'plugins', 'cache'));
  if (cacheReal) {
    const seen = new Set();
    for (const { name, installPath } of await listPluginDirs(claudeDir)) {
      if (scan.opens >= MAX_OPENS || entries.length >= MAX_ENTRIES) break;
      await addSource(entries, { base: installPath, boundary: cacheReal }, scan, 'plugin', { key: name, name: name.split('@')[0] }, seen, keys);
    }
  }
  entries.forEach((e) => Object.freeze(e));
  return { entries: Object.freeze(entries), keys, orderings: new Map() };
}

/** The plugin keys of an applied list: its strings; anything that is not a list of them gives none. */
const appliedKeys = (applied) => (Array.isArray(applied) ? applied.filter((k) => typeof k === 'string') : []);

/**
 * The order the palette shows, from a scan and the plugins applied to the project (their `name@marketplace` keys, from nika's
 * own project config): project commands, personal commands, commands of the applied plugins, built-ins, then the commands of
 * every other installed plugin. Inside a group the scan order stays. A key that matches no installed plugin adds nothing, and
 * a key is matched whole, never by its plugin name. A new frozen array each time; the entries are the scan's own frozen objects.
 */
export function orderCommands({ entries, keys }, applied = []) {
  const on = new Set(appliedKeys(applied));
  const group = { project: [], user: [], applied: [], builtin: [], other: [] };
  for (const e of entries) {
    if (e.source === 'plugin') group[on.has(keys.get(e)) ? 'applied' : 'other'].push(e);
    else group[e.source].push(e);
  }
  return Object.freeze([...group.project, ...group.user, ...group.applied, ...group.builtin, ...group.other]);
}

const cache = lru(CACHE_MAX);
const inflight = new Map();

/** `orderCommands` once per applied list for one scan, so a repeated call returns the same frozen array while the scan is cached. */
function ordered(scan, applied) {
  const list = appliedKeys(applied);
  const id = JSON.stringify(list);
  let out = scan.orderings.get(id);
  if (!out) {
    if (scan.orderings.size >= ORDERINGS_MAX) scan.orderings.clear();
    out = orderCommands(scan, list);
    scan.orderings.set(id, out);
  }
  return out;
}

/**
 * Palette entries, frozen, in the order of `orderCommands`: project commands (only with `projectDir`), personal ones, those of
 * the plugins in `applied`, built-ins, then every other installed plugin's. `claudeDir`, `projectDir` and `applied` come from
 * the caller (nika's own project registry and config), never from a request. The scan is cached 10 s per claudeDir/projectDir
 * pair and calls that arrive during a scan share it; the order is applied per call, after the cache (and kept per applied
 * list with the scan), so one project's plugin list never reaches another and a newly applied list shows at once. `now` is
 * injectable for tests.
 */
export async function listCommands({ claudeDir, projectDir, applied = [], now = Date.now() }) {
  const key = `${claudeDir}\0${projectDir ?? ''}`;
  const hit = cache.get(key);
  if (hit && now - hit.at >= 0 && now - hit.at < CACHE_MS) return ordered(hit.scan, applied);
  if (!inflight.has(key)) {
    inflight.set(key, scanAll(claudeDir, projectDir)
      .then((scan) => { cache.set(key, { at: now, scan }); return scan; })
      .finally(() => inflight.delete(key)));
  }
  return ordered(await inflight.get(key), applied);
}

// 0.6.0 (PS, P2a): row -> { folder, headers } of listSkills. A WeakMap, not a property, so no answer built from a row can carry the
// project folder (rule 5: the path part a skill route uses comes from this walk, never from a request).
const details = new WeakMap();

/** One source's header of a skill: frontmatter only, through clean(). `user-invocable: false` and `disable-model-invocation: true` are read. */
const headerOf = (fm, name, source) => ({
  source,
  name,
  description: clean(fm.description, SKILL_TEXT_MAX) ?? '',
  argumentHint: clean(fm['argument-hint'], TEXT_MAX) ?? '',
  userInvocable: fm['user-invocable']?.toLowerCase() !== 'false',
  modelInvocable: fm['disable-model-invocation']?.toLowerCase() !== 'true',
});

/** `[{ name, folder, header }]` of one source's skills whose name passes `shape`, the first of a name winning, at most `limit`. */
async function skillsOf(src, scan, source, shape, limit) {
  const found = new Map();
  await eachSkill(src, scan, () => found.size < limit && scan.opens < MAX_OPENS, (fm, folder) => {
    const name = fm.name || folder;
    if (shape.test(name) && !found.has(name)) found.set(name, { name, folder, header: headerOf(fm, name, source) });
  });
  return [...found.values()];
}

/**
 * 0.6.0 (PS, P2a): the skills of Settings (no `projectDir`: user and plugin skills) or of one project, at most 500 rows:
 * `{ name, sources, description, userInvocable, modelInvocable }` per user or project skill name (sources 'user' and/or
 * 'project'; when both, the project's header gives the rest), in sortIds order, then `{ name, sources: [], plugin, ... }` per
 * plugin skill (`plugin` is its `name@marketplace`), in scan order. The same walk and boundaries as the palette (scanAll), but
 * only skills/ folders, hidden skills kept, and a user or project name must pass SKILL_NAME (a plugin skill's, COMMAND_NAME).
 * `claudeDir` and `projectDir` come from nika's own config, never from a request. The project folder and the per-source
 * headers stay in the server: skillDetails(row).
 */
export async function listSkills({ claudeDir, projectDir }) {
  const scan = { opens: 0 };
  const byName = new Map();
  const add = (list, source) => {
    for (const s of list) {
      const row = byName.get(s.name) ?? { sources: [], headers: [], folder: null };
      row.sources.push(source);
      row.headers.push(s.header);
      if (source === 'project') row.folder = s.folder;
      byName.set(s.name, row);
    }
  };
  add(await skillsOf({ base: claudeDir }, scan, 'user', SKILL_NAME, MAX_FILES), 'user');
  const projectReal = projectDir ? await realOrNull(projectDir) : null;
  if (projectReal) add(await skillsOf({ base: path.join(projectDir, '.claude'), boundary: projectReal, realDirs: true }, scan, 'project', SKILL_NAME, MAX_FILES), 'project');
  const out = [];
  const push = (row, headers, folder) => {
    out.push(row);
    details.set(row, { folder, headers });
  };
  const flags = (h) => ({ description: h.description, userInvocable: h.userInvocable, modelInvocable: h.modelInvocable });
  for (const name of sortIds([...byName.keys()]).slice(0, SKILL_ROWS_MAX)) {
    const { sources, headers, folder } = byName.get(name);
    push({ name, sources, ...flags(headers.at(-1)) }, headers, folder);
  }
  const cacheReal = await realOrNull(path.join(claudeDir, 'plugins', 'cache'));
  if (cacheReal) {
    for (const { name: id, installPath } of await listPluginDirs(claudeDir)) {
      if (out.length >= SKILL_ROWS_MAX || scan.opens >= MAX_OPENS) break;
      for (const s of await skillsOf({ base: installPath, boundary: cacheReal }, scan, 'plugin', COMMAND_NAME, SKILL_ROWS_MAX - out.length)) {
        push({ name: s.name, sources: [], plugin: id, ...flags(s.header) }, [s.header], null);
      }
    }
  }
  return out;
}

/** 0.6.0 (PS, P2a): `{ folder, headers }` of a row listSkills returned (folder: the project skill's folder name, else null), else null. */
export function skillDetails(row) {
  const d = details.get(row);
  return d ? { folder: d.folder, headers: d.headers.map((h) => ({ ...h })) } : null;
}
