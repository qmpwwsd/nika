// The shared save flow (SF, src/project-save.js): preview plan, hash, project lock, folder chain, backups and the atomic write that
// Apply rules, the rule file editor and the plugin and skill tools all save project files through. Temp dirs and synthetic names only.
import { test, describe, before, after } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import {
  fail, toResult, sha, checkProject, readText, readTarget, TEXT_MAX, EDIT_REFUSED, checkEditText, eolOf, withEol,
  planSave, publicFiles, withProjectLock, applySave,
} from '../src/project-save.js';
import { keyFor } from '../src/store.js';
import { backupsDir } from '../src/paths.js';
import { unifiedDiff } from '../src/diff.js';
import { diffEl, saveErrorText } from '../public/save-view.js';
import { installDom, withClass } from './fake-dom.js';

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'nika-psave-')));
after(() => fs.rmSync(root, { recursive: true, force: true }));
const NOW = Date.UTC(2026, 10, 8, 3, 4, 5);
const STAMP = '20261108T030405Z';
const stampOf = (ms) => new Date(ms).toISOString().replace(/[-:]/g, '').replace(/\.\d{3}/, '');
const mode = (p) => fs.lstatSync(p).mode & 0o777;

let counter = 0;
/** A fresh fake machine: a project folder and a state folder (the backups go there), plus the ctx every call takes. */
function world() {
  const base = path.join(root, `w${counter++}`);
  const dir = path.join(base, 'repo');
  fs.mkdirSync(dir, { recursive: true });
  const env = { XDG_STATE_HOME: path.join(base, 'state') };
  return { base, dir, env, project: { key: keyFor(dir), dir }, ctx: { env, now: () => NOW } };
}
const put = (w, rel, text, m) => {
  const abs = path.join(w.dir, rel);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, text);
  if (m !== undefined) fs.chmodSync(abs, m);
};
const get = (w, rel) => fs.readFileSync(path.join(w.dir, rel), 'utf8');
const exists = (w, rel) => { try { fs.lstatSync(path.join(w.dir, rel)); return true; } catch { return false; } };
const cur = (w, rel) => (exists(w, rel) ? get(w, rel) : null);
const backups = (w) => { try { return fs.readdirSync(backupsDir(w.project.key, w.env)).sort(); } catch { return []; } };
/** The Entry for `rel` as a caller reads it: `current` is what is on disk now. */
const entry = (w, rel, next, more = {}) => ({ path: rel, current: cur(w, rel), next, ...more });
const plan = (w, entries, ctx = w.ctx) => planSave(w.project, entries, ctx);
const go = async (w, entries, opts, ctx = w.ctx) => applySave(w.project, await plan(w, entries, ctx), opts, ctx);
const shape = (r) => [r.status, r.body.error, r.body.code];

// --------------------------------------------------------------------------------------------------- moved helpers

