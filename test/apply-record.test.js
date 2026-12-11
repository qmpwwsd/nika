// 0.6.0 (PS, P2AU): nika's own per-project Apply record (`<projectStateDir>/apply-record.json`): what a rules apply wrote into
// enabledPlugins and skillOverrides, so a later apply can remove an entry nika wrote. Temp dirs and synthetic data only.
import { test, describe, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { readRecord, writeRecord, RECORD_FILE, RECORD_MAX, RECORD_UNREADABLE } from '../src/apply-record.js';
import { projectStateDir } from '../src/paths.js';

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'nika-record-')));
after(() => fs.rmSync(root, { recursive: true, force: true }));
const KEY = '0123456789abcdef';
const A = 'alpha@demo-market';
const B = 'beta@demo-market';
const mode = (p) => fs.lstatSync(p).mode & 0o777;

let counter = 0;
/** A fresh fake state folder (XDG_STATE_HOME), never the real one. */
function fresh() {
  const env = { XDG_STATE_HOME: path.join(root, `s${counter++}`) };
  const dir = projectStateDir(KEY, env);
  return { env, dir, file: path.join(dir, RECORD_FILE) };
}
/** Puts `text` (or bytes) where the record lives, as a regular file. */
function plant(s, text) {
  fs.mkdirSync(s.dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(s.file, text);
}
const NONE = { record: null, warning: null };
const BAD = { record: null, warning: RECORD_UNREADABLE };
const doc = (over = {}) => JSON.stringify({ v: 1, plugins: { [A]: true }, skills: { tidy: 'off' }, ...over });

describe('the apply record (0.6.0, PS, P2AU)', () => {
  test('(+) write then read: the same entries, 0600 in a 0700 folder below the project\'s state folder, nothing else written', async () => {
    const s = fresh();
    const want = { plugins: { [A]: true, [B]: false }, skills: { tidy: 'off', lint: 'name-only', 'x.y_z-1': 'user-invocable-only', on1: 'on' } };
    await writeRecord(KEY, s.env, want);
    assert.equal(s.file, path.join(s.env.XDG_STATE_HOME, 'nika', 'projects', KEY, 'apply-record.json'));
    assert.deepEqual(JSON.parse(fs.readFileSync(s.file, 'utf8')), { v: 1, ...want });
    assert.deepEqual([mode(s.file), mode(s.dir)], [0o600, 0o700]);
    assert.deepEqual(fs.readdirSync(s.dir), [RECORD_FILE], 'no temp file is left');
    assert.deepEqual(await readRecord(KEY, s.env), { record: want, warning: null });
    await writeRecord(KEY, s.env, { plugins: {}, skills: {} });
    assert.deepEqual(await readRecord(KEY, s.env), { record: { plugins: {}, skills: {} }, warning: null }, 'an empty want is a record too: it replaces the old one');
  });

  test('(+) no record is no warning; a record of exactly 64 KB is read', async () => {
    const s = fresh();
    assert.deepEqual(await readRecord(KEY, s.env), NONE);
    const text = doc();
    plant(s, text + ' '.repeat(RECORD_MAX - Buffer.byteLength(text)));
    assert.equal(fs.statSync(s.file).size, 64 * 1024);
    assert.deepEqual(await readRecord(KEY, s.env), { record: { plugins: { [A]: true }, skills: { tidy: 'off' } }, warning: null });
  });

  test('(\u2212) every shape that is not exactly { v: 1, plugins, skills } with checked keys and values is ignored as a whole, with the one warning', async () => {
    const bad = {
      'not JSON': '{"v":1,',
      'an array': '[]',
      null: 'null',
      'a number': '1',
      'a string': '"x"',
      'v 2': doc({ v: 2 }),
      'v "1"': doc({ v: '1' }),
      'no v': JSON.stringify({ plugins: {}, skills: {} }),
      'no plugins': JSON.stringify({ v: 1, skills: {} }),
      'no skills': JSON.stringify({ v: 1, plugins: {} }),
      'another top key': doc({ extra: 1 }),
      'plugins an array': doc({ plugins: [] }),
      'plugins null': doc({ plugins: null }),
      'skills a string': doc({ skills: 'off' }),
      'a plugin id that fails PLUGIN_NAME': doc({ plugins: { 'no-market': true } }),
      'a plugin value "on"': doc({ plugins: { [A]: 'on' } }),
      'a plugin value 1': doc({ plugins: { [A]: 1 } }),
      'a plugin value null': doc({ plugins: { [A]: null } }),
      'a skill name that fails SKILL_NAME': doc({ skills: { 'bad name': 'off' } }),
      'a skill name with a dot first': doc({ skills: { '.hidden': 'off' } }),
      'a skill value outside the four': doc({ skills: { tidy: 'hidden' } }),
      'a skill value true': doc({ skills: { tidy: true } }),
      'a skill named constructor': doc({ skills: { constructor: 'off' } }),
      'a skill named prototype': doc({ skills: { prototype: 'on' } }),
      'a __proto__ skill': '{"v":1,"plugins":{},"skills":{"__proto__":"off"}}',
      'a __proto__ plugin': '{"v":1,"plugins":{"__proto__":true},"skills":{}}',
      'a __proto__ top key': '{"v":1,"plugins":{},"skills":{},"__proto__":{}}',
      'a plugin named constructor': doc({ plugins: { constructor: true } }),
    };
    for (const [why, text] of Object.entries(bad)) {
      const s = fresh();
      plant(s, text);
      assert.deepEqual(await readRecord(KEY, s.env), BAD, why);
    }
    const s = fresh();
    plant(s, Buffer.from([0x7b, 0xff, 0x7d]));
    assert.deepEqual(await readRecord(KEY, s.env), BAD, 'not UTF-8');
  });

  test('(\u2212) a record over 64 KB, a symlink, a hard link, a folder or a FIFO is ignored with the warning; nothing behind a link is read', async () => {
    const big = fresh();
    const text = doc();
    plant(big, text + ' '.repeat(RECORD_MAX - Buffer.byteLength(text) + 1));
    assert.equal(fs.statSync(big.file).size, 64 * 1024 + 1);
    assert.deepEqual(await readRecord(KEY, big.env), BAD, '64 KB + 1');

    const link = fresh();
    const target = path.join(root, `elsewhere-${counter}.json`);
    fs.writeFileSync(target, doc());
    fs.mkdirSync(link.dir, { recursive: true });
    fs.symlinkSync(target, link.file);
    assert.deepEqual(await readRecord(KEY, link.env), BAD, 'a symlink');

    const hard = fresh();
    const other = path.join(root, `hard-${counter}.json`);
    fs.writeFileSync(other, doc());
    fs.mkdirSync(hard.dir, { recursive: true });
    fs.linkSync(other, hard.file);
    assert.deepEqual(await readRecord(KEY, hard.env), BAD, 'a hard link');

    const folder = fresh();
    fs.mkdirSync(folder.file, { recursive: true });
    assert.deepEqual(await readRecord(KEY, folder.env), BAD, 'a folder');

    const fifo = fresh();
    fs.mkdirSync(fifo.dir, { recursive: true });
    execFileSync('mkfifo', [fifo.file]);
    assert.deepEqual(await readRecord(KEY, fifo.env), BAD, 'a FIFO');
  });

  test('(\u2212) a write never follows a symlink, never writes a record over 64 KB and never records an entry that fails its check; the old record stays', async () => {
    const link = fresh();
    const target = path.join(root, `victim-${counter}.json`);
    fs.writeFileSync(target, 'keep');
    fs.mkdirSync(link.dir, { recursive: true, mode: 0o700 });
    fs.symlinkSync(target, link.file);
    await assert.rejects(writeRecord(KEY, link.env, { plugins: { [A]: true }, skills: {} }));
    assert.equal(fs.readFileSync(target, 'utf8'), 'keep');

    const s = fresh();
    await writeRecord(KEY, s.env, { plugins: {}, skills: { tidy: 'off' } });
    const before = fs.readFileSync(s.file, 'utf8');
    const many = Object.fromEntries(Array.from({ length: 3000 }, (_, i) => [`skill-${String(i).padStart(5, '0')}-${'x'.repeat(20)}`, 'off']));
    await assert.rejects(writeRecord(KEY, s.env, { plugins: {}, skills: many }), (e) => e.code === 'EFBIG');
    for (const want of [{ plugins: { 'no-market': true }, skills: {} }, { plugins: { [A]: 'on' }, skills: {} }, { plugins: {}, skills: { tidy: 'hidden' } }, { plugins: {}, skills: { constructor: 'off' } }, { plugins: {}, skills: [] }, null]) {
      await assert.rejects(writeRecord(KEY, s.env, want), JSON.stringify(want));
    }
    assert.equal(fs.readFileSync(s.file, 'utf8'), before);
    assert.deepEqual(fs.readdirSync(s.dir), [RECORD_FILE], 'no temp file is left');
  });
});
