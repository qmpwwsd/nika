// "Apply orchestration rules to a project" (ADR 0006, contracts §3 and §9, rules T5 and T8): render the template, plan the
// allowed writes, show them as unified diffs, and write them only when the plan's hash still matches. The plan, the lock, the
// folder checks, the backups and every write live in src/project-save.js (the shared save flow, which writes through
// src/fwrite.js); nothing here runs git. Handlers return { status, body } like the other app-tier modules.
import fs from 'node:fs/promises';
import path from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { fileURLToPath } from 'node:url';
import { isRealDir } from './fsafe.js';
import { checkComponents } from './fwrite.js';
import { configDir } from './paths.js';
import { loadConfig, effectiveModels, effectiveAgents, effectivePlugins, effectiveSkills } from './store.js';
import { defaultConfig } from './config.js';
import { listInstalled } from './collect/plugins.js';
import { listSkills } from './collect/commands.js';
import { SKILL_STATES } from './ids.js';
import { clean } from './text.js';
import { fail, toResult, sha, checkProject, readText, readTarget, planSave, publicFiles, withProjectLock, applySave } from './project-save.js';
import { readRecord, writeRecord, RECORD_NOT_SAVED, RECORD_NOT_UPDATED } from './apply-record.js';

/** Bump when the built-in template or its placeholder set changes: files written with an older value become `outdated`. */
export const TEMPLATE_VERSION = 3; // 3: `--kind` on spawn (0.5, W9)

const RULES = 'rules/orchestration.md';
const CLAUDE = 'CLAUDE.md';
const AGENTS = 'AGENTS.md';
const SETTINGS = '.claude/settings.local.json';
const GITIGNORE = '.gitignore';
const IMPORT_LINE = '@rules/orchestration.md';
const AGENTS_IMPORT = '@AGENTS.md';
const AGENTS_IMPORT_DOT = '@./AGENTS.md';
const VIA_NOTE = 'Gets the rules through @AGENTS.md.';
// a CLAUDE.md written by 0.3.x (or by this version before an AGENTS.md existed) has its own line beside the import: nika never removes a line
const VIA_NOTE_TWICE = 'Gets the rules through @AGENTS.md. It also has its own @rules/orchestration.md line (from an earlier apply), so Claude may read the rules twice; nika never removes a line, so delete that line by hand if you want them once.';
const TEMPLATE_MAX = 256 * 1024;
const BUILTIN = fileURLToPath(new URL('../templates/orchestration.md', import.meta.url));
const MARKER = /^<!-- nika:orchestration v(\d{1,6}) sha256:([0-9a-f]{64}) -->\n/;
const PLACEHOLDER = /\{\{\s*([A-Za-z][A-Za-z0-9]*(?:\.[A-Za-z][A-Za-z0-9]*)*)\s*\}\}/g;
const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);
// 0.6.0 (PS, P2a): the preview's warnings for the plugin and skill merge into settings.local.json
const NOT_INSTALLED = (id) => `\`${id}\` is On but not installed for this project. Install it here first.`;
const SKILL_MISSING = (name) => `\`${name}\` is set but nika cannot find this skill.`;
const PART_UNREADABLE = (part) => `\`${part}\` in this file is not an object, so nika leaves that part alone.`;
const OVERRIDE_INVALID = (name, value) => `Claude skips this whole file while \`${name}\` has the invalid value \`${value}\`. Fix it in the file, or set this skill here.`;
// 0.6.0 (PS, P2AU): an entry nika wrote at an earlier Apply that now holds another value is the user's: it stays and is named
const HAND_CHANGED = (part, key) => `\`${part}.${key}\` was changed by hand, so nika leaves it.`;
const NO_DROP = Object.freeze({ plugins: Object.freeze([]), skills: Object.freeze([]) });
// shortcut: a line match, not gitignore semantics (no negation, no nested .gitignore files, no global excludes)
const IGNORING_LINES = new Set([
  '.claude/settings.local.json', '/.claude/settings.local.json', '**/.claude/settings.local.json',
  '.claude/', '/.claude/', '.claude', '/.claude', '.claude/*', '.claude/*.local.json',
  '*.local.json', '**/*.local.json', 'settings.local.json', '**/settings.local.json',
]);

const isPlain = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const hasOwn = (o, k) => Object.prototype.hasOwnProperty.call(o, k);

/**
 * AGENTS.md is never followed and a FIFO is never opened: its type comes from lstat first. `absent`, `file`, `link` (a symlink)
 * or `other` (folder, FIFO, socket). Only a `file` is read (through readTarget) or written, like CLAUDE.md.
 */
