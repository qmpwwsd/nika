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
import { loadConfig, effectiveModels, effectiveAgents } from './store.js';
import { fail, toResult, sha, checkProject, readText, readTarget, planSave, publicFiles, withProjectLock, applySave } from './project-save.js';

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
// shortcut: a line match, not gitignore semantics (no negation, no nested .gitignore files, no global excludes)
const IGNORING_LINES = new Set([
  '.claude/settings.local.json', '/.claude/settings.local.json', '**/.claude/settings.local.json',
  '.claude/', '/.claude/', '.claude', '/.claude', '.claude/*', '.claude/*.local.json',
  '*.local.json', '**/*.local.json', 'settings.local.json', '**/settings.local.json',
]);

const isPlain = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);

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

function valuesFor(config, project) {
  const rc = config.remoteControl;
  const agents = effectiveAgents(config, project.key); // the project's own values, else Settings'
  return {
    models: effectiveModels(config, project.key),
    panePlacement: agents.panePlacement,
    limits: { maxAgents: agents.maxAgents },
    permissionMode: agents.permissionMode,
    remoteControl: !rc.enabled ? 'off' : `on (name prefix: ${rc.prefix || 'the project name'})`,
    plugins: (config.perProject[project.key]?.plugins ?? []).map((p) => `\`${p}\``).join(', ') || 'none',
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
async function renderRules(config, project, env) {
  let body;
  try {
    body = render(await loadTemplate(config, env), valuesFor(config, project));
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

/**
 * T5: parses the current settings.local.json, replaces only `enabledPlugins` (selected → true, other `true` entries
 * removed, `false` entries untouched) and copies every other key verbatim. Returns the new text, or `current` when nothing
 * changes, or null when there is no file and nothing to write. Never interprets hooks, permissions, env, apiKeyHelper,
 * mcpServers or model.
 */
function settingsWith(current, selected) {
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
  const prev = obj.enabledPlugins;
  if (prev !== undefined && !isPlain(prev)) throw invalid('enabledPlugins is not an object');
  const plugins = {};
  for (const [k, v] of Object.entries(prev ?? {})) if (v !== true || selected.includes(k)) plugins[k] = v;
  for (const p of selected) plugins[p] = true;

  const next = {};
  for (const k of Object.keys(obj)) next[k] = k === 'enabledPlugins' ? plugins : obj[k];
  if (prev === undefined && Object.keys(plugins).length) next.enabledPlugins = plugins;
  if (isDeepStrictEqual(next, obj)) return current; // keep the file's own formatting when nothing changes
  const text = `${JSON.stringify(next, null, 2)}\n`;

  // deep-equal assertion: every other key must survive the rewrite
  const again = JSON.parse(text);
  const kept = Object.keys(again).filter((k) => k !== 'enabledPlugins');
  const same = kept.length === Object.keys(obj).filter((k) => k !== 'enabledPlugins').length
    && kept.every((k) => Object.prototype.hasOwnProperty.call(obj, k) && isDeepStrictEqual(again[k], obj[k]));
  if (!same) throw invalid('a value does not survive a rewrite');
  return text;
}

/**
 * What the preview may show of settings.local.json: `{"enabledPlugins": …}` before and after (pretty JSON), and how many
 * other top-level keys the file has. The values of those keys (env, permissions, hooks, …) never leave this module. A
 * missing file shows an empty "before". Never throws: an unreadable file is only ever `unchanged` (no selection).
 */
function settingsView(current, next) {
  const parse = (text) => {
    try {
      const v = text === null ? null : JSON.parse(text);
      return isPlain(v) ? v : {};
    } catch {
      return {};
    }
  };
  const block = (obj) => `${JSON.stringify({ enabledPlugins: obj.enabledPlugins }, null, 2)}\n`;
  const after = parse(next);
  return {
    from: current === null ? '' : block(parse(current)),
    to: block(after),
    keptKeys: Object.keys(after).filter((k) => k !== 'enabledPlugins').length,
  };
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

  const rulesNext = await renderRules(config, project, env);
  const rulesCurrent = await readTarget(dir, RULES);
  add(RULES, rulesCurrent, rulesNext, { foreign: rulesCurrent !== null && classify(rulesCurrent) === 'foreign' });

  const instructions = await planInstructions(dir, ctx);
  for (const f of instructions.files) add(f.path, f.current, f.next, f.extra, f.skip);

  // plugins are managed only for projects the user configured; no entry means enabledPlugins stays as it is
  const selected = config.perProject[project.key]?.plugins;
  const settingsCurrent = await readTarget(dir, SETTINGS);
  const settingsNext = selected === undefined ? settingsCurrent : settingsWith(settingsCurrent, selected);
  // a new settings.local.json is 0600 (user-local settings); the diff shows only the enabledPlugins block, the hash still covers the whole file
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

  return { ...(await planSave(project, entries, ctx)), warnings, agents: instructions.kind };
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
 * refusal leaves the project untouched.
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
      return applySave(project, p, { include: (f) => !f.extra.optional || opts.gitignore === true, guard: agentsGuard(project.dir, p) }, ctx);
    });
  } catch (err) {
    return toResult(err);
  }
}
