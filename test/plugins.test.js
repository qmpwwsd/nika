import { test, describe, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { listPlugins, listPluginDirs } from '../src/collect/plugins.js';
import * as collect from '../src/collect/plugins.js';

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'nika-plugins-'));
after(() => fs.rmSync(root, { recursive: true, force: true }));

let n = 0;
/** A fresh fake config dir whose plugins/installed_plugins.json holds `content` (string or object). */
function claudeDirWith(content) {
  const dir = path.join(root, `c${n += 1}`);
  if (content !== undefined) {
    fs.mkdirSync(path.join(dir, 'plugins'), { recursive: true });
    fs.writeFileSync(path.join(dir, 'plugins', 'installed_plugins.json'), typeof content === 'string' ? content : JSON.stringify(content));
  }
  return dir;
}

describe('listPlugins', () => {
  test('(+) returns the sorted keys of `plugins`, values are ignored', async () => {
    const dir = claudeDirWith({
      version: 2,
      plugins: {
        'zeta@market-one': [{ scope: 'user', installPath: 'SECRET-PATH', version: '1.0.0' }],
        'alpha@market-one': [],
        'mid.dot_x@other-market': { anything: 'SECRET-VALUE' },
      },
    });
    assert.deepEqual(await listPlugins(dir), ['alpha@market-one', 'mid.dot_x@other-market', 'zeta@market-one']);
  });

  test('(+) an empty `plugins` object gives []', async () => {
    assert.deepEqual(await listPlugins(claudeDirWith({ version: 2, plugins: {} })), []);
  });

  test('(+) caps the list at 200 names after sorting', async () => {
    const plugins = {};
    for (let i = 0; i < 250; i += 1) plugins[`p${String(i).padStart(3, '0')}@m`] = [];
    const names = await listPlugins(claudeDirWith({ plugins }));
    assert.equal(names.length, 200);
    assert.equal(names[0], 'p000@m');
    assert.equal(names[199], 'p199@m');
  });

  test('(−) names that do not match PLUGIN_NAME are dropped', async () => {
    const bad = ['noat', '@m', 'p@', 'a b@m', 'p@m/x', '../x@m', 'p@m;rm', '-', 'a@b@c', `${'x'.repeat(101)}@m`, 'p\n@m', ''];
    const plugins = { 'good@m': [] };
    for (const k of bad) plugins[k] = [];
    assert.deepEqual(await listPlugins(claudeDirWith({ plugins })), ['good@m']);
  });

  test('(−) a __proto__ key is just another name that fails PLUGIN_NAME', async () => {
    const dir = claudeDirWith('{"plugins":{"__proto__":{"polluted":true},"ok@m":[]}}');
    assert.deepEqual(await listPlugins(dir), ['ok@m']);
    assert.equal({}.polluted, undefined);
  });

  test('(−) missing file, missing plugins dir and missing config dir give []', async () => {
    assert.deepEqual(await listPlugins(claudeDirWith(undefined)), []);
    const noFile = claudeDirWith({});
    fs.rmSync(path.join(noFile, 'plugins', 'installed_plugins.json'));
    assert.deepEqual(await listPlugins(noFile), []);
    assert.deepEqual(await listPlugins(path.join(root, 'does-not-exist')), []);
  });

  test('(−) invalid JSON, wrong shapes and non-object `plugins` give []', async () => {
    for (const content of ['{not json', '', 'null', '[]', '"text"', '42', '{}', '{"plugins":null}', '{"plugins":[]}', '{"plugins":["a@m"]}', '{"plugins":"a@m"}']) {
      assert.deepEqual(await listPlugins(claudeDirWith(content)), [], content);
    }
  });

  test('(−) a file over 1 MB is not read', async () => {
    const pad = ' '.repeat(1024 * 1024);
    assert.deepEqual(await listPlugins(claudeDirWith(`{"plugins":{"ok@m":[]}}${pad}`)), []);
  });

  test('(−) a symlinked installed_plugins.json is refused (fsafe)', async () => {
    const dir = claudeDirWith({ plugins: {} });
    const target = path.join(root, 'elsewhere.json');
    fs.writeFileSync(target, JSON.stringify({ plugins: { 'sneaky@m': [] } }));
    fs.rmSync(path.join(dir, 'plugins', 'installed_plugins.json'));
    fs.symlinkSync(target, path.join(dir, 'plugins', 'installed_plugins.json'));
    assert.deepEqual(await listPlugins(dir), []);
  });

  test('(−) a hard-linked installed_plugins.json is refused (fsafe)', async () => {
    const dir = claudeDirWith({ plugins: { 'ok@m': [] } });
    fs.linkSync(path.join(dir, 'plugins', 'installed_plugins.json'), path.join(root, 'second-name.json'));
    assert.deepEqual(await listPlugins(dir), []);
  });

  test('(−) a directory in place of the file is refused', async () => {
    const dir = path.join(root, 'cdir');
    fs.mkdirSync(path.join(dir, 'plugins', 'installed_plugins.json'), { recursive: true });
    assert.deepEqual(await listPlugins(dir), []);
  });
});