async function agentsKind(dir) {
  const { abs } = await checkComponents(dir, AGENTS);
  const st = await fs.lstat(abs).catch((err) => (err.code === 'ENOENT' ? null : Promise.reject(err)));
  if (st === null) return 'absent';
  return st.isSymbolicLink() ? 'link' : st.isFile() ? 'file' : 'other';
}

// -------------------------------------------------------------------------------------------------------------- template

/** Replaces `{{a.b}}` with `values.a.b`. Unknown placeholders, objects and stray `{{` / `}}` throw EPLACEHOLDER. */
export function render(template, values) {
  const bad = (m) => Object.assign(new Error(m), { code: 'EPLACEHOLDER' });
  const out = template.replace(PLACEHOLDER, (_, key) => {
    let v = values;
    for (const part of key.split('.')) {
      if (!isPlain(v) || !Object.prototype.hasOwnProperty.call(v, part)) throw bad(`unknown placeholder {{${key}}}`);
      v = v[part];
    }
    if (typeof v !== 'string' && typeof v !== 'number') throw bad(`placeholder {{${key}}} is not a value`);
    return String(v);
  });
  if (/\{\{|\}\}/.test(out)) throw bad('stray {{ or }} in template');
  return out;
}

function valuesFor(config, project, on) {
  const rc = config.remoteControl;
  const agents = effectiveAgents(config, project.key); // the project's own values, else Settings'
  return {
    models: effectiveModels(config, project.key),
    panePlacement: agents.panePlacement,
    limits: { maxAgents: agents.maxAgents },
    permissionMode: agents.permissionMode,
    remoteControl: !rc.enabled ? 'off' : `on (name prefix: ${rc.prefix || 'the project name'})`,
    plugins: on.map((p) => `\`${p}\``).join(', ') || 'none', // 0.6.0 (PS, P2a): the effective On plugins installed for the project
  };
}

async function loadTemplate(config, env) {
  const name = config.rules.localTemplate;
  if (name === null) return fs.readFile(BUILTIN, 'utf8'); // shipped with nika like src/, not an agent-writable folder
  const dir = path.join(configDir(env), 'templates');
  if (!(await isRealDir(dir))) throw fail(409, 'refused', `local template ${name} not found`, 'ENOENT');
  const text = await readText(path.join(dir, name), TEMPLATE_MAX);
  if (text === null) throw fail(409, 'refused', `local template ${name} not found`, 'ENOENT');
  return text;
}

/** The file content nika writes: marker line, then the rendered body (marker carries the body's hash). */
async function renderRules(config, project, env, on) {
  let body;
  try {
    body = render(await loadTemplate(config, env), valuesFor(config, project, on));
  } catch (err) {
    if (err.code === 'EPLACEHOLDER') throw fail(400, 'invalid', `template: ${err.message}`);
    throw err;
  }
  if (!body.endsWith('\n')) body += '\n';
  return `<!-- nika:orchestration v${TEMPLATE_VERSION} sha256:${sha(body)} -->\n${body}`;
}

/** nika | outdated | foreign, from the marker and the hash of the body that follows it. */
export function classify(text) {
  const m = MARKER.exec(text);
  if (!m || sha(text.slice(m[0].length)) !== m[2]) return 'foreign'; // no marker, or edited by hand
  const v = Number(m[1]);
  return v === TEMPLATE_VERSION ? 'nika' : v < TEMPLATE_VERSION ? 'outdated' : 'foreign';
}

// ----------------------------------------------------------------------------------------------------- planned file bodies

/**
 * The lines of a markdown text that are not inside a fenced code block (``` or ~~~, up to 3 spaces of indent, closed by a fence of
 * the same mark that is at least as long and has nothing after it). Claude Code ignores imports in code, so a line there is an
 * example, not an import.
 * shortcut: inline code spans and indented code blocks are not tracked (a whole trimmed line is never inside a span); a fence that
 * is never closed counts as text, not as code to the end of the file, so appending the rules line below it always converges.
 */
function unfenced(text) {
  const out = [];
  let open = null; // { mark, len, held }: held = the lines since the opening fence, dropped when it closes
  for (const line of text.split('\n')) {
    const m = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line.replace(/\r$/, ''));
    if (open) {
      open.held.push(line);
      if (m && m[1][0] === open.mark && m[1].length >= open.len && m[2].trim() === '') open = null;
    } else if (m && !(m[1][0] === '`' && m[2].includes('`'))) {
      open = { mark: m[1][0], len: m[1].length, held: [line] };
    } else {
      out.push(line);
    }
  }
  if (open) out.push(...open.held);
  return out;
}

