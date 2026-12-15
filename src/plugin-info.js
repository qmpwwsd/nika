// What nika shows of one installed plugin (0.6.0, PS, P2a; GET /api/app/plugins/info): a few fields of its plugin.json, the
// non-sensitive part of its option schema, and its components counted from folders. The plugin cache is agent-writable: the
// folder comes from nika's own listing (listPluginDirs, inside <claude dir>/plugins/cache), plugin.json is the one file opened
// (fsafe: no symlink, regular, user-owned, one link, at most 64 KB), every other check is an lstat, and every answer is built
// from an allow-list. No path, hook, server definition or sensitive option ever leaves this module.
import fs from 'node:fs/promises';
import path from 'node:path';
import { openRegular, isRealDir } from './fsafe.js';
import { PLUGIN_NAME } from './ids.js';
import { clean } from './text.js';
import { listInstalled, listPluginDirs } from './collect/plugins.js';

const MANIFEST_MAX = 65536;
const OPTIONS_MAX = 50; // userConfig keys looked at
const OPTION_KEY = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/;
const OPTION_TYPES = ['string', 'number', 'boolean', 'directory', 'file'];
const CHOICES_MAX = 20;
const ENTRIES_MAX = 200; // folder entries looked at per component folder

const hasOwn = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
const isPlain = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const isFile = (p) => fs.lstat(p).then((st) => st.isFile(), () => false);
const finite = (v) => typeof v === 'number' && Number.isFinite(v);

/** The message of each 409 `refused` code. Fixed texts: an OS message would name the folder. */
export const REFUSED = Object.freeze({
  ESYMLINK: 'plugin.json or its folder is a symlink, so nika does not read it.',
  ENOTDIR: '.claude-plugin is not a folder, so nika does not read it.',
  ENOTREG: 'plugin.json is not a regular file, so nika does not read it.',
  ENLINK: 'plugin.json has more than one link, so nika does not read it.',
  EOWNER: 'plugin.json belongs to another user, so nika does not read it.',
  EFBIG: 'plugin.json is larger than 64 KB, so nika does not read it.',
  EMANIFEST: 'plugin.json is not a JSON object.',
  EIO: 'plugin.json cannot be read.',
});

const answer = (status, body) => ({ status, body });
const refuse = (code) => answer(409, { error: 'refused', code, message: REFUSED[code] });
class Refusal extends Error {
  constructor(code) {
    super(code);
    this.refusal = code;
  }
}

/** The parsed plugin.json (a plain object), or null when `.claude-plugin` or plugin.json is absent. Throws a Refusal. */
async function readManifest(dir) {
  const folder = path.join(dir, '.claude-plugin');
  let st;
  try {
    st = await fs.lstat(folder);
  } catch (err) {
    if (err.code === 'ENOENT') return null;
    throw new Refusal('EIO');
  }
  if (st.isSymbolicLink()) throw new Refusal('ESYMLINK');
  if (!st.isDirectory()) throw new Refusal('ENOTDIR');
  let opened;
  try {
    opened = await openRegular(path.join(folder, 'plugin.json'));
  } catch (err) {
    if (err.code === 'ENOENT') return null;
    if (err.code === 'ELOOP') throw new Refusal('ESYMLINK');
    throw new Refusal(hasOwn(REFUSED, err.code) ? err.code : 'EIO');
  }
  let buf;
  try {
    if (opened.st.size > MANIFEST_MAX) throw new Refusal('EFBIG'); // before a byte is read
    buf = Buffer.alloc(opened.st.size);
    const { bytesRead } = await opened.handle.read(buf, 0, buf.length, 0);
    buf = buf.subarray(0, bytesRead);
  } finally {
    await opened.handle.close();
  }
  // the folder is checked again after the read: one swapped for a link meanwhile could have sent the read elsewhere
  if (!(await isRealDir(folder))) throw new Refusal('ESYMLINK');
  let manifest;
  try {
    manifest = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(buf));
  } catch {
    throw new Refusal('EMANIFEST');
  }
  if (!isPlain(manifest)) throw new Refusal('EMANIFEST');
  return manifest;
}

/**
 * The non-sensitive options of a userConfig (the first 50 own keys), and how many are sensitive. An option whose own `sensitive`
 * is anything but exactly `false` is counted and nothing else of it is kept.
 */