describe('fail, toResult, sha (moved from src/rules.js)', () => {
  test('(+) a request failure keeps its status, error, message and optional code', () => {
    assert.deepEqual(toResult(fail(400, 'invalid', 'bad input')), { status: 400, body: { error: 'invalid', message: 'bad input' } });
    assert.deepEqual(toResult(fail(409, 'refused', 'nope', 'ESYMLINK')), { status: 409, body: { error: 'refused', message: 'nope', code: 'ESYMLINK' } });
  });
  test('(+) an fs refusal code becomes 409 refused with that code; ELOOP is ESYMLINK', () => {
    assert.deepEqual(toResult(Object.assign(new Error('mode'), { code: 'EMODE' })), { status: 409, body: { error: 'refused', code: 'EMODE', message: 'mode' } });
    assert.equal(toResult(Object.assign(new Error('loop'), { code: 'ELOOP' })).body.code, 'ESYMLINK');
  });
  test('(\u2212) anything else is rethrown (a 500 for the caller), also an error whose code is not E plus capitals', () => {
    assert.throws(() => toResult(new Error('boom')), /boom/);
    assert.throws(() => toResult(Object.assign(new Error('x'), { code: 'ERR_Bad' })), /x/);
  });
  test('(+) sha is the sha256 of the UTF-8 bytes', () => {
    assert.equal(sha('abc'), 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
    assert.equal(sha('\u20ac'), crypto.createHash('sha256').update(Buffer.from('\u20ac', 'utf8')).digest('hex'));
  });
});

describe('checkProject (moved)', () => {
  test('(+) a project whose key is the hash of its real folder passes', async () => {
    const w = world();
    await checkProject(w.project);
  });
  test('(\u2212) a bad shape, a wrong key or a relative folder is 400 invalid', async () => {
    const w = world();
    for (const bad of [null, {}, { key: 'x', dir: w.dir }, { key: keyFor(w.dir), dir: 'relative' }, { key: '0'.repeat(16), dir: w.dir }]) {
      await assert.rejects(checkProject(bad), (e) => e.status === 400 && e.error === 'invalid');
    }
  });
  test('(\u2212) a folder that is gone, is a file, or sits behind a symlink is 409 conflict', async () => {
    const w = world();
    const gone = { key: keyFor(path.join(w.base, 'nope')), dir: path.join(w.base, 'nope') };
    await assert.rejects(checkProject(gone), (e) => e.status === 409 && e.error === 'conflict');
    fs.writeFileSync(path.join(w.base, 'file'), 'x');
    await assert.rejects(checkProject({ key: keyFor(path.join(w.base, 'file')), dir: path.join(w.base, 'file') }), (e) => e.status === 409);
    const link = path.join(w.base, 'link');
    fs.symlinkSync(w.dir, link);
    await assert.rejects(checkProject({ key: keyFor(link), dir: link }), (e) => e.status === 409 && e.error === 'conflict'); // the folder itself is a link
    const behind = path.join(w.base, 'behind');
    fs.symlinkSync(w.base, behind);
    const viaLink = path.join(behind, 'repo'); // a real folder, reached through a linked parent
    await assert.rejects(checkProject({ key: keyFor(viaLink), dir: viaLink }), (e) => e.status === 409 && /moved or is now behind a symlink/.test(e.message));
  });
});

describe('readText and readTarget (moved)', () => {
  test('(+) a safe file is its text; an absent file is null; the cap is inclusive', async () => {
    const w = world();
    put(w, 'a.md', 'caf\u00e9\n');
    assert.equal(await readTarget(w.dir, 'a.md'), 'caf\u00e9\n');
    assert.equal(await readTarget(w.dir, 'missing.md'), null);
    assert.equal(await readText(path.join(w.dir, 'missing.md'), 10), null);
    put(w, 'cap.md', 'a'.repeat(10));
    assert.equal(await readText(path.join(w.dir, 'cap.md'), 10), 'a'.repeat(10));
  });
  test('(\u2212) over the cap is EFBIG, invalid UTF-8 is 400 invalid, a symlink is ESYMLINK, a FIFO is ENOTREG', async () => {
    const w = world();
    put(w, 'big.md', 'a'.repeat(11));
    await assert.rejects(readText(path.join(w.dir, 'big.md'), 10), { code: 'EFBIG' });
    fs.writeFileSync(path.join(w.dir, 'bin.md'), Buffer.from([0xff, 0xfe, 0x41]));
    await assert.rejects(readText(path.join(w.dir, 'bin.md'), 10), (e) => e.status === 400 && e.error === 'invalid');
    fs.symlinkSync(path.join(w.base, 'nowhere'), path.join(w.dir, 'link.md'));
    await assert.rejects(readTarget(w.dir, 'link.md'), { code: 'ESYMLINK' });
    execFileSync('mkfifo', [path.join(w.dir, 'pipe.md')]);
    await assert.rejects(readTarget(w.dir, 'pipe.md'), { code: 'ENOTREG' });
  });
  test('(\u2212) readTarget refuses a path that leaves the project or runs through a symlinked folder', async () => {
    const w = world();
    await assert.rejects(readTarget(w.dir, '../x.md'), { code: 'EPATH' });
    fs.mkdirSync(path.join(w.base, 'out'));
    fs.symlinkSync(path.join(w.base, 'out'), path.join(w.dir, 'rules'));
    await assert.rejects(readTarget(w.dir, 'rules/a.md'), { code: 'ESYMLINK' });
  });
});

// ------------------------------------------------------------------------------------------------ editor text checks

describe('checkEditText', () => {
  const code = (e, status, error, c) => e.status === status && e.error === error && e.code === c;
  test('(+) accepts a tab, LF, an emoji, a BOM, no final newline and the empty text, and returns the text itself', () => {
    for (const ok of ['', 'a\tb\nc', 'no final newline', '\ufeffwith bom\n', 'smile \ud83d\ude00\n', 'nbsp\u00a0here', 'line sep\u2028ok']) {
      assert.equal(checkEditText(ok), ok);
    }
  });
  test('(\u2212) refuses a lone surrogate, CR, NUL, ESC, DEL, U+0085, bidi and zero-width characters with ETEXT', () => {
    for (const bad of ['a\ud800b', 'a\rb', 'a\r\nb', 'a\u0000b', 'a\u001bb', 'a\u0008b', 'a\u007fb', 'a\u0085b', 'a\u009fb', 'a\u202eb', 'a\u200bb', 'a\u200fb', 'a\u2066b', 'a\u2069b', 'a\u061cb', 'a\u000bb', 'a\u000cb']) {
      assert.throws(() => checkEditText(bad), (e) => code(e, 400, 'invalid', 'ETEXT'), JSON.stringify(bad));
    }
  });
  test('(\u2212) refuses a value that is not a string with ETEXT', () => {
    for (const bad of [null, undefined, 5, {}, ['a'], Buffer.from('a')]) {
      assert.throws(() => checkEditText(bad), (e) => code(e, 400, 'invalid', 'ETEXT'));
    }
  });
  test('(+)/(\u2212) the cap counts UTF-8 bytes: 262144 is fine, 262145 is EFBIG, also with a 3-byte character across the edge', () => {
    assert.equal(TEXT_MAX, 262144);
    assert.equal(checkEditText('a'.repeat(262144)).length, 262144);
    assert.equal(checkEditText(`${'a'.repeat(262141)}\u20ac`).length, 262142); // exactly 262144 bytes, 262142 characters
    assert.throws(() => checkEditText('a'.repeat(262145)), (e) => code(e, 400, 'invalid', 'EFBIG'));
    // 262144 characters but 262146 bytes: a length check would let it through
    assert.throws(() => checkEditText(`${'a'.repeat(262143)}\u20ac`), (e) => code(e, 400, 'invalid', 'EFBIG'));
  });
  test('(+)/(\u2212) a caller can pass a smaller cap (SKILL.md: 64 KB)', () => {
    assert.equal(checkEditText('a'.repeat(65536), { max: 65536 }).length, 65536);
    assert.throws(() => checkEditText('a'.repeat(65537), { max: 65536 }), (e) => code(e, 400, 'invalid', 'EFBIG'));
    assert.throws(() => checkEditText('a\u20ac', { max: 3 }), (e) => code(e, 400, 'invalid', 'EFBIG'));
  });
  test('(\u2212) a max that is not a positive integer is a code error (TypeError), never a silent "no cap": NaN, 0, -1, 1.5, Infinity, null, a string', () => {
    for (const max of [NaN, 0, -1, 1.5, Infinity, null, '65536']) {
      assert.throws(() => checkEditText('a', { max }), TypeError, String(max));
      assert.throws(() => checkEditText('a'.repeat(TEXT_MAX + 1), { max }), TypeError, `${max}, over the default cap`);
    }
  });
  test('(\u2212) a max above TEXT_MAX is a code error (TypeError): a caller may lower the cap, never raise it (0.6.0, PS, P2a)', () => {
    for (const max of [TEXT_MAX + 1, 2 ** 40, Number.MAX_SAFE_INTEGER]) {
      assert.throws(() => checkEditText('a', { max }), TypeError, String(max));
      assert.throws(() => checkEditText('a'.repeat(TEXT_MAX + 1), { max }), TypeError, `${max}, a text over the default cap`);
    }
    assert.equal(checkEditText('a'.repeat(TEXT_MAX), { max: TEXT_MAX }).length, TEXT_MAX, 'TEXT_MAX itself is allowed');
  });
  test('(+) the default cap (no options, no max, max undefined) and a smaller integer cap still work', () => {
    for (const opts of [undefined, {}, { max: undefined }]) assert.equal(checkEditText('a', opts), 'a');
    assert.equal(checkEditText('a', { max: 1 }), 'a');
    assert.throws(() => checkEditText('ab', { max: 1 }), (e) => code(e, 400, 'invalid', 'EFBIG'));
  });
  test('(+) a refused character is ETEXT even when the text is also over the cap (the character is judged first)', () => {
    assert.throws(() => checkEditText(`${'a'.repeat(262200)}\u0000`), (e) => code(e, 400, 'invalid', 'ETEXT'));
  });
  test('EDIT_REFUSED: the cleanBlock set without tab, LF and CR (a table of single characters)', () => {
    const hit = [0x00, 0x08, 0x0b, 0x0c, 0x0e, 0x1b, 0x1f, 0x7f, 0x85, 0x9f, 0x61c, 0x200b, 0x200f, 0x202a, 0x202e, 0x2066, 0x2069];
    const miss = [0x09, 0x0a, 0x0d, 0x20, 0x41, 0xa0, 0xa1, 0x2028, 0x2029, 0x200a, 0x2010, 0x2060, 0xfeff, 0x1f600];
    for (const cp of hit) assert.equal(EDIT_REFUSED.test(String.fromCodePoint(cp)), true, cp.toString(16));
    for (const cp of miss) assert.equal(EDIT_REFUSED.test(String.fromCodePoint(cp)), false, cp.toString(16));
    assert.equal(EDIT_REFUSED.global, false, 'a shared global regex would carry lastIndex between calls');
  });
});

describe('eolOf and withEol', () => {
  test('(+) lf, crlf and the empty text', () => {
    assert.equal(eolOf(''), 'lf');
    assert.equal(eolOf('a\nb\n'), 'lf');
    assert.equal(eolOf('no newline at all'), 'lf');
    assert.equal(eolOf('a\r\nb\r\n'), 'crlf');
    assert.equal(eolOf('a\r\nb'), 'crlf');
    assert.equal(eolOf('\r\n'), 'crlf');
  });
  test('(\u2212) a lone CR, CRLF beside LF, or a CR at the end is mixed', () => {
    for (const mixed of ['a\rb', 'a\r\nb\n', 'a\nb\r\n', 'a\r\n\r', 'a\r', '\r\r\n']) assert.equal(eolOf(mixed), 'mixed', JSON.stringify(mixed));
  });
  test('(+) withEol turns LF text into CRLF text and leaves LF alone; the round trip reads back as crlf', () => {
    assert.equal(withEol('a\nb\n', 'crlf'), 'a\r\nb\r\n');
    assert.equal(withEol('a\nb', 'lf'), 'a\nb');
    assert.equal(withEol('', 'crlf'), '');
    assert.equal(eolOf(withEol('x\ny\n', 'crlf')), 'crlf');
  });
  test('(\u2212) withEol refuses an eol it cannot write (mixed or unknown)', () => {
    assert.throws(() => withEol('a\n', 'mixed'), TypeError);
    assert.throws(() => withEol('a\n', 'cr'), TypeError);
  });
});

// ------------------------------------------------------------------------------------------------------------ planSave

describe('planSave', () => {
  const view = (current, next) => ({ from: `view:${current ?? ''}\n`, to: `view:${next ?? ''}\n`, keptKeys: 2 });

  test('(+) the action of each entry: skipped, unchanged (null next or the same text), create, update', async () => {
    const w = world();
    const p = await plan(w, [
      { path: 'skip.md', current: null, next: null, skip: true },
      { path: 'null.md', current: 'x\n', next: null },
      { path: 'same.md', current: 'x\n', next: 'x\n' },
      { path: 'new.md', current: null, next: 'n\n' },
      { path: 'old.md', current: 'a\n', next: 'b\n' },
      { path: 'skipped-with-text.md', current: 'a\n', next: 'b\n', skip: true },
    ]);
    assert.deepEqual(p.files.map((f) => [f.path, f.action]), [
      ['skip.md', 'skipped'], ['null.md', 'unchanged'], ['same.md', 'unchanged'], ['new.md', 'create'], ['old.md', 'update'], ['skipped-with-text.md', 'skipped'],
    ]);
  });

  test('(+) the diff is empty for unchanged and skipped, a unified diff for create and update', async () => {
    const w = world();
    const p = await plan(w, [
      { path: 'same.md', current: 'x\n', next: 'x\n' },
      { path: 'skip.md', current: 'x\n', next: 'y\n', skip: true },
      { path: 'new.md', current: null, next: 'n\n' },
      { path: 'old.md', current: 'a\nb\n', next: 'a\nc\n' },
    ]);
    assert.deepEqual(p.files.map((f) => f.diff === ''), [true, true, false, false]);
    assert.match(p.files[2].diff, /^--- a\/new\.md\n\+\+\+ b\/new\.md\n@@ -0,0 \+1 @@\n\+n\n$/);
    assert.match(p.files[3].diff, /^--- a\/old\.md\n\+\+\+ b\/old\.md\n/);
    assert.match(p.files[3].diff, /\n-b\n\+c\n$/);
  });

  test('(+) every plan file carries path, current, next, extra ({} when missing), skip (false) and newMode (0644)', async () => {
    const w = world();
    const given = { note: 'n' };
    const p = await plan(w, [{ path: 'a.md', current: null, next: 'x' }, { path: 'b.md', current: 'o', next: 'p', extra: given, newMode: 0o600 }]);
    assert.deepEqual(Object.keys(p).sort(), ['backupDir', 'files', 'hash']);
    assert.deepEqual(p.files[0], { path: 'a.md', current: null, next: 'x', action: 'create', diff: p.files[0].diff, extra: {}, skip: false, newMode: 0o644 });
    assert.deepEqual([p.files[1].extra, p.files[1].newMode], [{ note: 'n' }, 0o600]);
    assert.deepEqual(given, { note: 'n' }, 'the caller\'s extra object is not changed');
  });

  test('(\u2212) a newMode other than 0600 or 0644 is a code error (TypeError): 0666, 0777, 04755, 0640, null, a string; nothing is written', async () => {
    const w = world();
    for (const bad of [0o666, 0o777, 0o4755, 0o640, null, '0644']) {
      await assert.rejects(go(w, [{ path: 'ok.md', current: null, next: 'x' }, { path: 'm.md', current: null, next: 'x', newMode: bad }]), TypeError, String(bad));
    }
    assert.deepEqual(fs.readdirSync(w.dir), [], 'not even the entry before it');
    assert.deepEqual(backups(w), []);
  });

  test('(\u2212) a plan whose newMode was changed after planSave is refused by applySave too (TypeError): nothing written, no backup (0.6.0, PS, P2a)', async () => {
    for (const bad of [0o777, 0o666, 0o4755, null, '0644']) {
      const w = world();
      const p = await plan(w, [{ path: 'ok.md', current: null, next: 'x' }, { path: 'late.md', current: null, next: 'x' }]);
      p.files[1].newMode = bad;
      await assert.rejects(applySave(w.project, p, {}, w.ctx), TypeError, String(bad));
      assert.deepEqual(fs.readdirSync(w.dir), [], `${String(bad)}: not even the entry before it`);
      assert.deepEqual(backups(w), []);
    }
  });

  test('(+) newMode 0600, 0644 and absent (left out or undefined) are accepted and written as asked', async () => {
    const w = world();
    const r = await go(w, [
      { path: 'a.md', current: null, next: 'x', newMode: 0o600 },
      { path: 'b.md', current: null, next: 'x', newMode: 0o644 },
      { path: 'c.md', current: null, next: 'x' },
      { path: 'd.md', current: null, next: 'x', newMode: undefined },
    ]);
    assert.equal(r.status, 200, JSON.stringify(r.body));
    assert.deepEqual(['a.md', 'b.md', 'c.md', 'd.md'].map((n) => mode(path.join(w.dir, n))), [0o600, 0o644, 0o644, 0o644]);
  });

  test('(+) view gives the diff its from/to and puts its other fields into extra, also for an unchanged entry', async () => {
    const w = world();
    const p = await plan(w, [
      { path: 's.json', current: '{"a":1}', next: '{"a":2}', extra: { keysPreserved: true }, view },
      { path: 't.json', current: '{"a":1}', next: '{"a":1}', extra: { keysPreserved: true }, view },
    ]);
    assert.deepEqual(p.files[0].extra, { keysPreserved: true, keptKeys: 2 });
    assert.deepEqual(Object.keys(p.files[0].extra), ['keysPreserved', 'keptKeys'], 'the key order of the preview body');
    assert.match(p.files[0].diff, /-view:\{"a":1\}\n\+view:\{"a":2\}\n/);
    assert.equal(p.files[1].diff, '');
    assert.equal(p.files[1].extra.keptKeys, 2);
    assert.equal(p.files[0].next, '{"a":2}', 'the plan keeps the real text; only the diff uses the view');
  });

  const formula = (files) => sha(JSON.stringify(files.map((f) => [f.path, f.current === null ? null : sha(f.current), f.next, f.extra?.note ?? null])));
  const FIXED = [
    { path: 'a.md', current: 'old\n', next: 'new\n' },
    { path: 'b.md', current: null, next: 'x\n', extra: { note: 'n' } },
    { path: 'c.md', current: 'k', next: null },
  ];

  test('(+) the hash is the template formula: sha256 of [path, sha(current) | null, next, note | null] per file', async () => {
    const w = world();
    const p = await plan(w, FIXED);
    assert.equal(p.hash, formula(FIXED));
    // the same value, written out once: the formula of src/rules.js before SF, so the template's hash is unchanged by the extraction
    assert.equal(p.hash, 'd7b22c42ca54e2d3f5d676f0b86cef1dabfa0402833b6a7c424cec2cd277a071');
  });

  test('(+) the hash changes with the path, current, next and note of any file, and not with other extra fields, view or mode', async () => {
    const w = world();
    const base = (await plan(w, FIXED)).hash;
    const variant = async (i, patch) => (await plan(w, FIXED.map((f, j) => (j === i ? { ...f, ...patch } : f)))).hash;
    assert.notEqual(await variant(0, { path: 'a2.md' }), base);
    assert.notEqual(await variant(0, { current: 'old2\n' }), base);
    assert.notEqual(await variant(0, { next: 'new2\n' }), base);
    assert.notEqual(await variant(1, { extra: { note: 'other' } }), base);
    assert.notEqual(await variant(0, { extra: { note: 'now a note' } }), base);
    assert.notEqual(await variant(1, { extra: {} }), base, 'a dropped note');
    assert.notEqual(await variant(2, { current: null }), base);
    assert.equal(await variant(0, { extra: { foreign: true }, newMode: 0o600, view }), base);
  });

  test('(+) the backup folder is <state>/nika/backups/<key>/<stamp of ctx.now>; now may be a number or a function; a bad now is the clock', async () => {
    const w = world();
    const want = path.join(backupsDir(w.project.key, w.env), STAMP);
    assert.equal((await plan(w, FIXED)).backupDir, want);
    assert.equal((await plan(w, FIXED, { env: w.env, now: NOW })).backupDir, want);
    assert.equal((await plan(w, FIXED, { env: w.env, now: () => NOW + 1000 })).backupDir, path.join(backupsDir(w.project.key, w.env), stampOf(NOW + 1000)));
    assert.match(path.basename((await plan(w, FIXED, { env: w.env, now: NaN })).backupDir), /^\d{8}T\d{6}Z$/);
    assert.match(path.basename((await plan(w, FIXED, { env: w.env })).backupDir), /^\d{8}T\d{6}Z$/);
  });

  test('(+) planSave reads nothing and writes nothing', async () => {
    const w = world();
    await plan(w, FIXED);
    assert.deepEqual(fs.readdirSync(w.dir), []);
    assert.equal(fs.existsSync(path.join(w.base, 'state')), false);
  });
});

describe('publicFiles', () => {
  test('(+) path, action, diff and the extra fields of each file, in plan order, and nothing else', async () => {
    const w = world();
    const p = await plan(w, [
      { path: 'a.md', current: null, next: 'x\n', extra: { generated: true } },
      { path: 'b.md', current: 'q', next: 'q', extra: { note: 'kept' } },
    ]);
    assert.deepEqual(publicFiles(p), [
      { path: 'a.md', action: 'create', diff: p.files[0].diff, generated: true },
      { path: 'b.md', action: 'unchanged', diff: '', note: 'kept' },
    ]);
    assert.equal(publicFiles({ files: [] }).length, 0);
  });
});

// ----------------------------------------------------------------------------------------------------------- applySave

describe('applySave (+)', () => {
  test('(+) writes the changed files in plan order and answers { written, backupDir }; unchanged and skipped files are left alone', async () => {
    const w = world();
    put(w, 'keep.md', 'same\n');
    put(w, 'two.md', 'old\n');
    const p = await plan(w, [
      entry(w, 'z.md', 'z\n'),
      entry(w, 'keep.md', 'same\n'),
      entry(w, 'two.md', 'new\n'),
      { path: 'skip.md', current: null, next: null, skip: true },
      entry(w, 'a.md', 'a\n'),
    ]);
    const r = await applySave(w.project, p, {}, w.ctx);
    assert.equal(r.status, 200);
    assert.deepEqual(r.body, { written: ['z.md', 'two.md', 'a.md'], backupDir: path.join(backupsDir(w.project.key, w.env), STAMP) });
    assert.deepEqual([get(w, 'z.md'), get(w, 'two.md'), get(w, 'a.md'), get(w, 'keep.md')], ['z\n', 'new\n', 'a\n', 'same\n']);
    assert.equal(exists(w, 'skip.md'), false);
    assert.deepEqual(fs.readdirSync(w.dir).filter((n) => n.endsWith('.tmp')), [], 'no temp file is left');
  });

  test('(+) modes: an existing file keeps its mode minus group/other write, a new file is 0644, newMode is honoured for a new file only', async () => {
    const w = world();
    put(w, 'g.md', 'a', 0o664);
    put(w, 'p.md', 'a', 0o600);
    put(w, 'x.md', 'a', 0o755);
    put(w, 'o.md', 'a', 0o666);
    put(w, 'e.md', 'a', 0o644);
    const r = await go(w, [
      entry(w, 'g.md', 'b'), entry(w, 'p.md', 'b'), entry(w, 'x.md', 'b'), entry(w, 'o.md', 'b'), entry(w, 'e.md', 'b', { newMode: 0o600 }),
      { path: 'n.md', current: null, next: 'b' },
      { path: 's.json', current: null, next: 'b', newMode: 0o600 },
    ]);
    assert.equal(r.status, 200);
    const modes = Object.fromEntries(['g.md', 'p.md', 'x.md', 'o.md', 'e.md', 'n.md', 's.json'].map((n) => [n, mode(path.join(w.dir, n))]));
    assert.deepEqual(modes, { 'g.md': 0o644, 'p.md': 0o600, 'x.md': 0o755, 'o.md': 0o644, 'e.md': 0o644, 'n.md': 0o644, 's.json': 0o600 });
  });

  test('(+) one backup folder holds a byte-for-byte copy of every overwritten file at its relative path; created files have none', async () => {
    const w = world();
    const crlf = 'one\r\ntwo\r\nno final newline';
    put(w, 'a.md', crlf);
    put(w, 'sub/dir/b.md', '\ufeffbom \u20ac\n');
    const r = await go(w, [entry(w, 'a.md', 'A\n'), entry(w, 'sub/dir/b.md', 'B\n'), { path: 'fresh/c.md', current: null, next: 'C\n' }]);
    assert.equal(r.status, 200);
    const dir = r.body.backupDir;
    assert.deepEqual(backups(w), [STAMP]);
    assert.deepEqual(fs.readFileSync(path.join(dir, 'a.md')), Buffer.from(crlf, 'utf8'));
    assert.deepEqual(fs.readFileSync(path.join(dir, 'sub/dir/b.md')), Buffer.from('\ufeffbom \u20ac\n', 'utf8'));
    assert.equal(fs.existsSync(path.join(dir, 'fresh')), false, 'a created file has no backup');
    assert.equal(mode(dir), 0o700);
    assert.equal(mode(path.join(dir, 'a.md')), 0o600);
  });

  test('(+) nothing to write: 200 with an empty written list, no backup folder, no file touched', async () => {
    const w = world();
    put(w, 'a.md', 'same\n');
    const p = await plan(w, [entry(w, 'a.md', 'same\n'), { path: 'b.md', current: null, next: null }, { path: 's.md', current: null, next: null, skip: true }]);
    const r = await applySave(w.project, p, {}, w.ctx);
    assert.deepEqual([r.status, r.body.written, r.body.backupDir], [200, [], p.backupDir]);
    assert.deepEqual(backups(w), []);
    assert.equal(fs.existsSync(p.backupDir), false);
    assert.equal(fs.existsSync(path.join(w.base, 'state')), false);
  });

  test('(+) a create alone makes no backup folder either', async () => {
    const w = world();
    const r = await go(w, [{ path: 'a.md', current: null, next: 'a\n' }]);
    assert.equal(r.status, 200);
    assert.deepEqual(backups(w), []);
  });

  test('(+) two applies in one second get <stamp> and <stamp>-1', async () => {
    const w = world();
    put(w, 'a.md', '0');
    for (const next of ['1', '2']) assert.equal((await go(w, [entry(w, 'a.md', next)])).status, 200);
    assert.deepEqual(backups(w), [STAMP, `${STAMP}-1`]);
    assert.equal(fs.readFileSync(path.join(backupsDir(w.project.key, w.env), `${STAMP}-1`, 'a.md'), 'utf8'), '1');
  });

  test('(+) the 11th apply prunes the oldest backup folder, keeping 10', async () => {
    const w = world();
    put(w, 'a.md', 'v0');
    for (let i = 0; i < 11; i++) {
      const ctx = { env: w.env, now: () => NOW + i * 1000 };
      assert.equal((await go(w, [entry(w, 'a.md', `v${i + 1}`)], {}, ctx)).status, 200, `apply ${i}`);
      assert.equal(backups(w).length, Math.min(i + 1, 10), `after apply ${i}`);
    }
    const names = backups(w);
    assert.equal(names.includes(stampOf(NOW)), false, 'the oldest is gone');
    assert.deepEqual(names, Array.from({ length: 10 }, (_, k) => stampOf(NOW + (k + 1) * 1000)));
  });

  test('(+) the prune never follows or removes a symlink or a foreign name in the backups folder', async () => {
    const w = world();
    put(w, 'a.md', 'v0');
    const base = backupsDir(w.project.key, w.env);
    fs.mkdirSync(path.join(w.base, 'precious'));
    fs.writeFileSync(path.join(w.base, 'precious', 'f'), 'keep');
    fs.mkdirSync(base, { recursive: true, mode: 0o700 });
    fs.symlinkSync(path.join(w.base, 'precious'), path.join(base, '20200101T000000Z'));
    fs.mkdirSync(path.join(base, 'notes'));
    for (let i = 0; i < 12; i++) await go(w, [entry(w, 'a.md', `v${i + 1}`)], {}, { env: w.env, now: () => NOW + i * 1000 });
    assert.equal(fs.readFileSync(path.join(w.base, 'precious', 'f'), 'utf8'), 'keep');
    assert.equal(fs.existsSync(path.join(base, 'notes')), true);
  });

  test('(+) include decides which changed files are written; the rest are neither written nor backed up', async () => {
    const w = world();
    put(w, 'a.md', 'a0');
    put(w, 'opt.md', 'o0');
    const seen = [];
    const r = await go(w, [entry(w, 'a.md', 'a1'), entry(w, 'opt.md', 'o1', { extra: { optional: true } })], { include: (f) => { seen.push(f.path); return !f.extra.optional; } });
    assert.deepEqual(r.body.written, ['a.md']);
    assert.deepEqual([get(w, 'a.md'), get(w, 'opt.md')], ['a1', 'o0']);
    assert.deepEqual(fs.readdirSync(r.body.backupDir), ['a.md']);
    assert.deepEqual(seen.sort(), ['a.md', 'opt.md']);
    const again = await go(w, [entry(w, 'opt.md', 'o1', { extra: { optional: true } })], { include: () => true });
    assert.deepEqual(again.body.written, ['opt.md']);
  });

  test('(+) guard runs once for each file that would be written, with the plan entry, before the first write', async () => {
    const w = world();
    put(w, 'a.md', 'a0');
    const seen = [];
    const r = await go(w, [entry(w, 'a.md', 'a1'), entry(w, 'same.md', null), { path: 'n.md', current: null, next: 'n' }], {
      guard: async (f) => { seen.push([f.path, f.action, exists(w, 'n.md'), get(w, 'a.md')]); },
    });
    assert.equal(r.status, 200);
    assert.deepEqual(seen, [['a.md', 'update', false, 'a0'], ['n.md', 'create', false, 'a0']]);
  });

  test('(+) beforeWrite (0.6.0, PS, P2AU) runs once, after every guard and backup and before the first write', async () => {
    const w = world();
    put(w, 'a.md', 'a0');
    const p = await plan(w, [entry(w, 'a.md', 'a1'), { path: 'n.md', current: null, next: 'n' }]);
    const seen = [];
    const r = await applySave(w.project, p, {
      guard: async (f) => { seen.push(`guard ${f.path}`); },
      beforeWrite: async () => { seen.push(['before', fs.readFileSync(path.join(p.backupDir, 'a.md'), 'utf8'), get(w, 'a.md'), exists(w, 'n.md')]); },
    }, w.ctx);
    assert.equal(r.status, 200);
    assert.deepEqual(seen, ['guard a.md', 'guard n.md', ['before', 'a0', 'a0', false]]);
    assert.deepEqual([get(w, 'a.md'), get(w, 'n.md')], ['a1', 'n']);
  });

  test('(+) missing folders are created 0755 one level at a time and the file is written below them', async () => {
    const w = world();
    const r = await go(w, [{ path: 'one/two/three.md', current: null, next: 'x\n' }, { path: 'one/four.md', current: null, next: 'y\n' }]);
    assert.deepEqual(r.body.written, ['one/two/three.md', 'one/four.md']);
    for (const d of ['one', 'one/two']) {
      assert.equal(fs.lstatSync(path.join(w.dir, d)).isDirectory(), true);
      assert.equal(mode(path.join(w.dir, d)) & 0o022, 0, `${d} is not group or world writable`);
    }
    assert.equal(get(w, 'one/two/three.md'), 'x\n');
  });
});

describe('applySave (\u2212) a change after the plan, a bad target, a bad folder', () => {
  test('(\u2212) a target changed after the plan: 409 conflict with today\'s exact message and no code; nothing written, no backup folder', async () => {
    const w = world();
    put(w, 'a.md', 'before\n');
    put(w, 'b.md', 'b0\n');
    const p = await plan(w, [entry(w, 'a.md', 'after\n'), entry(w, 'b.md', 'b1\n')]);
    put(w, 'a.md', 'someone else wrote this\n');
    const r = await applySave(w.project, p, {}, w.ctx);
    assert.equal(r.status, 409);
    assert.deepEqual(r.body, { error: 'conflict', message: 'a.md changed while applying; preview again' });
    assert.equal('code' in r.body, false);
    assert.deepEqual([get(w, 'a.md'), get(w, 'b.md')], ['someone else wrote this\n', 'b0\n']);
    assert.deepEqual(backups(w), []);
  });

  test('(\u2212) a file that appeared, vanished or changed by one byte after the plan is the same conflict', async () => {
    for (const [label, start, change] of [
      ['appeared', () => {}, (w) => put(w, 'a.md', 'x')],
      ['vanished', (w) => put(w, 'a.md', 'x'), (w) => fs.rmSync(path.join(w.dir, 'a.md'))],
      ['one byte', (w) => put(w, 'a.md', 'xy'), (w) => put(w, 'a.md', 'xz')],
    ]) {
      const w = world();
      start(w);
      const p = await plan(w, [entry(w, 'a.md', 'next')]);
      change(w);
      const r = await applySave(w.project, p, {}, w.ctx);
      assert.deepEqual([r.status, r.body.error, r.body.message], [409, 'conflict', 'a.md changed while applying; preview again'], label);
      assert.notEqual(cur(w, 'a.md'), 'next', label);
    }
  });

  test('(\u2212) a later file that changed leaves the earlier files unwritten too (every check runs before the first write)', async () => {
    const w = world();
    put(w, 'a.md', 'a0');
    put(w, 'b.md', 'b0');
    const p = await plan(w, [entry(w, 'a.md', 'a1'), entry(w, 'b.md', 'b1')]);
    put(w, 'b.md', 'changed');
    const r = await applySave(w.project, p, {}, w.ctx);
    assert.equal(r.status, 409);
    assert.deepEqual([get(w, 'a.md'), get(w, 'b.md')], ['a0', 'changed']);
  });

  test('(\u2212) a throwing guard stops the whole apply before any write', async () => {
    const w = world();
    put(w, 'a.md', 'a0');
    const p = await plan(w, [entry(w, 'a.md', 'a1'), { path: 'n.md', current: null, next: 'n' }]);
    const r = await applySave(w.project, p, { guard: async (f) => { if (f.path === 'n.md') throw fail(409, 'conflict', 'guarded'); } }, w.ctx);
    assert.deepEqual([r.status, r.body], [409, { error: 'conflict', message: 'guarded' }]);
    assert.deepEqual([get(w, 'a.md'), exists(w, 'n.md')], ['a0', false]);
  });

  test('(\u2212) a throwing beforeWrite (0.6.0, PS, P2AU) is a refusal before any write: its own answer, or 409 refused for an fs code; nothing written, no written list', async () => {
    for (const [err, want] of [
      [fail(409, 'refused', 'held'), { error: 'refused', message: 'held' }],
      [Object.assign(new Error('denied'), { code: 'EACCES' }), { error: 'refused', code: 'EACCES', message: 'denied' }],
    ]) {
      const w = world();
      put(w, 'a.md', 'a0');
      const p = await plan(w, [entry(w, 'a.md', 'a1'), { path: 'n.md', current: null, next: 'n' }]);
      const r = await applySave(w.project, p, { beforeWrite: async () => { throw err; } }, w.ctx);
      assert.deepEqual([r.status, r.body], [409, want]);
      assert.deepEqual([get(w, 'a.md'), exists(w, 'n.md')], ['a0', false]);
    }
  });

  test('(\u2212) beforeWrite (0.6.0, PS, P2AU) does not run when nothing is written, nor when the prepare loop refused; it does run for a write', async () => {
    const w = world();
    put(w, 'a.md', 'a0');
    let calls = 0;
    const beforeWrite = async () => { calls++; };
    assert.equal((await go(w, [entry(w, 'a.md', 'a0')], { beforeWrite })).status, 200, 'unchanged only');
    assert.equal((await go(w, [entry(w, 'opt.md', 'o', { extra: { optional: true } })], { beforeWrite, include: (f) => !f.extra.optional })).status, 200, 'left out by include');
    const stale = await plan(w, [entry(w, 'a.md', 'a1')]);
    put(w, 'a.md', 'a2');
    assert.equal((await applySave(w.project, stale, { beforeWrite }, w.ctx)).body.error, 'conflict', 'a re-read refusal');
    assert.equal((await go(w, [entry(w, 'a.md', 'a3')], { beforeWrite, guard: async () => { throw fail(409, 'conflict', 'guarded'); } })).status, 409, 'a guard refusal');
    assert.equal(calls, 0);
    assert.equal((await go(w, [entry(w, 'a.md', 'a3')], { beforeWrite })).status, 200);
    assert.equal(calls, 1, 'one write: one call');
  });

  test('(\u2212) a symlinked target, a hard-linked target and a folder in place of a file are refused, nothing written', async () => {
    const w = world();
    fs.writeFileSync(path.join(w.base, 'outside.md'), 'outside\n');
    fs.symlinkSync(path.join(w.base, 'outside.md'), path.join(w.dir, 'link.md'));
    put(w, 'orig.md', 'orig\n');
    fs.linkSync(path.join(w.dir, 'orig.md'), path.join(w.dir, 'hard.md'));
    fs.mkdirSync(path.join(w.dir, 'dir.md'));
    const cases = { 'link.md': ['ESYMLINK', null], 'hard.md': ['ENLINK', 'orig\n'], 'dir.md': ['ENOTREG', null] };
    for (const [rel, [code, text]] of Object.entries(cases)) {
      const r = await go(w, [{ path: rel, current: text, next: 'new\n' }]);
      assert.deepEqual([r.status, r.body.error, r.body.code], [409, 'refused', code], rel);
    }
    assert.equal(fs.readFileSync(path.join(w.base, 'outside.md'), 'utf8'), 'outside\n');
    assert.equal(get(w, 'orig.md'), 'orig\n');
    assert.deepEqual(backups(w), []);
  });

  test('(\u2212) a FIFO target is refused without being opened for reading (it would block)', { timeout: 20000 }, async () => {
    const w = world();
    execFileSync('mkfifo', [path.join(w.dir, 'pipe.md')]);
    const r = await go(w, [{ path: 'pipe.md', current: null, next: 'new\n' }]);
    assert.deepEqual(shape(r), [409, 'refused', 'ENOTREG']);
    assert.equal(fs.lstatSync(path.join(w.dir, 'pipe.md')).isFIFO(), true);
  });

  test('(\u2212) a symlinked folder at each level of a three-level path is refused and nothing is written through it', async () => {
    const names = ['l1', 'l2', 'l3'];
    for (let level = 0; level < 3; level++) {
      const w = world();
      const out = path.join(w.base, 'out');
      fs.mkdirSync(path.join(out, ...names.slice(level + 1)), { recursive: true });
      fs.mkdirSync(path.join(w.dir, ...names.slice(0, level)), { recursive: true });
      fs.symlinkSync(out, path.join(w.dir, ...names.slice(0, level), names[level]));
      const r = await go(w, [{ path: 'l1/l2/l3/f.md', current: null, next: 'x\n' }]);
      assert.deepEqual(shape(r), [409, 'refused', 'ESYMLINK'], `level ${level}`);
      assert.equal(fs.existsSync(path.join(out, ...names.slice(level + 1), 'f.md')), false, `level ${level}: written through the link`);
      assert.deepEqual(fs.readdirSync(out), level === 2 ? [] : [names[level + 1]], `level ${level}`);
    }
  });

  test('(\u2212) a folder that is a file, anywhere on the path, is ENOTDIR', async () => {
    const w = world();
    put(w, 'rules', 'i am a file');
    assert.deepEqual(shape(await go(w, [{ path: 'rules/a.md', current: null, next: 'x' }])), [409, 'refused', 'ENOTDIR']);
    put(w, 'a/b', 'file');
    assert.deepEqual(shape(await go(w, [{ path: 'a/b/c/f.md', current: null, next: 'x' }])), [409, 'refused', 'ENOTDIR']);
  });

  test('(\u2212) a path with .., ., an empty segment or a leading slash is refused (EPATH) and nothing is written', async () => {
    const w = world();
    for (const bad of ['../x.md', 'a/../../x.md', './x.md', 'a/./b.md', 'a//b.md', '/abs.md', 'a/b/']) {
      const r = await go(w, [{ path: bad, current: null, next: 'x' }]);
      assert.deepEqual(shape(r), [409, 'refused', 'EPATH'], bad);
    }
    assert.deepEqual(fs.readdirSync(w.base).sort(), ['repo']);
    assert.deepEqual(fs.readdirSync(w.dir), []);
  });

  test('(\u2212) a project folder that is world-writable is refused before anything is written', async () => {
    const w = world();
    fs.chmodSync(w.dir, 0o777);
    const r = await go(w, [{ path: 'a.md', current: null, next: 'x' }]);
    assert.deepEqual(shape(r), [409, 'refused', 'EMODE']);
    assert.deepEqual(fs.readdirSync(w.dir), []);
  });

  test('(\u2212) 100 backup folders in one second: 409 refused EEXIST, nothing written', async () => {
    const w = world();
    put(w, 'a.md', 'a0');
    const base = backupsDir(w.project.key, w.env);
    fs.mkdirSync(path.join(base, STAMP), { recursive: true });
    for (let n = 1; n < 100; n++) fs.mkdirSync(path.join(base, `${STAMP}-${n}`));
    const r = await go(w, [entry(w, 'a.md', 'a1')]);
    assert.deepEqual(shape(r), [409, 'refused', 'EEXIST']);
    assert.match(r.body.message, /too many backups in the same second/);
    assert.equal(get(w, 'a.md'), 'a0');
  });

  test('(\u2212) a failure after the first write says what landed and where the backups are', async () => {
    const w = world();
    put(w, 'a.md', 'a0');
    // the temp file name (dot, name, 12 hex, .tmp) is longer than a name may be; the target name alone is not: the failure comes in the write step
    const long = `${'n'.repeat(245)}.md`;
    const p = await plan(w, [entry(w, 'a.md', 'a1'), { path: long, current: null, next: 'x' }]);
    const r = await applySave(w.project, p, {}, w.ctx);
    assert.equal(r.status, 409);
    assert.equal(r.body.error, 'refused');
    assert.deepEqual(r.body.written, ['a.md']);
    assert.equal(r.body.backupDir, p.backupDir);
    assert.equal(get(w, 'a.md'), 'a1');
    assert.equal(fs.readFileSync(path.join(p.backupDir, 'a.md'), 'utf8'), 'a0');
  });

  test('(\u2212) a failure before any write does not carry written or backupDir', async () => {
    const w = world();
    const r = await go(w, [{ path: '../x.md', current: null, next: 'x' }]);
    assert.deepEqual(Object.keys(r.body).sort(), ['code', 'error', 'message']);
  });
});

describe('applySave: the folder chain covers every folder from the project root down', () => {
  const chain = (w) => [{ path: 'a/b/f.md', current: null, next: 'x\n' }];
  const world3 = (leaf = true) => {
    const w = world();
    fs.mkdirSync(path.join(w.dir, 'a', ...(leaf ? ['b'] : [])), { recursive: true });
    return w;
  };

  test('(\u2212) a world-writable folder is EMODE at the root, in the middle and at the leaf, on any platform; nothing is written', async () => {
    for (const where of ['', 'a', 'a/b']) {
      const w = world3();
      fs.chmodSync(path.join(w.dir, where), 0o777);
      for (const ctx of [w.ctx, { ...w.ctx, platform: 'linux', gid: fs.lstatSync(path.join(w.dir, where)).gid }]) {
        const r = await go(w, chain(w), {}, ctx);
        assert.deepEqual(shape(r), [409, 'refused', 'EMODE'], `${where || 'root'} ${ctx.platform ?? ''}`);
      }
      assert.equal(exists(w, 'a/b/f.md'), false, where);
    }
  });

  test('(\u2212) the same when the leaf folder does not exist yet: a world-writable folder above it is refused before it is created', async () => {
    const w = world3(false);
    fs.chmodSync(path.join(w.dir, 'a'), 0o777);
    const r = await go(w, chain(w));
    assert.deepEqual(shape(r), [409, 'refused', 'EMODE']);
    assert.equal(exists(w, 'a/b'), false, 'the leaf folder was not created under it');
  });

  test('(\u2212) an unsafe folder of a later file stops the whole apply in the prepare step: an earlier file is not written either', async () => {
    const w = world3();
    put(w, 'ok.md', 'old\n');
    fs.chmodSync(path.join(w.dir, 'a'), 0o777);
    const p = await plan(w, [entry(w, 'ok.md', 'new\n'), { path: 'a/b/f.md', current: null, next: 'x\n' }]);
    const r = await applySave(w.project, p, {}, w.ctx);
    assert.deepEqual(shape(r), [409, 'refused', 'EMODE']);
    assert.equal('written' in r.body, false, 'nothing was written, so the body names nothing');
    assert.deepEqual([get(w, 'ok.md'), exists(w, 'a/b/f.md')], ['old\n', false]);
  });

  test('(\u2212) an intermediate folder that turns world-writable after the prepare step is caught again at the write step: nothing is written below it', async () => {
    const w = world3();
    const p = await plan(w, [{ path: 'a/b/f.md', current: null, next: 'x\n' }, { path: 'g.md', current: null, next: 'y\n' }]);
    const r = await applySave(w.project, p, {
      guard: async (f) => { if (f.path === 'g.md') fs.chmodSync(path.join(w.dir, 'a'), 0o777); }, // runs after a/b/f.md was prepared
    }, w.ctx);
    assert.deepEqual(shape(r), [409, 'refused', 'EMODE']);
    assert.deepEqual([exists(w, 'a/b/f.md'), exists(w, 'g.md')], [false, false]);
    assert.equal('written' in r.body, false);
  });

  test('(\u2212) a group-writable intermediate folder on macOS is EMODE', async () => {
    const w = world3();
    fs.chmodSync(path.join(w.dir, 'a'), 0o775);
    const ctx = { ...w.ctx, platform: 'darwin' };
    assert.deepEqual(shape(await go(w, chain(w), {}, ctx)), [409, 'refused', 'EMODE']);
    assert.equal(exists(w, 'a/b/f.md'), false);
  });

  test('(\u2212) a group-writable folder on Linux is EMODE when its group is not the injected primary group', async () => {
    const w = world3();
    fs.chmodSync(path.join(w.dir, 'a'), 0o775);
    const other = fs.lstatSync(path.join(w.dir, 'a')).gid + 1;
    assert.deepEqual(shape(await go(w, chain(w), {}, { ...w.ctx, platform: 'linux', gid: other })), [409, 'refused', 'EMODE']);
  });

  test('(+) a group-writable folder on Linux with the injected primary gid is accepted, at the root, in the middle and at the leaf', async () => {
    for (const where of ['', 'a', 'a/b']) {
      const w = world3();
      fs.chmodSync(path.join(w.dir, where), 0o775);
      const ctx = { ...w.ctx, platform: 'linux', gid: fs.lstatSync(path.join(w.dir, where)).gid };
      const r = await go(w, chain(w), {}, ctx);
      assert.equal(r.status, 200, where || 'root');
      assert.equal(get(w, 'a/b/f.md'), 'x\n');
    }
  });

  test('(+) a group-writable folder below a missing one is not an issue: only existing folders can be unsafe', async () => {
    const w = world3(false);
    const r = await go(w, chain(w), {}, { ...w.ctx, platform: 'darwin' });
    assert.equal(r.status, 200);
  });

  test('(\u2212) a folder swapped for a symlink after the prepare step is caught at the write step (ESYMLINK); nothing lands outside', async () => {
    const w = world();
    fs.mkdirSync(path.join(w.dir, 'a'));
    fs.mkdirSync(path.join(w.base, 'out'));
    const p = await plan(w, [{ path: 'a/f.md', current: null, next: 'x\n' }, { path: 'g.md', current: null, next: 'y\n' }]);
    let swapped = false;
    const r = await applySave(w.project, p, {
      guard: async (f) => { // the guard runs in the prepare step, before the folder chain of the write step
        if (!swapped && f.path === 'g.md') { swapped = true; fs.rmSync(path.join(w.dir, 'a'), { recursive: true }); fs.symlinkSync(path.join(w.base, 'out'), path.join(w.dir, 'a')); }
      },
    }, w.ctx);
    assert.deepEqual(shape(r), [409, 'refused', 'ESYMLINK']);
    assert.deepEqual(fs.readdirSync(path.join(w.base, 'out')), [], 'nothing landed outside the project');
  });
});

// ------------------------------------------------------------------------------------------------- withProjectLock

describe('withProjectLock', () => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

  test('(+) two applies of one key started together run one after the other; the second re-plans and sees the first\'s write', async () => {
    const w = world();
    put(w, 'a.md', '');
    const log = [];
    const hashes = [];
    const save = (label) => withProjectLock(w.project.key, async () => {
      log.push(`${label}:start`);
      const p = await plan(w, [entry(w, 'a.md', `${cur(w, 'a.md')}${label}`)]);
      hashes.push(p.hash);
      await sleep(30); // a window in which an unlocked second caller would plan against the same file
      const r = await applySave(w.project, p, {}, w.ctx);
      log.push(`${label}:end:${r.status}`);
      return r;
    });
    const [r1, r2] = await Promise.all([save('1'), save('2')]);
    assert.deepEqual(log, ['1:start', '1:end:200', '2:start', '2:end:200']);
    assert.deepEqual([r1.status, r2.status], [200, 200]);
    assert.equal(get(w, 'a.md'), '12');
    assert.notEqual(hashes[0], hashes[1], 'the second plan saw the first write, so its hash differs');
  });

  test('(+) two keys run in parallel', async () => {
    const log = [];
    const run = (key, label) => withProjectLock(key, async () => { log.push(`${label}:start`); await sleep(30); log.push(`${label}:end`); });
    await Promise.all([run('aaaaaaaaaaaaaaaa', 'a'), run('bbbbbbbbbbbbbbbb', 'b')]);
    assert.deepEqual(log, ['a:start', 'b:start', 'a:end', 'b:end']);
  });

  test('(+) three callers of one key run in the order they asked, and the value of each fn is returned', async () => {
    const log = [];
    const run = (label, ms) => withProjectLock('cccccccccccccccc', async () => { await sleep(ms); log.push(label); return label.toUpperCase(); });
    assert.deepEqual(await Promise.all([run('a', 25), run('b', 1), run('c', 10)]), ['A', 'B', 'C']);
    assert.deepEqual(log, ['a', 'b', 'c']);
  });

  test('(\u2212) a failing fn rejects its own caller, releases the lock for the next one, and does not poison the key', async () => {
    const key = 'dddddddddddddddd';
    const log = [];
    const first = withProjectLock(key, async () => { await sleep(10); log.push('first'); throw new Error('boom'); });
    const second = withProjectLock(key, async () => { log.push('second'); return 'ok'; });
    await assert.rejects(first, /boom/);
    assert.equal(await second, 'ok');
    assert.deepEqual(log, ['first', 'second']);
    assert.equal(await withProjectLock(key, async () => 'later'), 'later');
  });

  test('(+) a synchronous throw inside fn is a rejection, not a throw out of withProjectLock', async () => {
    await assert.rejects(withProjectLock('eeeeeeeeeeeeeeee', () => { throw new Error('sync'); }), /sync/);
    assert.equal(await withProjectLock('eeeeeeeeeeeeeeee', () => 7), 7);
  });
});