/** True when a line of `text` outside code fences, trimmed, is exactly one of `lines`. */
const hasLine = (text, ...lines) => unfenced(text).some((l) => lines.includes(l.trim()));

/** CLAUDE.md or AGENTS.md with the rules import (`current` null: a new file with just the line). */
function importWith(current) {
  if (current === null) return `${IMPORT_LINE}\n`;
  if (hasLine(current, IMPORT_LINE)) return current;
  let t = current;
  if (t !== '' && !t.endsWith('\n')) t += '\n';
  if (t !== '' && !t.endsWith('\n\n')) t += '\n';
  return `${t}${IMPORT_LINE}\n`;
}

/**
 * CLAUDE.md and AGENTS.md (L = the line `@rules/orchestration.md`). Claude Code reads CLAUDE.md, other tools read AGENTS.md, so both
 * carry the rules, and Claude must load them once: a CLAUDE.md that imports AGENTS.md gets them through it and is never given L
 * itself. Entries come in write order, AGENTS.md first, so an importing CLAUDE.md never lands while AGENTS.md lacks L.
 *   only a regular AGENTS.md          AGENTS.md gets L; a new CLAUDE.md is just `@AGENTS.md`
 *   both, CLAUDE.md has no import      both get L
 *   both, CLAUDE.md imports AGENTS.md  AGENTS.md gets L; CLAUDE.md is left as it is (never loses or gains a line; with an L of its
 *                                      own the note says Claude may read the rules twice)
 *   only CLAUDE.md / neither           CLAUDE.md gets L (new, when absent)
 * An AGENTS.md that is a symlink, folder, FIFO or other non-regular file is skipped beside a CLAUDE.md (which then gets L itself)
 * and refuses the plan without one (nothing could be created that Claude would read it through). Shared by plan() and rulesState().
 */
export async function planInstructions(dir, ctx = {}) {
  const claude = await readTarget(dir, CLAUDE);
  const kind = await agentsKind(dir);
  await ctx.afterAgentsKind?.(); // test injection point (like ctx.now): AGENTS.md changing between the type check and the read
  let text = null;
  if (kind === 'file') {
    text = await readTarget(dir, AGENTS);
    if (text === null) throw fail(409, 'conflict', 'AGENTS.md changed while reading; preview again'); // gone since the lstat
  }
  if (claude === null && kind === 'link') {
    throw fail(409, 'refused', 'AGENTS.md is a symlink and there is no CLAUDE.md; nika never follows links, so it cannot create a CLAUDE.md that imports it. Replace the link with a regular file, or create CLAUDE.md yourself, then apply again.', 'ESYMLINK');
  }
  if (claude === null && kind === 'other') {
    throw fail(409, 'refused', 'AGENTS.md is not a regular file and there is no CLAUDE.md; nika cannot create a CLAUDE.md that imports it.', 'ENOTREG');
  }
  const files = [];
  if (kind === 'file') files.push({ path: AGENTS, current: text, next: importWith(text) });
  else if (kind !== 'absent') {
    const note = kind === 'link'
      ? 'AGENTS.md is a symbolic link; nika does not follow links, so it left it as it is.'
      : 'AGENTS.md is not a regular file; nika left it as it is.';
    files.push({ path: AGENTS, current: null, next: null, skip: true, extra: { note } });
  }
  if (kind === 'file' && claude !== null && hasLine(claude, AGENTS_IMPORT, AGENTS_IMPORT_DOT)) {
    files.push({ path: CLAUDE, current: claude, next: claude, extra: { note: hasLine(claude, IMPORT_LINE) ? VIA_NOTE_TWICE : VIA_NOTE } });
  } else {
    files.push({ path: CLAUDE, current: claude, next: claude === null && kind === 'file' ? `${AGENTS_IMPORT}\n` : importWith(claude) });
  }
  return { kind, files };
}

function gitignoreWith(current) {
  const t = current === null || current === '' || current.endsWith('\n') ? (current ?? '') : `${current}\n`;
  return `${t}${SETTINGS}\n`;
}

function isIgnored(gitignore) {
  return gitignore !== null && gitignore.split('\n').some((l) => IGNORING_LINES.has(l.trim()));
}

function hasForbiddenKey(root) {
  const stack = [root];
  while (stack.length) {
    const v = stack.pop();
    if (v === null || typeof v !== 'object') continue;
    for (const k of Object.keys(v)) {
      if (FORBIDDEN_KEYS.has(k)) return true;
      stack.push(v[k]);
    }
  }
  return false;
}