describe('listPluginDirs', () => {
  /** A config dir with a plugins cache; `dirs` are created below plugins/cache, `records` become installed_plugins.json. */
  function withCache(records, dirs = []) {
    const dir = claudeDirWith({ version: 2, plugins: records(path.join(root, `c${n + 1}`, 'plugins', 'cache')) });
    for (const d of dirs) fs.mkdirSync(path.join(dir, 'plugins', 'cache', d), { recursive: true });
    return dir;
  }
  const real = (...p) => fs.realpathSync(path.join(...p));

  test('(+) reads names and installPath, sorted by key; other record fields are never returned', async () => {
    const dir = withCache((cache) => ({
      'zeta@market-one': [{ scope: 'user', installPath: path.join(cache, 'market-one', 'zeta', '1.0.0'), version: 'SECRET-VERSION', gitCommitSha: 'SECRET-SHA' }],
      'alpha@market-one': [{ installPath: path.join(cache, 'market-one', 'alpha', '2.0.0') }],
    }), [path.join('market-one', 'zeta', '1.0.0'), path.join('market-one', 'alpha', '2.0.0')]);
    const got = await listPluginDirs(dir);
    assert.deepEqual(got, [
      { name: 'alpha@market-one', installPath: real(dir, 'plugins', 'cache', 'market-one', 'alpha', '2.0.0') },
      { name: 'zeta@market-one', installPath: real(dir, 'plugins', 'cache', 'market-one', 'zeta', '1.0.0') },
    ]);
    assert.ok(!JSON.stringify(got).includes('SECRET'));
  });

  test('(+) takes the first record whose installPath resolves inside the cache; one entry per key', async () => {
    const dir = withCache((cache) => ({
      'p@m': [{ installPath: 7 }, { installPath: path.join(cache, '..', '..', 'outside') }, null, 'text', { installPath: path.join(cache, 'm', 'p', 'v2') }, { installPath: path.join(cache, 'm', 'p', 'v3') }],
    }), [path.join('m', 'p', 'v2'), path.join('m', 'p', 'v3')]);
    fs.mkdirSync(path.join(dir, 'outside'));
    assert.deepEqual(await listPluginDirs(dir), [{ name: 'p@m', installPath: real(dir, 'plugins', 'cache', 'm', 'p', 'v2') }]);
  });

  test('(−) a path outside plugins/cache, the cache root, a sibling prefix, a relative path and a missing dir are dropped', async () => {
    const dir = withCache((cache) => ({
      'out@m': [{ installPath: path.join(cache, '..', '..', 'outside') }],
      'root@m': [{ installPath: cache }],
      'prefix@m': [{ installPath: `${cache}-evil` }],
      'rel@m': [{ installPath: 'plugins/cache/m/rel' }],
      'gone@m': [{ installPath: path.join(cache, 'm', 'gone') }],
      'ok@m': [{ installPath: path.join(cache, 'm', 'ok') }],
    }), [path.join('m', 'rel'), path.join('m', 'ok')]);
    fs.mkdirSync(path.join(dir, 'outside'));
    fs.mkdirSync(path.join(dir, 'plugins', 'cache-evil'));
    assert.deepEqual((await listPluginDirs(dir)).map((e) => e.name), ['ok@m']);
  });

  test('(−) a symlink inside the cache that points outside it is dropped', async () => {
    const dir = withCache((cache) => ({ 'link@m': [{ installPath: path.join(cache, 'm', 'link') }] }), ['m']);
    fs.mkdirSync(path.join(dir, 'outside'));
    fs.symlinkSync(path.join(dir, 'outside'), path.join(dir, 'plugins', 'cache', 'm', 'link'));
    assert.deepEqual(await listPluginDirs(dir), []);
  });

  test('(−) names that fail PLUGIN_NAME, non-array records and a missing cache dir give no entries', async () => {
    const dir = withCache((cache) => ({
      'bad name@m': [{ installPath: path.join(cache, 'm', 'a') }],
      'obj@m': { installPath: path.join(cache, 'm', 'b') },
      'str@m': 'text',
      'good@m': [{ installPath: path.join(cache, 'm', 'c') }],
    }), [path.join('m', 'a'), path.join('m', 'b'), path.join('m', 'c')]);
    assert.deepEqual((await listPluginDirs(dir)).map((e) => e.name), ['good@m']);
    fs.rmSync(path.join(dir, 'plugins', 'cache'), { recursive: true });
    assert.deepEqual(await listPluginDirs(dir), []);
  });

  test('(−) caps the list at 200 entries', async () => {
    const records = (cache) => Object.fromEntries(Array.from({ length: 250 }, (_, i) => [`p${String(i).padStart(3, '0')}@m`, [{ installPath: path.join(cache, 'm') }]]));
    const got = await listPluginDirs(withCache(records, ['m']));
    assert.equal(got.length, 200);
    assert.equal(got[199].name, 'p199@m');
  });

  test('(−) invalid JSON, wrong shapes, a missing file and a symlinked file give []', async () => {
    for (const content of ['{not json', '', 'null', '[]', '{}', '{"plugins":null}', '{"plugins":[]}']) {
      assert.deepEqual(await listPluginDirs(claudeDirWith(content)), [], content);
    }
    assert.deepEqual(await listPluginDirs(claudeDirWith(undefined)), []);
    const dir = claudeDirWith({ plugins: {} });
    const target = path.join(root, 'elsewhere-dirs.json');
    fs.writeFileSync(target, JSON.stringify({ plugins: { 'sneaky@m': [{ installPath: dir }] } }));
    fs.rmSync(path.join(dir, 'plugins', 'installed_plugins.json'));
    fs.symlinkSync(target, path.join(dir, 'plugins', 'installed_plugins.json'));
    assert.deepEqual(await listPluginDirs(dir), []);
  });
});

