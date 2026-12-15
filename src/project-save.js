// The shared save flow (SF, 0.6, ADR 0006 and contracts section 3): the one place where nika changes files inside a project. Callers
// (Apply rules in src/rules.js, later the rule file editor and the plugin and skill tools) build a list of entries; this module
// turns them into a preview plan (actions, diffs, one hash), and applies a plan under a per-project lock with a backup of every
// overwritten file, a check of every folder from the project root down, and an atomic write. All writes go through src/fwrite.js;
// nothing here runs git. Handlers built on it return { status, body } like the other app-tier modules.
import crypto from 'node:crypto';
import fs from 'node:fs/promises';
import path from 'node:path';
import { openRegular } from './fsafe.js';
import { ensureDir, writeAtomic, checkComponents, backupFile, pruneBackups } from './fwrite.js';
import { backupsDir } from './paths.js';
import { keyFor } from './store.js';
import { PROJECT_KEY } from './ids.js';
import { clean } from './text.js';
import { unifiedDiff } from './diff.js';

const FILE_MAX = 1024 * 1024;
const BACKUPS_KEEP = 10; // backup folders kept per project
/** Default cap of an editor text, in UTF-8 bytes. A caller with a smaller file kind (SKILL.md) passes a smaller `max`. */
export const TEXT_MAX = 262144;
/**
 * Characters an editor text may not hold: the cleanBlock set of src/text.js (C0 and C1 controls, bidi and zero-width marks) without
 * tab and LF. CR is judged by checkEditText on its own, because the page's text never holds one. A BOM is kept. Not global.
 */
export const EDIT_REFUSED = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\u061c\u200b-\u200f\u202a-\u202e\u2066-\u2069]/;

export const sha = (s) => crypto.createHash('sha256').update(s).digest('hex');
const isPlain = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const exists = (p) => fs.lstat(p).then(() => true, () => false);

/** A request-level failure; `toResult` turns it into { status, body }. */
export function fail(status, error, message, code) {
  return Object.assign(new Error(message), { status, error, ...(code ? { code } : {}) });
}

export function toResult(err) {
  if (err.status) return { status: err.status, body: { error: err.error, message: err.message, ...(err.code ? { code: err.code } : {}) } };
  // fwrite / fsafe / OS refusals (ESYMLINK, ENLINK, EMODE, EFBIG, ENOENT, ...): nothing was written
  if (typeof err.code === 'string' && /^E[A-Z]+$/.test(err.code)) {
    const code = err.code === 'ELOOP' ? 'ESYMLINK' : err.code;
    return { status: 409, body: { error: 'refused', code, message: clean(err.message, 300) ?? code } };
  }
  throw err;
}

// ---------------------------------------------------------------------------------------------------------------- reading

/** Text of a safe regular file (fsafe checks), null when absent. Refuses oversized and non-UTF-8 files: we rewrite what we read. */
export async function readText(abs, max) {
  let opened;
  try {
    opened = await openRegular(abs);
  } catch (err) {
    if (err.code === 'ENOENT') return null;
    if (err.code === 'ELOOP') throw Object.assign(new Error(`${abs} is a symlink`), { code: 'ESYMLINK' });
    throw err;
  }
  let buf;
  try {
    // sized by the file (this runs for every project on each poll), one byte more so a file over the cap is still seen
    let want = Math.min(opened.st.size, max) + 1;
    let probe = Buffer.alloc(want);
    let { bytesRead } = await opened.handle.read(probe, 0, want, 0);
    if (bytesRead === want && want <= max) { // it grew since fstat: read it again whole, bounded by the cap
      want = max + 1;
      probe = Buffer.alloc(want);
      ({ bytesRead } = await opened.handle.read(probe, 0, want, 0));
    }
    buf = probe.subarray(0, bytesRead);
  } finally {
    await opened.handle.close();
  }
  if (buf.length > max) throw Object.assign(new Error(`${path.basename(abs)} is larger than ${max} bytes`), { code: 'EFBIG' });
  const text = buf.toString('utf8');
  if (!Buffer.from(text, 'utf8').equals(buf)) throw fail(400, 'invalid', `${path.basename(abs)} is not valid UTF-8`);
  return text;
}