/** A JSON object from a file's text, else {} (invalid JSON, another type, no file). Never throws. */
function parseLoose(text) {
  try {
    const v = text === null ? null : JSON.parse(text);
    return isPlain(v) ? v : {};
  } catch {
    return {};
  }
}

/**
 * 0.6.0 (PS, P2a): what Apply writes for the effective states (`effectivePlugins` / `effectiveSkills`, A to Z). A plugin On is
 * `true` only when it is installed for the project (`installed`: user scope, or this project's project or local scope), else a
 * warning; Off is `false` when it is installed or already in the file (`cur`, the parsed file). A skill state is written only
 * for a skill nika found as a user or project skill (`found`: their folders, the key, since 0.6.0 PS P2AF), and only with one of
 * Claude's four values; a key nika does not find warns SKILL_MISSING, which names that key. Pure.
 */
export function wantFor({ plugins, skills, installed, found }, cur) {
  const want = { plugins: {}, skills: {} };
  const warnings = [];
  const inFile = isPlain(cur?.enabledPlugins) ? cur.enabledPlugins : {};
  for (const [id, { state }] of Object.entries(plugins)) {
    if (state === 'on' && installed.has(id)) want.plugins[id] = true;
    else if (state === 'on') warnings.push(NOT_INSTALLED(id));
    else if (state === 'off' && (installed.has(id) || hasOwn(inFile, id))) want.plugins[id] = false;
  }
  for (const [name, { state }] of Object.entries(skills)) {
    if (!SKILL_STATES.includes(state)) continue;
    if (found.has(name)) want.skills[name] = state;
    else warnings.push(SKILL_MISSING(name));
  }
  return { want, warnings };
}

/**
 * 0.6.0 (PS, P2AU, owner answer K2): the entries a later Apply removes. `record` is nika's own Apply record (`{ plugins, skills }`, what the
 * last successful Apply wanted plus what it carried, K2; null: none or unreadable, so nothing is removed), `states` the effective states,
 * `cur` the parsed file. A recorded entry whose item has no effective state any more is removed only while the file's part still holds
 * exactly the recorded value; a different value stays and is named (HAND_CHANGED); an entry the file no longer has needs nothing. An item
 * that still has a state is never removed here (wantFor sets it or warns). Returns `{ drop: { plugins: [id], skills: [name] }, warnings }`.
 * Pure.
 */
export function dropFor(record, states, cur) {
  const drop = { plugins: [], skills: [] };
  const warnings = [];
  if (!record) return { drop, warnings };
  for (const [sec, part] of [['plugins', 'enabledPlugins'], ['skills', 'skillOverrides']]) {
    const inFile = isPlain(cur?.[part]) ? cur[part] : {};
    for (const [key, value] of Object.entries(record[sec])) {
      if (hasOwn(states[sec], key) || !hasOwn(inFile, key)) continue;
      if (inFile[key] === value) drop[sec].push(key);
      else warnings.push(HAND_CHANGED(part, clean(key, 100) ?? '?'));
    }
  }
  return { drop, warnings };
}

/**
 * 0.6.0 (PS, P2AU, K2): the recorded entries this Apply keeps in the record although it does not want them: each entry of nika's own
 * valid `record` (never one from the file) whose key `want` does not hold, whose item still has an effective state (`states`; an entry
 * with none is dropFor's) and whose value in the parsed file `cur` is exactly the recorded one. So a skill whose folder is gone or a
 * plugin no longer installed, still set, stays nika's while the file holds nika's value, and a later Not set still removes it. A value
 * changed by hand is not carried (no warning: the item still has a state). Returns `{ plugins, skills }`. Pure.
 */
export function carryFor(record, states, cur, want) {
  const carry = { plugins: {}, skills: {} };
  if (!record) return carry;
  for (const [sec, part] of [['plugins', 'enabledPlugins'], ['skills', 'skillOverrides']]) {
    const inFile = isPlain(cur?.[part]) ? cur[part] : {};
    for (const [key, value] of Object.entries(record[sec])) {
      if (hasOwn(want[sec], key) || !hasOwn(states[sec], key) || !hasOwn(inFile, key)) continue;
      if (inFile[key] === value) carry[sec][key] = value;
    }
  }
  return carry;
}

/**
 * 0.6.0 (PS, P2AU): `want` without the entries of a part that the parsed file `cur` holds as something other than an object:
 * settingsWith writes nothing there (PART_UNREADABLE), so the record does not name them. Pure.
 */
