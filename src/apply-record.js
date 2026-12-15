// 0.6.0 (PS, P2AU): nika's own per-project Apply record, `<projectStateDir(key)>/apply-record.json`:
// `{ "v": 1, "plugins": { "<PLUGIN_NAME>": true|false }, "skills": { "<SKILL_NAME>": "<one of SKILL_STATES>" } }`, the enabledPlugins and
// skillOverrides entries the last successful rules apply wanted, plus the recorded ones it kept while the file still held them (K2).
// A later apply removes such an entry from settings.local.json only while the
// file still holds the recorded value (src/rules.js), and before its first write it cuts the record to the entries it keeps with the
// same value (a cut it cannot write refuses the apply, RECORD_NOT_UPDATED). The file is nika's own, but any local process of the user can edit it (rule 10), so it is
// read like every agent-writable file: through fsafe (no symlink, a regular single-link file owned by the user, at most 64 KB) and parsed
// strictly. Anything else is ignored as a whole with one warning, so nothing is removed. Writes go through fwrite (0600 file, 0700 folder,
// atomic). The warnings are fixed text: never a path or an error message.
import path from 'node:path';
import { ensureDir, writeAtomic } from './fwrite.js';
import { projectStateDir } from './paths.js';
import { PLUGIN_NAME, SKILL_NAME, SKILL_STATES } from './ids.js';
import { readText } from './project-save.js';

export const RECORD_FILE = 'apply-record.json';
export const RECORD_MAX = 64 * 1024;
export const RECORD_UNREADABLE = 'the apply record cannot be read; nothing is removed';
export const RECORD_NOT_SAVED = 'the apply record was not saved; a later Not set may not undo this Apply';
export const RECORD_NOT_UPDATED = 'nika could not update its apply record, so nothing was written'; // no final period, like the other refusals: the page adds its own

const FORBIDDEN = new Set(['__proto__', 'constructor', 'prototype']);
const TOP = ['plugins', 'skills', 'v'];
/** Per part: the key's pattern and the value's check. */
const CHECKS = {
  plugins: { key: PLUGIN_NAME, value: (v) => typeof v === 'boolean' },
  skills: { key: SKILL_NAME, value: (v) => SKILL_STATES.includes(v) },
};

const isPlain = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);

/** True when `part` is a plain object whose every own key and value pass the checks of `kind`; no forbidden key. */
function validPart(part, kind) {
  if (!isPlain(part)) return false;
  const { key, value } = CHECKS[kind];
  return Object.keys(part).every((k) => !FORBIDDEN.has(k) && key.test(k) && value(part[k]));
}

/** True for exactly `{ v: 1, plugins, skills }` with valid parts. */
function validRecord(doc) {
  return isPlain(doc) && Object.keys(doc).sort().join() === TOP.join() && doc.v === 1 && validPart(doc.plugins, 'plugins') && validPart(doc.skills, 'skills');
}

/**
 * The record of project `key`: `{ record: { plugins, skills }, warning: null }`; `{ record: null, warning: null }` when there is none;
 * `{ record: null, warning: RECORD_UNREADABLE }` for anything that cannot be read safely or does not parse strictly. Never throws.
 */
export async function readRecord(key, env) {
  const unreadable = { record: null, warning: RECORD_UNREADABLE };
  let text;
  try {
    text = await readText(path.join(projectStateDir(key, env), RECORD_FILE), RECORD_MAX); // fsafe, bounded by the fstat size, UTF-8 checked
  } catch {
    return unreadable;
  }
  if (text === null) return { record: null, warning: null };
  let doc;
  try {
    doc = JSON.parse(text);
  } catch {
    return unreadable;
  }
  if (!validRecord(doc)) return unreadable;
  return { record: { plugins: { ...doc.plugins }, skills: { ...doc.skills } }, warning: null };
}

/**
 * Replaces the record of project `key` with `want` (`{ plugins, skills }`, what this apply wanted plus what it carried). A `want` that fails the read checks, or
 * a record over 64 KB (EFBIG), is refused before anything is written, so the old record stays. Throws on any failure (the caller turns it
 * into RECORD_NOT_SAVED).
 */
export async function writeRecord(key, env, want) {
  const body = { v: 1, plugins: want?.plugins, skills: want?.skills };
  if (!validRecord(body)) throw Object.assign(new Error('not a valid apply record'), { code: 'EINVAL' });
  const text = `${JSON.stringify(body)}\n`;
  if (Buffer.byteLength(text) > RECORD_MAX) throw Object.assign(new Error('the apply record is too large'), { code: 'EFBIG' });
  const dir = await ensureDir(projectStateDir(key, env));
  await writeAtomic(dir, RECORD_FILE, text, { mode: 0o600 });
}