/** A file below the project root: every path component checked (T8), then read safely. */
export async function readTarget(dir, rel, max = FILE_MAX) {
  return readText((await checkComponents(dir, rel)).abs, max);
}

export async function checkProject(project) {
  const ok = isPlain(project) && typeof project.key === 'string' && PROJECT_KEY.test(project.key)
    && typeof project.dir === 'string' && path.isAbsolute(project.dir) && keyFor(project.dir) === project.key;
  if (!ok) throw fail(400, 'invalid', 'invalid project');
  let real;
  try {
    if (!(await fs.lstat(project.dir)).isDirectory()) throw new Error('not a directory');
    real = await fs.realpath(project.dir);
  } catch {
    throw fail(409, 'conflict', 'the project folder is gone or is no longer a folder');
  }
  if (real !== project.dir) throw fail(409, 'conflict', 'the project folder moved or is now behind a symlink');
}

// ------------------------------------------------------------------------------------------------------------ editor text

/**
 * An editor text as the page sends it (LF line ends): a string that is well-formed Unicode, holds no CR and no EDIT_REFUSED
 * character (400 invalid `ETEXT`), and is at most `max` UTF-8 bytes (400 invalid `EFBIG`). Returns the text unchanged. `max` is a
 * positive integer up to TEXT_MAX (default TEXT_MAX) set by code, never by a request; anything else is a TypeError, so a bad cap
 * never turns into no cap or a larger one.
 */
export function checkEditText(text, { max = TEXT_MAX } = {}) {
  // 0.6.0 (PS, P2a): a caller may lower the cap (SKILL.md: 64 KB), never raise it above TEXT_MAX
  if (!Number.isSafeInteger(max) || max <= 0 || max > TEXT_MAX) throw new TypeError(`max must be a positive integer up to ${TEXT_MAX}`);
  const bad = (why) => fail(400, 'invalid', `the text ${why}`, 'ETEXT');
  if (typeof text !== 'string') throw bad('is not a string');
  if (!text.isWellFormed()) throw bad('is not well-formed Unicode');
  if (text.includes('\r')) throw bad('holds a carriage return');
  if (EDIT_REFUSED.test(text)) throw bad('holds a control, bidi or zero-width character');
  if (Buffer.byteLength(text, 'utf8') > max) throw fail(400, 'invalid', `the text is larger than ${max} bytes`, 'EFBIG');
  return text;
}

/** `lf` (no CR), `crlf` (every LF has its CR and every CR its LF) or `mixed` (anything else: nika cannot keep those endings). */
export function eolOf(text) {
  if (!text.includes('\r')) return 'lf';
  const count = (re) => (text.match(re) ?? []).length;
  const [cr, lf, crlf] = [count(/\r/g), count(/\n/g), count(/\r\n/g)];
  return cr === crlf && lf === crlf ? 'crlf' : 'mixed';
}

/** LF text with the line endings of the file it replaces: `crlf` turns every LF into CRLF, `lf` leaves the text as it is. */
export function withEol(lfText, eol) {
  if (eol === 'crlf') return lfText.replace(/\n/g, '\r\n');
  if (eol === 'lf') return lfText;
  throw new TypeError('eol must be lf or crlf');
}

// ------------------------------------------------------------------------------------------------------------------ plan

function nowMs(ctx) {
  const n = typeof ctx.now === 'function' ? ctx.now() : ctx.now;
  return Number.isFinite(n) ? n : Date.now();
}

/** `YYYYMMDDTHHMMSSZ` (pruneBackups in fwrite.js recognises this format, plus the `-<n>` suffix freshBackupDir adds) */
const stamp = (ms) => new Date(ms).toISOString().replace(/[-:]/g, '').replace(/\.\d{3}/, '');