function writableWant(want, cur) {
  const keep = (part, entries) => (hasOwn(cur, part) && !isPlain(cur[part]) ? {} : entries);
  return { plugins: keep('enabledPlugins', want.plugins), skills: keep('skillOverrides', want.skills) };
}

/**
 * 0.6.0 (PS, P2AU): the entries of the record `old` that `kept` holds with the same key and the same value (`{ plugins, skills }`).
 * Written before the first file of an Apply, it stays true whether the file ends up old or new. Pure.
 */
function cutRecord(old, kept) {
  const pick = (sec) => Object.fromEntries(Object.entries(old[sec]).filter(([key, value]) => hasOwn(kept[sec], key) && kept[sec][key] === value));
  return { plugins: pick('plugins'), skills: pick('skills') };
}

/**
 * T5, 0.6.0 (PS, P2a): merges `want` (`{ plugins: { id: true|false }, skills: { name: state } }`) into the current
 * settings.local.json and (0.6.0, PS, P2AU) removes the entries `drop` names (`{ plugins: [id], skills: [name] }`, from dropFor; never a
 * wanted entry). Nothing wanted and nothing to remove (or no file): `current` as it is, not even parsed (an absent file stays absent).
 * Else each wanted entry is set in place in `enabledPlugins` / `skillOverrides` or appended, each dropped entry the file has is removed (a
 * part that becomes empty stays as `{}`; a removal alone never adds a part); every other entry (other `true` plugins included) and every
 * other key are copied verbatim and asserted deep-equal. A part that is not an object is left alone with a warning; a foreign
 * `skillOverrides` value that is not one of Claude's four values is kept and named. Returns `{ next, warnings }`: `next` is the
 * new text, `current` when nothing changes, or null when there is no file and nothing to write. Never interprets hooks,
 * permissions, env, apiKeyHelper, mcpServers or model.
 */
export function settingsWith(current, want, drop = NO_DROP) {
  const removing = drop.plugins.length > 0 || drop.skills.length > 0;
  if (!Object.keys(want.plugins).length && !Object.keys(want.skills).length && (!removing || current === null)) return { next: current, warnings: [] };
  const invalid = (m) => fail(400, 'invalid', `${SETTINGS}: ${m}`);
  let obj = {};
  if (current !== null) {
    try {
      obj = JSON.parse(current);
    } catch {
      throw invalid('invalid JSON');
    }
    if (!isPlain(obj)) throw invalid('not a JSON object');
    if (hasForbiddenKey(obj)) throw invalid('contains a __proto__, constructor or prototype key');
  }
  const warnings = [];
  const parts = { enabledPlugins: [want.plugins, drop.plugins], skillOverrides: [want.skills, drop.skills] };
  const next = { ...obj }; // keeps the key order; a new part is appended
  for (const [key, [part, gone]] of Object.entries(parts)) {
    if (!Object.keys(part).length && !gone.length) continue;
    if (hasOwn(obj, key) && !isPlain(obj[key])) {
      warnings.push(PART_UNREADABLE(key));
      continue;
    }
    const m = { ...obj[key], ...part }; // set in place, or appended when new
    for (const name of gone) if (!hasOwn(part, name)) delete m[name];
    if (Object.keys(part).length || hasOwn(obj, key)) next[key] = m;
  }
  if (isPlain(obj.skillOverrides)) {
    for (const [name, v] of Object.entries(obj.skillOverrides)) if (!hasOwn(want.skills, name) && !SKILL_STATES.includes(v)) warnings.push(OVERRIDE_INVALID(clean(name, 100) ?? '?', clean(String(v), 40) ?? ''));
  }
  if (hasForbiddenKey(next)) throw invalid('contains a __proto__, constructor or prototype key');
  if (isDeepStrictEqual(next, obj)) return { next: current, warnings }; // keep the file's own formatting when nothing changes
  const text = `${JSON.stringify(next, null, 2)}\n`;

  // deep-equal assertion: every value outside the wanted and dropped entries must survive the rewrite
  const outside = (o) => {
    const r = { ...o };
    for (const [key, [part, gone]] of Object.entries(parts)) {
      if (!isPlain(o[key])) continue;
      const m = { ...o[key] };
      for (const name of [...Object.keys(part), ...gone]) delete m[name];
      if (Object.keys(m).length || hasOwn(obj, key)) r[key] = m;
      else delete r[key];
    }
    return r;
  };
  if (!isDeepStrictEqual(outside(JSON.parse(text)), outside(obj))) throw invalid('a value does not survive a rewrite');
  return { next: text, warnings };
}