// ------------------------------------------------------------------------------------------------ page side (save-view.js)

describe('public/save-view.js', () => {
  let restore;
  before(() => { restore = installDom(); });
  after(() => restore());
  const cls = (el, c) => el.all(withClass(c));

  test('(+) diffEl: one row per diff line with old and new numbers and a mark; the file header lines are not rows', () => {
    const pre = diffEl(unifiedDiff('a\nb\nc\n', 'a\nB\nc\nd\n', 'x.md'));
    assert.equal(pre.attrs['aria-label'], 'Changes');
    assert.equal(pre.attrs.tabindex, '0');
    assert.deepEqual(cls(pre, 'dl').map((r) => r.className.split(' ')[1]), ['d-hunk', 'd-ctx', 'd-del', 'd-add', 'd-ctx', 'd-add']);
    const cells = (r) => cls(r, 'dn').map((n) => n.textContent).concat(cls(r, 'dm').map((n) => n.textContent));
    const rows = cls(pre, 'dl');
    assert.deepEqual(cells(rows[1]), ['1', '1', '']);
    assert.deepEqual(cells(rows[2]), ['2', '', '\u2212']);
    assert.deepEqual(cells(rows[3]), ['', '2', '+']);
    assert.deepEqual(cells(rows[5]), ['', '4', '+']);
    assert.equal(rows[2].textContent.endsWith('b'), true);
    assert.equal(pre.textContent.includes('--- a/x.md'), false);
  });

  test('(+) diffEl: an empty diff has no rows; a "\\ No newline" marker is a hunk-style row', () => {
    assert.equal(cls(diffEl(''), 'dl').length, 0);
    const pre = diffEl('@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+b\n');
    assert.deepEqual(cls(pre, 'dl').map((r) => r.className.split(' ')[1]), ['d-hunk', 'd-del', 'd-hunk', 'd-add']);
  });

  test('(\u2212) diffEl: past 1500 lines the rest is one note, and a line that looks like markup stays text', () => {
    const pre = diffEl(`@@ -0,0 +1,1600 @@\n${'+x\n'.repeat(1600)}`);
    assert.equal(cls(pre, 'dl').length, 1501);
    assert.equal(cls(pre, 'd-note')[0].textContent, '\u2026 102 more lines are not shown.');
    const html = '<img src=x onerror=alert(1)>';
    const one = diffEl(`@@ -0,0 +1 @@\n+${html}\n`);
    assert.equal(one.all((n) => n.tag === 'img').length, 0);
    assert.equal(cls(one, 'd-add')[0].textContent.endsWith(html), true);
  });

  test('(+) saveErrorText: a constant sentence for each code the save flow answers with', () => {
    const say = (error, code) => saveErrorText({ status: 409, body: { error, code, message: 'server words' } });
    assert.equal(say('conflict', 'EHASH'), 'The file changed on disk. Nothing was written.');
    assert.equal(say('conflict', 'EEXIST'), 'A file with that name exists.');
    assert.equal(say('refused', 'EEXIST'), 'Too many saves in the same second. Try again.');
    assert.equal(say('conflict', undefined), 'Files changed while saving. Nothing more was written.');
    assert.equal(say('conflict', 'ENOENT'), 'The file is gone from disk.');
    assert.equal(say('refused', 'ESYMLINK'), 'A folder or file is a symbolic link; nika never follows links.');
    assert.equal(say('refused', 'ENOTREG'), 'Not a regular file.');
    assert.equal(say('refused', 'EOWNER'), 'Owned by another user.');
    assert.equal(say('refused', 'ENLINK'), 'The file has more than one hard link.');
    assert.equal(say('refused', 'EMODE'), 'The folder can be changed by other users (group or world write).');
    assert.equal(say('invalid', 'EFBIG'), "Larger than nika's limit.");
    assert.equal(say('refused', 'EFBIG'), "Larger than nika's limit.");
    assert.equal(say('refused', 'ENOTDIR'), 'A part of the path is not a folder.');
    assert.equal(say('invalid', 'ETEXT'), 'Holds characters nika does not save.');
    assert.equal(say('refused', 'ECONTROL'), 'Holds characters nika does not save.');
    assert.equal(say('refused', 'EENCODING'), 'Not valid UTF-8 text.');
    assert.equal(say('refused', 'EEOL'), 'Mixed line endings.');
  });

  test('(\u2212) saveErrorText: any other answer falls back to the server\'s short message, then its error, then the status', () => {
    assert.equal(saveErrorText({ status: 400, body: { error: 'invalid', code: 'EBASE', message: 'base is wrong' } }), 'base is wrong');
    assert.equal(saveErrorText({ status: 404, body: { error: 'not_found' } }), 'not_found');
    assert.equal(saveErrorText({ status: 500, body: {} }), 'The server answered 500.');
    assert.equal(saveErrorText({ status: 409, body: { error: 'foreign', message: 'not by nika' } }), 'not by nika');
    assert.equal(saveErrorText(undefined), 'The server answered nothing.');
    assert.equal(saveErrorText(null), 'The server answered nothing.');
  });

  test('(\u2212) saveErrorText: a code that is a property of Object.prototype is not a sentence', () => {
    for (const code of ['constructor', 'toString', '__proto__', 'hasOwnProperty']) {
      assert.equal(saveErrorText({ status: 400, body: { error: 'invalid', code, message: 'plain' } }), 'plain', code);
    }
  });
});

describe('the new source files', () => {
  test('(+) src/project-save.js and public/save-view.js are ASCII only (every special character is an escape)', () => {
    for (const rel of ['../src/project-save.js', '../public/save-view.js']) {
      assert.match(fs.readFileSync(new URL(rel, import.meta.url), 'utf8'), /^[\x00-\x7f]*$/, `${rel} holds a non-ASCII character`);
    }
  });
});