// 0.6.0 (PS, P2a): listInstalled reads only each record's scope, version and projectPath. The path is compared with the project
// folder (as given, then by realpath) and never returned. Read through the module namespace so each test fails by name first.
describe('listInstalled (0.6.0, PS, P2a)', () => {
  const ROW_KEYS = ['id', 'version', 'user', 'here', 'other'];
  const folder = (...parts) => { const d = path.join(root, ...parts); fs.mkdirSync(d, { recursive: true }); return fs.realpathSync(d); };

  test('(+) user, project and local scopes, the version, here = local over project, other = a record for another folder; sortIds order', async () => {
    const proj = folder('li1', 'repo');
    const other = folder('li1', 'other');
    const dir = claudeDirWith({ version: 2, plugins: {
      'zeta@demo-market': [{ scope: 'user', version: '1.2.0', installPath: '/nowhere' }],
      'alpha@demo-market': [{ scope: 'project', projectPath: proj, version: '0.1.0' }, { scope: 'local', projectPath: proj, version: '0.2.0' }],
      'Beta@demo-market': [{ scope: 'project', projectPath: proj, version: '3.0.0' }],
      'gamma@demo-market': [{ scope: 'local', projectPath: other, version: '1.0.0' }],
      'delta@demo-market': [{ scope: 'project', projectPath: other, version: '2.1.0' }, { scope: 'user', version: '2.0.0' }],
    } });
    assert.deepEqual(await collect.listInstalled(dir, proj), [
      { id: 'alpha@demo-market', version: '0.2.0', user: false, here: 'local', other: false },
      { id: 'Beta@demo-market', version: '3.0.0', user: false, here: 'project', other: false },
      { id: 'delta@demo-market', version: '2.0.0', user: true, here: null, other: true },
      { id: 'gamma@demo-market', version: '1.0.0', user: false, here: null, other: true },
      { id: 'zeta@demo-market', version: '1.2.0', user: true, here: null, other: false },
    ]);
    assert.deepEqual(await collect.listInstalled(dir), [
      { id: 'alpha@demo-market', version: '0.1.0', user: false, here: null, other: true },
      { id: 'Beta@demo-market', version: '3.0.0', user: false, here: null, other: true },
      { id: 'delta@demo-market', version: '2.0.0', user: true, here: null, other: true },
      { id: 'gamma@demo-market', version: '1.0.0', user: false, here: null, other: true },
      { id: 'zeta@demo-market', version: '1.2.0', user: true, here: null, other: false },
    ], 'with no project every project or local record is for another folder');
  });

  test('(+) projectPath matches the project by realpath: a symlink, a path with `..` and a project given through a symlink all count as here', async () => {
    const proj = folder('li2', 'repo');
    folder('li2', 'repo', 'sub');
    const link = path.join(root, 'li2', 'link');
    fs.symlinkSync(proj, link);
    const dir = claudeDirWith({ version: 2, plugins: {
      'a@demo-market': [{ scope: 'local', projectPath: link }],
      'b@demo-market': [{ scope: 'project', projectPath: path.join(proj, 'sub') + '/..' }],
      'c@demo-market': [{ scope: 'project', projectPath: 'repo' }],
      'd@demo-market': [{ scope: 'local', projectPath: path.join(root, 'li2', 'missing') }],
    } });
    const viaLink = path.join(root, 'li2', 'link2');
    fs.symlinkSync(proj, viaLink);
    for (const given of [proj, viaLink]) {
      assert.deepEqual((await collect.listInstalled(dir, given)).map((r) => [r.id, r.here, r.other]), [
        ['a@demo-market', 'local', false], ['b@demo-market', 'project', false], ['c@demo-market', null, true], ['d@demo-market', null, true],
      ], given === proj ? 'project as stored' : 'project through a symlink');
    }
  });

  test('(\u2212) a record with a bad scope or a non-string path is skipped; an id with no usable record, a bad id and records after the 20th are left out', async () => {
    const proj = folder('li3', 'repo');
    const late = Array.from({ length: 20 }, () => ({ scope: 'global' }));
    const text = JSON.stringify({ version: 2, plugins: {
      'a@demo-market': [{ scope: 'global', version: '9' }, { scope: 'USER' }, { scope: 'project', projectPath: 5 }, { scope: 'local' }, { scope: 'local', projectPath: null },
        { scope: 'project', projectPath: [proj] }, null, 'user', [], { scope: 'user', version: 7 }],
      'b@demo-market': [{ scope: 'global', projectPath: proj }],
      'c@demo-market': { scope: 'user' },
      'd@demo-market': [...late, { scope: 'local', projectPath: proj }],
      'e@demo-market': [{ scope: 'user', version: `${'x'.repeat(60)}\u001b[31m` }],
      'bad name@demo-market': [{ scope: 'user' }],
      'XPROTO': [{ scope: 'user' }],
    } }).replace('"XPROTO"', '"__proto__"');
    const list = await collect.listInstalled(claudeDirWith(text), proj);
    assert.deepEqual(list, [
      { id: 'a@demo-market', version: null, user: true, here: null, other: false },
      { id: 'e@demo-market', version: 'x'.repeat(40), user: true, here: null, other: false },
    ]);
    assert.equal(Object.getPrototypeOf(list[0]), Object.prototype);
  });

  test('(\u2212) projectPath and installPath never appear in the answer: each row has exactly id, version, user, here and other', async () => {
    const proj = folder('li4', 'PROJECT-PATH-MARKER');
    const elsewhere = folder('li4', 'OTHER-PATH-MARKER');
    const dir = claudeDirWith({ version: 2, plugins: {
      'a@demo-market': [{ scope: 'local', projectPath: proj, installPath: '/INSTALL-PATH-MARKER', gitCommitSha: 'SHA-MARKER' }],
      'b@demo-market': [{ scope: 'project', projectPath: elsewhere }],
    } });
    for (const list of [await collect.listInstalled(dir, proj), await collect.listInstalled(dir)]) {
      const text = JSON.stringify(list);
      for (const marker of ['PROJECT-PATH-MARKER', 'OTHER-PATH-MARKER', 'INSTALL-PATH-MARKER', 'SHA-MARKER', 'projectPath', 'installPath', root]) assert.ok(!text.includes(marker), marker);
      assert.equal(list.length, 2);
      for (const row of list) assert.deepEqual(Object.keys(row), ROW_KEYS);
    }
  });

  test('(\u2212) missing file, invalid JSON, a symlinked file and a non-object plugins give []; at most 200 rows, the first 200 in sortIds order', async () => {
    assert.deepEqual(await collect.listInstalled(claudeDirWith()), []);
    assert.deepEqual(await collect.listInstalled(claudeDirWith('{nope')), []);
    assert.deepEqual(await collect.listInstalled(claudeDirWith({ plugins: [] })), []);
    const real = claudeDirWith({ version: 2, plugins: { 'a@demo-market': [{ scope: 'user' }] } });
    const linked = claudeDirWith();
    fs.mkdirSync(path.join(linked, 'plugins'), { recursive: true });
    fs.symlinkSync(path.join(real, 'plugins', 'installed_plugins.json'), path.join(linked, 'plugins', 'installed_plugins.json'));
    assert.deepEqual(await collect.listInstalled(linked), []);
    const plugins = {};
    for (let i = 0; i < 205; i++) plugins[`${i % 2 ? 'P' : 'p'}${String(i).padStart(3, '0')}@demo-market`] = [{ scope: 'user' }];
    const list = await collect.listInstalled(claudeDirWith({ version: 2, plugins }));
    assert.equal(list.length, 200);
    assert.deepEqual([list[0].id, list[1].id, list[199].id], ['p000@demo-market', 'P001@demo-market', 'P199@demo-market']);
  });
});