/**
 * What the preview may show of settings.local.json: `{"enabledPlugins": ..., "skillOverrides": ...}` before and after (pretty JSON;
 * an absent part is left out; skillOverrides since 0.6.0, PS, P2a), and how many other top-level keys the file has. The values
 * of those keys (env, permissions, hooks, ...) never leave this module. A missing file shows an empty "before". Never throws: an
 * unreadable file is only ever `unchanged` (nothing wanted).
 */
function settingsView(current, next) {
  const block = (obj) => `${JSON.stringify({ enabledPlugins: obj.enabledPlugins, skillOverrides: obj.skillOverrides }, null, 2)}\n`;
  const after = parseLoose(next);
  return {
    from: current === null ? '' : block(parseLoose(current)),
    to: block(after),
    keptKeys: Object.keys(after).filter((k) => k !== 'enabledPlugins' && k !== 'skillOverrides').length,
  };
}

/** 0.6.0 (PS, P2a): the ids of the plugins installed for the project folder `dir` (user scope, or its project or local scope). */
async function installedHere(claudeDir, dir) {
  return new Set((await listInstalled(claudeDir, dir)).filter((p) => p.user || p.here).map((p) => p.id));
}

/**
 * 0.6.0 (PS, P2a): the keys of the user and project skills nika lists for the project folder `dir`: since P2AF their folders (a row's
 * `name`), the key Claude's skillOverrides matches (LC-P2A L2), never a frontmatter name. Plugin skills and read-only rows (a folder that
 * fails SKILL_NAME, whose name clean() may have made plain) are left out.
 */
async function foundSkills(claudeDir, dir) {
  return new Set((await listSkills({ claudeDir, projectDir: dir })).filter((s) => s.sources.length && s.settable !== false).map((s) => s.name));
}

/** 0.6.0 (PS, P2a): the effective On plugin ids that are installed, in the order of `plugins` (A to Z). */
const onList = (plugins, installed) => Object.keys(plugins).filter((id) => plugins[id].state === 'on' && installed.has(id));

/**
 * 0.6.0 (PS, P2a): the plugins Apply turns on for `project` (effective On and installed for it, A to Z): the template's
 * {{plugins}} and the palette's `applied` list. Reads Claude's folder only when a plugin has a state.
 */
export async function pluginsOn(config, project, claudeDir) {
  const plugins = effectivePlugins(config, project.key);
  return Object.keys(plugins).length ? onList(plugins, await installedHere(claudeDir, project.dir)) : [];
}

// ------------------------------------------------------------------------------------------------------------------ plan

const exists = (p) => fs.lstat(p).then(() => true, () => false);

