// Installed Claude Code plugins. `listPlugins` returns names only, for the per-project plugin picker: values of
// installed_plugins.json (paths, versions, anything else) are never read there. `listPluginDirs` additionally reads
// each record's `installPath`, and nothing else, for the command collector. `listInstalled` (0.6.0, PS, P2a) reads each
// record's `scope`, `version` and `projectPath`, and nothing else; the path is only compared, never returned. No settings,
// hooks or keys are touched (project-rules section 4).
import fs from 'node:fs/promises';
import path from 'node:path';
import { openRegular, readAt } from '../fsafe.js';
import { PLUGIN_NAME, sortIds } from '../ids.js';
import { clean } from '../text.js';

const MAX_BYTES = 1024 * 1024;
const MAX_NAMES = 200;
const MAX_RECORDS = 20; // install records looked at per plugin key

/** The `plugins` object of <claudeDir>/plugins/installed_plugins.json; null when missing, unsafe, oversized or not an object. */
async function readInstalled(claudeDir) {
  let opened;
  try {
    opened = await openRegular(path.join(claudeDir, 'plugins', 'installed_plugins.json'));
    if (opened.st.size > MAX_BYTES) return null;
    const plugins = JSON.parse(await readAt(opened.handle, 0, opened.st.size))?.plugins;
    return plugins && typeof plugins === 'object' && !Array.isArray(plugins) ? plugins : null;
  } catch {
    return null;
  } finally {
    await opened?.handle.close();
  }
}

const sortedNames = (plugins) => Object.keys(plugins).filter((k) => PLUGIN_NAME.test(k)).sort().slice(0, MAX_NAMES);

/** Sorted `name@marketplace` keys of `plugins` in <claudeDir>/plugins/installed_plugins.json; [] when missing or invalid. */
export async function listPlugins(claudeDir) {
  const plugins = await readInstalled(claudeDir);
  return plugins ? sortedNames(plugins) : [];
}

/**
 * `{ name, installPath }` per installed plugin key, sorted, ≤ 200. installPath comes from the first install record
 * whose `installPath` is an absolute path that resolves (symlinks followed) strictly inside <claudeDir>/plugins/cache,
 * and is returned in its resolved form; a plugin with no such record is left out. No other record field is read.
 */
export async function listPluginDirs(claudeDir) {
  const plugins = await readInstalled(claudeDir);
  if (!plugins) return [];
  let cache;
  try {
    cache = await fs.realpath(path.join(claudeDir, 'plugins', 'cache'));
  } catch {
    return [];
  }
  const out = [];
  for (const name of sortedNames(plugins)) {
    const records = Array.isArray(plugins[name]) ? plugins[name].slice(0, MAX_RECORDS) : [];
    for (const record of records) {
      const p = record?.installPath;
      if (typeof p !== 'string' || !path.isAbsolute(p)) continue;
      try {
        const real = await fs.realpath(p);
        if (!real.startsWith(cache + path.sep)) continue;
        out.push({ name, installPath: real });
        break;
      } catch { /* missing path: try the next record */ }
    }
  }
  return out;
}

const SCOPES = ['user', 'project', 'local'];

/**
 * 0.6.0 (PS, P2a): `[{ id, version, user, here, other }]` of the installed plugins, at most 200, in sortIds order. Of each install
 * record (the first 20 per id) only `scope` (user, project or local, else the record is skipped), `version` (clean, 40) and
 * `projectPath` (a string, else a project or local record is skipped) are read. `user`: a user record. `here`: 'local' or 'project'
 * when such a record's path is the project folder (equal as given, or after realpath; local wins), else null. `other`: a project or
 * local record for another folder (every one when no project is given). `version` comes from the record behind `here`, else the
 * user record, else the first usable one. An id with no usable record is left out. Paths are never returned.
 */
export async function listInstalled(claudeDir, projectDir) {
  const plugins = await readInstalled(claudeDir);
  if (!plugins) return [];
  let projectReal = null;
  if (typeof projectDir === 'string') {
    try {
      projectReal = await fs.realpath(projectDir);
    } catch { /* a project folder that is gone matches nothing */ }
  }
  const reals = new Map(); // each distinct path is resolved once
  const isHere = async (p) => {
    if (projectReal === null) return false;
    if (p === projectReal) return true;
    if (!path.isAbsolute(p)) return false;
    if (!reals.has(p)) reals.set(p, await fs.realpath(p).catch(() => null));
    return reals.get(p) === projectReal;
  };
  const out = [];
  for (const id of sortIds(Object.keys(plugins).filter((k) => PLUGIN_NAME.test(k)))) {
    const records = Array.isArray(plugins[id]) ? plugins[id].slice(0, MAX_RECORDS) : [];
    const row = { id, version: null, user: false, here: null, other: false };
    const versions = {};
    let usable = false;
    for (const record of records) {
      const scope = record?.scope;
      if (!SCOPES.includes(scope)) continue;
      const version = clean(record.version, 40);
      if (scope === 'user') {
        row.user = true;
        versions.user ??= version;
      } else {
        if (typeof record.projectPath !== 'string') continue;
        if (await isHere(record.projectPath)) versions[scope] ??= version;
        else row.other = true;
      }
      if (!usable) versions.first = version;
      usable = true;
    }
    if (!usable) continue;
    row.here = 'local' in versions ? 'local' : 'project' in versions ? 'project' : null;
    row.version = row.here ? versions[row.here] : 'user' in versions ? versions.user : versions.first;
    out.push(row);
    if (out.length === MAX_NAMES) break;
  }
  return out;
}