/** The modes a new in-project file may get (rule 11): 0644, or 0600 for a user-local file such as settings.local.json. */
const NEW_MODES = new Set([0o600, 0o644]);
/** A TypeError (a code error) unless every entry's newMode is left out or one of NEW_MODES. planSave and applySave both run it. */
function checkModes(list) {
  if (!list.every((e) => e.newMode === undefined || NEW_MODES.has(e.newMode))) throw new TypeError('newMode must be 0o600 or 0o644');
}

/**
 * The plan for `entries`, in write order. The caller has run checkProject(project) first; planSave does not. An entry is
 * { path, current, next, newMode?, skip?, extra?, view? }: `path` is relative, `/`-separated and built by the caller from validated
 * parts (applySave checks it again); `current` is what the caller read (null: absent); `next` null means nothing to write; `newMode`
 * is the mode of a new file, 0o600 or 0o644 (left out: 0o644; anything else is a TypeError, a code error); `view(current, next)` may
 * give { from, to, ...fields } to show another text than the file's own in the diff (its other fields go into `extra`). Reads and
 * writes nothing. The plan is { files: [{ path, current, next, action, diff, extra, skip, newMode }], hash, backupDir }: `action` is
 * skipped | unchanged | create | update; the hash covers every file's path, current content, next content and note (a skipped file
 * has no content: its note names its state), so a plan whose inputs changed has another hash.
 */
export async function planSave(project, entries, ctx = {}) {
  checkModes(entries);
  const env = ctx.env ?? process.env;
  const files = entries.map((e) => ({
    path: e.path, current: e.current, next: e.next, extra: { ...e.extra }, skip: e.skip === true, newMode: e.newMode ?? 0o644,
  }));
  files.forEach((f, i) => {
    f.action = f.skip ? 'skipped' : f.next === null || f.next === f.current ? 'unchanged' : f.current === null ? 'create' : 'update';
    let [from, to] = [f.current ?? '', f.next];
    if (entries[i].view) {
      const { from: viewFrom, to: viewTo, ...more } = entries[i].view(f.current, f.next);
      [from, to] = [viewFrom, viewTo];
      Object.assign(f.extra, more); // the hash below still covers the whole file
    }
    f.diff = f.action === 'unchanged' || f.action === 'skipped' ? '' : unifiedDiff(from, to, f.path);
  });
  const hash = sha(JSON.stringify(files.map((f) => [f.path, f.current === null ? null : sha(f.current), f.next, f.extra.note ?? null])));
  return { files, hash, backupDir: path.join(backupsDir(project.key, env), stamp(nowMs(ctx))) };
}

/** The preview's `files`: path, action, diff and the entry's own extra fields. */
export const publicFiles = (plan) => plan.files.map((f) => ({ path: f.path, action: f.action, diff: f.diff, ...f.extra }));

// ------------------------------------------------------------------------------------------------------------------ apply

const locks = new Map(); // project key -> tail of the chain of callers

/**
 * Runs `fn` after every earlier caller of the same key has finished (fn failing included); other keys do not wait. Not reentrant:
 * a call with the same key from inside `fn` waits for `fn` itself, so it never runs and both wait forever.
 */
export async function withProjectLock(key, fn) {
  const before = locks.get(key) ?? Promise.resolve();
  let release;
  const gate = new Promise((resolve) => { release = resolve; }); // settles when fn is done, never rejects
  const tail = before.then(() => gate);
  locks.set(key, tail);
  await before;
  try {
    return await fn();
  } finally {
    release();
    if (locks.get(key) === tail) locks.delete(key);
  }
}

/** First `<stamp>`, `<stamp>-1`, ... that does not exist yet, so two applies in one second never share a backup folder. */
async function freshBackupDir(base) {
  for (let n = 0; n < 100; n++) {
    const candidate = n === 0 ? base : `${base}-${n}`;
    if (!(await exists(candidate))) return candidate;
  }
  throw fail(409, 'refused', 'too many backups in the same second', 'EEXIST');
}