/** Reads the project and computes every planned write; throws a `fail` / fwrite error on anything unsafe. */
async function plan(project, ctx = {}) {
  const env = ctx.env ?? process.env;
  await checkProject(project);
  const dir = project.dir;
  const { config, warnings: configWarnings } = await loadConfig(env);
  const warnings = configWarnings.map((w) => `config: ${w}`);

  const entries = [];
  const add = (rel, current, next, extra = {}, skip = false, more = {}) => entries.push({ path: rel, current, next, extra, skip, ...more });

  // 0.6.0 (PS, P2a): the effective plugin and skill states; Claude's folder is read only for the kinds that have one
  const states = { plugins: effectivePlugins(config, project.key), skills: effectiveSkills(config, project.key) };
  const claudeDir = ctx.claudeDir ?? defaultConfig(env).claudeDir;
  const installed = Object.keys(states.plugins).length ? await installedHere(claudeDir, dir) : new Set();
  const rulesNext = await renderRules(config, project, env, onList(states.plugins, installed));
  const rulesCurrent = await readTarget(dir, RULES);
  add(RULES, rulesCurrent, rulesNext, { foreign: rulesCurrent !== null && classify(rulesCurrent) === 'foreign' });

  const instructions = await planInstructions(dir, ctx);
  for (const f of instructions.files) add(f.path, f.current, f.next, f.extra, f.skip);

  // only items with an effective state change, and (0.6.0, PS, P2AU) the entries nika's own Apply record names whose item has none any more
  // (removed while the file still holds the recorded value); with neither, the file stays as it is (0.6.0, PS, P2a)
  const settingsCurrent = await readTarget(dir, SETTINGS);
  let settingsNext = settingsCurrent;
  const cur = parseLoose(settingsCurrent);
  let want = { plugins: {}, skills: {} };
  const recorded = await readRecord(project.key, env); // never throws; read only, a preview never writes it
  const dropped = dropFor(recorded.record, states, cur);
  const stated = Object.keys(states.plugins).length || Object.keys(states.skills).length;
  if (stated || dropped.drop.plugins.length || dropped.drop.skills.length) {
    let wantWarnings = [];
    if (stated) {
      const found = Object.keys(states.skills).length ? await foundSkills(claudeDir, dir) : new Set();
      ({ want, warnings: wantWarnings } = wantFor({ ...states, installed, found }, cur));
    }
    const merged = settingsWith(settingsCurrent, want, dropped.drop);
    settingsNext = merged.next;
    warnings.push(...wantWarnings, ...merged.warnings);
  }
  if (recorded.warning) warnings.push(recorded.warning);
  warnings.push(...dropped.warnings);
  // a new settings.local.json is 0600 (user-local settings); the diff shows only the enabledPlugins and skillOverrides blocks, the hash still covers the whole file
  add(SETTINGS, settingsCurrent, settingsNext, { keysPreserved: true }, false, { newMode: 0o600, view: settingsView });

  if (!(await exists(path.join(dir, '.git')))) warnings.push('no .git in the project folder: not a git repository (or a subfolder of one)');
  if (settingsNext !== null) {
    let gitignore = null;
    let readable = true;
    try {
      gitignore = await readTarget(dir, GITIGNORE);
    } catch (err) {
      readable = false;
      warnings.push(`.gitignore cannot be read safely (${err.code ?? 'error'}); add ${SETTINGS} to it yourself`);
    }
    if (readable && !isIgnored(gitignore)) add(GITIGNORE, gitignore, gitignoreWith(gitignore), { optional: true });
    if (!readable || !isIgnored(gitignore)) warnings.push('settings.local.json is not gitignored');
  }

  // `want`: what apply() records after a successful write (0.6.0, PS, P2AU), less a part that is not an object; never part of the preview's answer
  // `carry` (0.6.0, PS, P2AU, K2): recorded entries apply() keeps in the record beside `want`; internal like `want`, never hashed
  // `old` (0.6.0, PS, P2AU): the valid record read here (null: none or unreadable); apply() cuts it before the first write
  const carry = carryFor(recorded.record, states, cur, want);
  return { ...(await planSave(project, entries, ctx)), warnings, agents: instructions.kind, want: writableWant(want, cur), carry, old: recorded.record };
}

// --------------------------------------------------------------------------------------------------------------- public

/**
 * True when Apply would change none of CLAUDE.md and AGENTS.md. A file nika cannot read safely is never "covered": the user opens
 * Apply and sees why. One exception, for the state only: a CLAUDE.md that is a symlink (often CLAUDE.md -> AGENTS.md) is ignored,
 * like a non-regular AGENTS.md beside a CLAUDE.md, so a regular AGENTS.md with the line (or none) and a current rules file read current.
 * plan() and apply() still refuse such a CLAUDE.md (ESYMLINK).
 */
async function instructionsCovered(dir) {
  try {
    const link = await fs.lstat((await checkComponents(dir, CLAUDE)).abs).then((st) => st.isSymbolicLink(), (err) => (err.code === 'ENOENT' ? false : Promise.reject(err)));
    if (link) return (await agentsKind(dir)) !== 'file' || hasLine((await readTarget(dir, AGENTS)) ?? '', IMPORT_LINE);
    return (await planInstructions(dir)).files.every((f) => f.skip || f.next === f.current);
  } catch {
    return false;
  }
}

/**
 * `{ state, settingsIgnored, git }` for the project list. Never throws for a registered project: an unreadable rules file counts as
 * foreign. `nika` (current) also needs every regular instruction file to carry the rules (planInstructions); else `outdated`.
 */
export async function rulesState(project) {
  const dir = project.dir;
  let state = 'none';
  try {
    const current = await readTarget(dir, RULES);
    if (current !== null) state = classify(current);
  } catch {
    state = 'foreign';
  }
  if (state === 'nika' && !(await instructionsCovered(dir))) state = 'outdated';
  let settingsIgnored = false;
  try {
    settingsIgnored = isIgnored(await readTarget(dir, GITIGNORE));
  } catch {
    // unreadable .gitignore: not known to cover the file
  }
  return { state, settingsIgnored, git: await exists(path.join(dir, '.git')) };
}

/** `{ status, body }`: per-file actions with unified diffs, warnings, the hash `apply` must echo, and the backup folder. */
export async function preview(project, ctx = {}) {
  try {
    const p = await plan(project, ctx);
    return { status: 200, body: { hash: p.hash, files: publicFiles(p), warnings: p.warnings, backupDir: p.backupDir } };
  } catch (err) {
    return toResult(err);
  }
}