function optionsOf(userConfig) {
  const options = [];
  let sensitiveCount = 0;
  if (!isPlain(userConfig)) return { options, sensitiveCount };
  for (const key of Object.keys(userConfig).slice(0, OPTIONS_MAX)) {
    const v = userConfig[key];
    if (!OPTION_KEY.test(key) || !isPlain(v)) continue;
    if (hasOwn(v, 'sensitive') && v.sensitive !== false) {
      sensitiveCount += 1;
      continue;
    }
    if (!OPTION_TYPES.includes(v.type)) continue;
    const option = {
      key,
      type: v.type,
      title: clean(v.title, 100),
      description: clean(v.description, 300),
      required: v.required === true,
      multiple: v.multiple === true,
    };
    const dflt = typeof v.default === 'string' ? clean(v.default, 200) : finite(v.default) || typeof v.default === 'boolean' ? v.default : null;
    if (dflt !== null) option.default = dflt;
    if (finite(v.min)) option.min = v.min;
    if (finite(v.max)) option.max = v.max;
    if (Array.isArray(v.options)) {
      const choices = v.options.filter((o) => typeof o === 'string').map((o) => clean(o, 100)).filter((o) => o !== null).slice(0, CHOICES_MAX);
      if (choices.length) option.options = choices;
    }
    options.push(option);
  }
  return { options, sensitiveCount };
}

/** How many entries of `dir` (a real folder; the first 200 looked at) pass `keep`; 0 when it is missing or a link. */
async function count(dir, keep) {
  if (!(await isRealDir(dir))) return 0;
  let found = 0;
  let seen = 0;
  try {
    for await (const e of await fs.opendir(dir)) {
      if (seen++ >= ENTRIES_MAX) break;
      if (await keep(e)) found += 1;
    }
  } catch { /* gone while listed: what was counted stands */ }
  return found;
}

async function componentsOf(dir, manifest) {
  const has = (k) => manifest !== null && hasOwn(manifest, k);
  const md = (e) => e.isFile() && e.name.endsWith('.md');
  return {
    skills: await count(path.join(dir, 'skills'), (e) => e.isDirectory() && isFile(path.join(dir, 'skills', e.name, 'SKILL.md'))),
    commands: await count(path.join(dir, 'commands'), md),
    agents: await count(path.join(dir, 'agents'), md),
    hooks: has('hooks') || ((await isRealDir(path.join(dir, 'hooks'))) && (await isFile(path.join(dir, 'hooks', 'hooks.json')))),
    mcpServers: has('mcpServers') || (await isFile(path.join(dir, '.mcp.json'))),
    lspServers: has('lspServers') || (await isFile(path.join(dir, '.lsp.json'))),
    customPaths: has('commands') || has('agents') || has('skills'),
  };
}

/**
 * 0.6.0 (PS, P2a): `{ status, body }` for GET /api/app/plugins/info?name=<id>. `claudeDir` comes from nika's own config. 400
 * `invalid` ENAME (not PLUGIN_NAME), 404 `not-installed` (no usable install record), 404 `no-cache` (no folder inside the cache),
 * 409 `refused` (REFUSED codes), else 200 `{ id, marketplace, manifest, name, version, description, author, components, options,
 * sensitiveCount, installed: { user, here, other } }`. `projectDir` (a registered project's folder, from nika's own config) gives
 * `here` its scope there; without it `here` is null.
 */
export async function pluginInfo(claudeDir, name, projectDir) {
  if (typeof name !== 'string' || !PLUGIN_NAME.test(name)) return answer(400, { error: 'invalid', code: 'ENAME', message: 'name must be a plugin like name@marketplace' });
  const record = (await listInstalled(claudeDir, projectDir)).find((r) => r.id === name);
  if (!record) return answer(404, { error: 'not-installed', message: 'this plugin is not installed' });
  const dir = (await listPluginDirs(claudeDir)).find((p) => p.name === name)?.installPath;
  if (!dir) return answer(404, { error: 'no-cache', message: "nika cannot find this plugin's folder" });
  let manifest;
  try {
    manifest = await readManifest(dir);
  } catch (err) {
    if (err instanceof Refusal) return refuse(err.refusal);
    throw err;
  }
  const at = name.lastIndexOf('@');
  const m = manifest ?? {};
  return answer(200, {
    id: name,
    marketplace: name.slice(at + 1),
    manifest: manifest !== null,
    name: clean(m.name, 100) ?? name.slice(0, at),
    version: clean(m.version, 40),
    description: clean(m.description, 500),
    author: isPlain(m.author) ? clean(m.author.name, 100) : null,
    components: await componentsOf(dir, manifest),
    ...optionsOf(m.userConfig),
    installed: { user: record.user, here: record.here, other: record.other },
  });
}