/**
 * Mode for a written file: an existing target keeps its mode minus group/other write (never widened, so a 0600 settings file stays
 * 0600); a new one gets the mode its entry asked for.
 */
async function targetMode(abs, newMode) {
  try {
    return ((await fs.lstat(abs)).mode & 0o777) & ~0o022;
  } catch (err) {
    if (err.code !== 'ENOENT') throw err;
    return newMode;
  }
}

/**
 * Every folder between the project root (checked by the caller) and the folder of `rel` passes the project policy of
 * fwrite.js (a real folder you own that other users cannot write; group-writable only on Linux with your primary group). With
 * `create` a missing folder is made 0755 and checked, one level at a time, so only the missing level is ever created. Without it,
 * the walk ends at the first missing folder: nothing below it exists yet.
 */
async function checkChain(root, rel, proj, create) {
  let dir = root;
  for (const part of rel.split('/').slice(0, -1)) {
    dir = path.join(dir, part);
    if (!create && !(await exists(dir))) return;
    await ensureDir(dir, 0o755, proj);
  }
}

/**
 * Writes the created and updated files of `plan` (those `include(file)` accepts; default all), in plan order. The caller has run
 * checkProject(project) first; applySave does not. The project root is checked once, before the first file; then every folder
 * below it is checked in both steps. Every check and every backup runs before the first write, so a refusal leaves the project
 * untouched: per file, the path (checkComponents), `guard(file)` (a caller's own check; throw a `fail(409, ...)` to stop the whole
 * apply), the folder chain, a re-read that must equal the planned `current` (else 409 `conflict`), the byte-for-byte backup, the
 * mode. Then, per file, the chain again (missing folders are made) and the atomic write with the post-write check. A refusal keeps
 * its status and `code`; a partial write adds `written` and `backupDir` to the error body. Nothing here compares the plan hash: the
 * caller recomputes the plan inside withProjectLock, compares, and then calls this. 0.6.0 (PS, P2AU): `beforeWrite()` (a caller's own
 * step, async) runs once after the prepare step and before the first write, only when a file will be written; a throw there is a
 * refusal before any write.
 */
export async function applySave(project, plan, { include = () => true, guard, beforeWrite } = {}, ctx = {}) {
  checkModes(plan.files); // 0.6.0 (PS, P2a): checked again where the mode is used, so a plan changed after planSave cannot widen it
  const written = [];
  let backupDir;
  try {
    const dir = project.dir;
    const proj = { project: true, platform: ctx.platform, gid: ctx.gid }; // platform and gid are injectable for tests only
    const todo = plan.files.filter((f) => (f.action === 'create' || f.action === 'update') && include(f));
    backupDir = await freshBackupDir(plan.backupDir);
    await ensureDir(dir, 0o755, proj); // the project root itself: world-writable is refused, nothing is created yet
    const prepared = [];
    for (const f of todo) {
      const c = await checkComponents(dir, f.path);
      await guard?.(f);
      await checkChain(dir, f.path, proj, false);
      if ((await readText(c.abs, FILE_MAX)) !== f.current) throw fail(409, 'conflict', `${f.path} changed while applying; preview again`);
      await backupFile(c.abs, backupDir, f.path);
      prepared.push({ f, c, mode: await targetMode(c.abs, f.newMode ?? 0o644) });
    }
    if (prepared.length) await beforeWrite?.();
    for (const { f, c, mode } of prepared) {
      await checkChain(dir, f.path, proj, true);
      await writeAtomic(c.dir, c.name, f.next, { mode, root: project.dir, ...proj });
      written.push(f.path);
    }
    // the writes are done: a failed prune (unsafe folder, race) must not turn a successful apply into an error
    if (written.length) await pruneBackups(path.dirname(backupDir), BACKUPS_KEEP, path.basename(backupDir)).catch(() => {});
    return { status: 200, body: { written, backupDir } };
  } catch (err) {
    const res = toResult(err);
    if (written.length) Object.assign(res.body, { written, backupDir }); // partial write: say what landed and where the backups are
    return res;
  }
}