/**
 * The apply guard of Apply rules (and of every save that may add the import line to CLAUDE.md). CLAUDE.md was planned for the
 * AGENTS.md type seen when the plan was made (a new one imports it, an existing one gets L or not because of it): a change turns
 * the plan wrong. Checked in the prepare step, before the first write (a check between writes could leave a half-applied project); an
 * AGENTS.md swapped in the short gap until the writes needs write access to the project folder (docs/security.md T50, same class as
 * T8). AGENTS.md's content too, also when it needed no change: a CLAUDE.md that imports it must not land while it has changed.
 * Acts only on CLAUDE.md; `p` is the plan this module made (`p.agents`, `p.files`).
 */
export function agentsGuard(dir, p) {
  return async (f) => {
    if (f.path !== CLAUDE) return;
    if ((await agentsKind(dir)) !== p.agents || (p.agents === 'file' && (await readTarget(dir, AGENTS)) !== p.files.find((x) => x.path === AGENTS).current)) {
      throw fail(409, 'conflict', 'AGENTS.md changed while applying; preview again');
    }
  };
}

/**
 * Recomputes the preview inside the project lock; a different hash is 409 `conflict`, a foreign rules file without
 * `overwriteForeign` is 409 `foreign`. Then the shared save flow applies the plan: per changed file the path check, the folder
 * chain, a re-read, a backup and an atomic write (src/project-save.js). Every check and backup runs before the first write, so a
 * refusal leaves the project untouched. After a successful write, still inside the lock, the Apply record gets exactly the entries this
 * Apply wanted (0.6.0, PS, P2AU) plus the carried ones (carryFor, K2), whether or not the file changed; a failed record write keeps the
 * 200 and adds RECORD_NOT_SAVED as `warnings`. 0.6.0 (PS, P2AU): before the first write (applySave's `beforeWrite`) a record that
 * would lose an entry is cut to the entries this Apply keeps with the same value, so a record that stays stale after a failure can
 * only make a later Apply leave an entry; a cut that cannot be written refuses the Apply (409 `refused`, RECORD_NOT_UPDATED, nothing
 * written). A refusal after the cut puts the old record back, and one that landed the settings file records what this Apply keeps
 * (both best effort; the answer stays as it is).
 */
export async function apply(project, opts, ctx = {}) {
  try {
    if (!isPlain(opts) || typeof opts.hash !== 'string' || !/^[0-9a-f]{64}$/.test(opts.hash)) throw fail(400, 'invalid', 'hash must be the hash from the preview');
    for (const k of ['overwriteForeign', 'gitignore']) if (opts[k] !== undefined && typeof opts[k] !== 'boolean') throw fail(400, 'invalid', `${k} must be a boolean`);
    return await withProjectLock(project?.key, async () => {
      const p = await plan(project, ctx);
      if (p.hash !== opts.hash) throw fail(409, 'conflict', 'the project changed since the preview; preview again');
      const rules = p.files.find((f) => f.path === RULES);
      if (rules.extra.foreign && !opts.overwriteForeign) throw fail(409, 'foreign', `${RULES} was not written by nika; overwriting needs overwriteForeign`);
      const env = ctx.env ?? process.env;
      const kept = { plugins: { ...p.want.plugins, ...p.carry.plugins }, skills: { ...p.want.skills, ...p.carry.skills } };
      const cut = p.old && cutRecord(p.old, kept);
      const shrinks = cut && (Object.keys(cut.plugins).length + Object.keys(cut.skills).length < Object.keys(p.old.plugins).length + Object.keys(p.old.skills).length);
      let cutWritten = false;
      const beforeWrite = async () => {
        if (!shrinks) return;
        try {
          await writeRecord(project.key, env, cut);
        } catch {
          throw fail(409, 'refused', RECORD_NOT_UPDATED); // fixed text: no path, no error message
        }
        cutWritten = true;
      };
      const done = await applySave(project, p, { include: (f) => !f.extra.optional || opts.gitignore === true, guard: agentsGuard(project.dir, p), beforeWrite }, ctx);
      if (done.status !== 200) {
        // best effort, the answer stays as it is: a partial write that landed the settings file records what it keeps; else the cut goes back to the old record
        if (Array.isArray(done.body.written) && done.body.written.includes(SETTINGS)) await writeRecord(project.key, env, kept).catch(() => {});
        else if (cutWritten) await writeRecord(project.key, env, p.old).catch(() => {});
        return done;
      }
      try {
        await writeRecord(project.key, env, kept);
      } catch {
        done.body.warnings = [RECORD_NOT_SAVED];
      }
      return done;
    });
  } catch (err) {
    return toResult(err);
  }
}
