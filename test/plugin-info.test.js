// src/plugin-info.js (0.6.0, PS, P2a): what nika shows of an installed plugin's plugin.json, its option schema and its components.
// Temp dirs and synthetic plugins only.
import { test, describe, after, mock } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';

let info = {};
try {
  info = await import('../src/plugin-info.js');
} catch (err) {
  if (err.code !== 'ERR_MODULE_NOT_FOUND') throw err; // before the module exists each test fails by its own name
}

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'nika-plugin-info-'));
after(() => fs.rmSync(root, { recursive: true, force: true }));

const ID = 'demo-tools@demo-market';
let n = 0;

function write(file, content) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
}

/**
 * A fresh fake Claude folder with `ID` installed for the user. `manifest` is the plugin.json content (an object, a string or a
 * Buffer; undefined: no .claude-plugin folder); `records(dir)` gives other install records. Returns { claudeDir, dir } (dir: the
 * plugin's folder in the cache).
 */
function machine(manifest, { records } = {}) {
  const claudeDir = path.join(root, `c${n += 1}`);
  const dir = path.join(claudeDir, 'plugins', 'cache', 'demo-market', 'demo-tools', '1.0.0');
  fs.mkdirSync(dir, { recursive: true });
  if (manifest !== undefined) {
    write(path.join(dir, '.claude-plugin', 'plugin.json'), typeof manifest === 'string' || Buffer.isBuffer(manifest) ? manifest : JSON.stringify(manifest));
  }
  write(path.join(claudeDir, 'plugins', 'installed_plugins.json'), JSON.stringify({ version: 2, plugins: { [ID]: records ? records(dir) : [{ scope: 'user', installPath: dir, version: '1.0.0' }] } }));
  return { claudeDir, dir };
}

const get = (m, ...name) => info.pluginInfo(m.claudeDir, name.length ? name[0] : ID); // an explicit undefined stays undefined
const refused = (code) => ({ status: 409, body: { error: 'refused', code, message: info.REFUSED[code] } });

describe('pluginInfo (0.6.0, PS, P2a)', () => {
  test('(+) the full summary: kept manifest fields, components counted from folders, non-sensitive options, installed scopes', async () => {
    const options = {
      api_url: { type: 'string', title: 'API URL', description: 'Where to send it', required: true, default: 'demo default', extra: 'dropped' },
      depth: { type: 'number', title: 'Depth', min: 1, max: 9, default: 3, required: 'yes' },
      fast: { type: 'boolean', default: false, multiple: true },
      out_dir: { type: 'directory', default: 7 },
      in_file: { type: 'file', options: [...Array.from({ length: 21 }, (_, i) => `o${i}`), 5, '\u001b[31mred'] },
      bad_type: { type: 'secret' },
      '9lead': { type: 'string' },
      'has-dash': { type: 'string' },
      not_object: 'string',
      inf: { type: 'number', min: null, max: 'x', default: Number.MAX_VALUE },
    };
    const m = machine({
      name: 'Demo Tools', version: '2.1.0', description: 'Tools for demos', author: { name: 'Demo Author', email: 'AUTHOR-EMAIL-MARKER' },
      homepage: 'HOMEPAGE-MARKER', repository: 'REPO-MARKER', license: 'LICENSE-MARKER', commands: './custom-commands',
      hooks: { PreToolUse: [{ command: 'HOOK-MARKER' }] }, lspServers: { x: { command: 'LSP-MARKER' } },
      userConfig: options,
    });
    for (const s of ['alpha', 'beta']) write(path.join(m.dir, 'skills', s, 'SKILL.md'), '---\ndescription: d\n---\n');
    fs.mkdirSync(path.join(m.dir, 'skills', 'empty'), { recursive: true });
    write(path.join(m.dir, 'skills', 'loose.md'), 'x');
    write(path.join(root, `elsewhere${n}`, 'linked', 'SKILL.md'), '---\ndescription: d\n---\n');
    fs.symlinkSync(path.join(root, `elsewhere${n}`, 'linked'), path.join(m.dir, 'skills', 'linked'));
    for (const f of ['a.md', 'b.md', 'c.txt']) write(path.join(m.dir, 'commands', f), 'x');
    fs.mkdirSync(path.join(m.dir, 'commands', 'dir.md'));
    fs.symlinkSync(path.join(m.dir, 'commands', 'a.md'), path.join(m.dir, 'commands', 'link.md'));
    write(path.join(m.dir, 'agents', 'helper.md'), 'x');
    write(path.join(m.dir, '.mcp.json'), '{"MCP-FILE-MARKER":1}');
    const r = await get(m);
    assert.equal(r.status, 200);
    assert.deepEqual(r.body, {
      id: ID,
      marketplace: 'demo-market',
      manifest: true,
      name: 'Demo Tools',
      version: '2.1.0',
      description: 'Tools for demos',
      author: 'Demo Author',
      components: { skills: 2, commands: 2, agents: 1, hooks: true, mcpServers: true, lspServers: true, customPaths: true },
      options: [
        { key: 'api_url', type: 'string', title: 'API URL', description: 'Where to send it', required: true, multiple: false, default: 'demo default' },
        { key: 'depth', type: 'number', title: 'Depth', description: null, required: false, multiple: false, default: 3, min: 1, max: 9 },
        { key: 'fast', type: 'boolean', title: null, description: null, required: false, multiple: true, default: false },
        { key: 'out_dir', type: 'directory', title: null, description: null, required: false, multiple: false, default: 7 },
        { key: 'in_file', type: 'file', title: null, description: null, required: false, multiple: false, options: Array.from({ length: 20 }, (_, i) => `o${i}`) },
        { key: 'inf', type: 'number', title: null, description: null, required: false, multiple: false, default: Number.MAX_VALUE },
      ],
      sensitiveCount: 0,
      installed: { user: true, here: null, other: false },
    });
    const text = JSON.stringify(r.body);
    for (const marker of ['MARKER', root, m.dir, 'cache', 'installPath', 'extra', 'bad_type', '9lead', 'has-dash', 'not_object']) assert.ok(!text.includes(marker), marker);
  });

  test('(+) components are counted with lstat only: no file other than installed_plugins.json and plugin.json is opened', async () => {
    const m = machine({ name: 'x', hooks: {}, userConfig: {} });
    write(path.join(m.dir, 'skills', 'one', 'SKILL.md'), '---\n---\n');
    write(path.join(m.dir, 'commands', 'c.md'), 'x');
    write(path.join(m.dir, 'agents', 'a.md'), 'x');
    write(path.join(m.dir, 'hooks', 'hooks.json'), '{}');
    write(path.join(m.dir, '.lsp.json'), '{}');
    const opened = [];
    const real = fsp.open;
    const spy = mock.method(fsp, 'open', function (file, ...rest) {
      opened.push(path.basename(String(file)));
      return real.call(this, file, ...rest);
    });
    try {
      const r = await get(m);
      assert.equal(r.status, 200);
      assert.deepEqual(r.body.components, { skills: 1, commands: 1, agents: 1, hooks: true, mcpServers: false, lspServers: true, customPaths: false });
    } finally {
      spy.mock.restore();
    }
    assert.deepEqual([...new Set(opened)].sort(), ['installed_plugins.json', 'plugin.json']);
  });

  test('(+) no .claude-plugin folder, or no plugin.json in it: manifest false, the name from the id, components still counted', async () => {
    const none = machine(undefined, {});
    write(path.join(none.dir, 'commands', 'c.md'), 'x');
    const empty = machine(undefined, {});
    fs.mkdirSync(path.join(empty.dir, '.claude-plugin'));
    for (const m of [none, empty]) {
      const r = await get(m);
      assert.equal(r.status, 200);
      assert.deepEqual({ ...r.body, components: undefined }, {
        id: ID, marketplace: 'demo-market', manifest: false, name: 'demo-tools', version: null, description: null, author: null,
        components: undefined, options: [], sensitiveCount: 0, installed: { user: true, here: null, other: false },
      });
    }
    assert.equal((await get(none)).body.components.commands, 1);
  });

  test('(\u2212) a .claude-plugin that is a symlink is 409 refused ESYMLINK; one that is a file is 409 refused ENOTDIR', async () => {
    const m = machine(undefined);
    write(path.join(root, `real${n}`, 'plugin.json'), '{"name":"from elsewhere"}');
    fs.symlinkSync(path.join(root, `real${n}`), path.join(m.dir, '.claude-plugin'));
    assert.deepEqual(await get(m), refused('ESYMLINK'));
    const f = machine(undefined);
    write(path.join(f.dir, '.claude-plugin'), '{}');
    assert.deepEqual(await get(f), refused('ENOTDIR'));
  });

  test('(\u2212) a plugin.json that is a symlink, a FIFO or has two links is refused with the fsafe code, and no path is in the answer', async () => {
    const link = machine(undefined);
    write(path.join(root, `target${n}`, 'p.json'), '{"name":"linked"}');
    fs.mkdirSync(path.join(link.dir, '.claude-plugin'));
    fs.symlinkSync(path.join(root, `target${n}`, 'p.json'), path.join(link.dir, '.claude-plugin', 'plugin.json'));
    const fifo = machine(undefined);
    fs.mkdirSync(path.join(fifo.dir, '.claude-plugin'));
    execFileSync('mkfifo', [path.join(fifo.dir, '.claude-plugin', 'plugin.json')]);
    const hard = machine({ name: 'two links' });
    fs.linkSync(path.join(hard.dir, '.claude-plugin', 'plugin.json'), path.join(hard.dir, 'second-name.json'));
    for (const [m, code] of [[link, 'ESYMLINK'], [fifo, 'ENOTREG'], [hard, 'ENLINK']]) {
      const r = await get(m);
      assert.deepEqual(r, refused(code), code);
      assert.ok(!JSON.stringify(r).includes(root), `${code}: no path`);
    }
  });

  test('(\u2212) a plugin.json over 64 KB is 409 refused EFBIG before a byte is read; exactly 64 KB is read', async () => {
    const big = machine(`{"name":"big"}${' '.repeat(65537 - 14)}`);
    assert.equal(fs.statSync(path.join(big.dir, '.claude-plugin', 'plugin.json')).size, 65537);
    const handles = [];
    const real = fsp.open;
    const spy = mock.method(fsp, 'open', async function (file, ...rest) {
      const h = await real.call(this, file, ...rest);
      if (path.basename(String(file)) === 'plugin.json') {
        mock.method(h, 'read');
        mock.method(h, 'readFile');
        handles.push(h);
      }
      return h;
    });
    try {
      assert.deepEqual(await get(big), refused('EFBIG'));
    } finally {
      spy.mock.restore();
    }
    assert.equal(handles.length, 1, 'plugin.json was opened once');
    assert.deepEqual([handles[0].read.mock.callCount(), handles[0].readFile.mock.callCount()], [0, 0], 'nothing was read');
    const edge = machine(`{"name":"edge"}${' '.repeat(65536 - 15)}`);
    assert.equal(fs.statSync(path.join(edge.dir, '.claude-plugin', 'plugin.json')).size, 65536);
    const r = await get(edge);
    assert.deepEqual([r.status, r.body.name], [200, 'edge']);
  });

  test('(\u2212) a plugin.json that is not JSON, not UTF-8 or not a plain object is 409 refused EMANIFEST', async () => {
    for (const bad of ['{nope', '[]', '[{"name":"x"}]', 'null', '"text"', '5', '', Buffer.from([0x7b, 0x22, 0x6e, 0x22, 0x3a, 0x22, 0xff, 0xfe, 0x22, 0x7d])]) {
      assert.deepEqual(await get(machine(bad)), refused('EMANIFEST'), String(bad));
    }
  });

  test('(\u2212) a bad name is 400 ENAME; a plugin not installed is 404 not-installed; an installPath outside the cache is 404 no-cache', async () => {
    const m = machine({ name: 'x' });
    for (const name of ['', 'no-marketplace', 'a@', '../x@y', '__proto__', 5, null, undefined, 'bad name@demo-market']) {
      const r = await get(m, name);
      assert.deepEqual([r.status, r.body.error, r.body.code], [400, 'invalid', 'ENAME'], String(name));
    }
    const r = await get(m, 'other@demo-market');
    assert.deepEqual([r.status, r.body.error], [404, 'not-installed']);
    const outside = path.join(root, `outside${n}`, 'demo-tools');
    write(path.join(outside, '.claude-plugin', 'plugin.json'), '{"name":"OUTSIDE-MARKER"}');
    const o = machine(undefined, { records: () => [{ scope: 'user', installPath: outside }] });
    const ro = await get(o);
    assert.deepEqual([ro.status, ro.body.error], [404, 'no-cache']);
    assert.ok(!JSON.stringify(ro).includes('OUTSIDE-MARKER') && !JSON.stringify(ro).includes(root));
    const projectOnly = machine({ name: 'x' }, { records: (dir) => [{ scope: 'project', projectPath: root, installPath: dir }] });
    const rp = await get(projectOnly);
    assert.deepEqual([rp.status, rp.body.installed], [200, { user: false, here: null, other: true }]);
  });

  test('(\u2212) sensitive: an option whose own sensitive is anything but false gives only a count; none of its key, title, description or default leaves', async () => {
    const userConfig = { kept_option: { type: 'string', sensitive: false, title: 'Kept title', default: 'kept default' } };
    const values = [true, 'yes', 1, {}, 'false', 0, null, []];
    values.forEach((sensitive, i) => {
      userConfig[`SECRETKEY${i}`] = { type: 'string', sensitive, title: `SECRET-TITLE-${i}`, description: `SECRET-DESC-${i}`, default: `SECRET-DEFAULT-${i}` };
    });
    const r = await get(machine({ name: 'x', userConfig }));
    assert.equal(r.status, 200);
    assert.equal(r.body.sensitiveCount, values.length);
    assert.deepEqual(r.body.options, [{ key: 'kept_option', type: 'string', title: 'Kept title', description: null, required: false, multiple: false, default: 'kept default' }]);
    const text = JSON.stringify(r.body);
    for (const marker of ['SECRET', '"sensitive"']) assert.ok(!text.includes(marker), marker);
  });

  test('(\u2212) only the first 50 userConfig keys are looked at; a userConfig that is not a plain object gives no options', async () => {
    const userConfig = {};
    for (let i = 0; i < 55; i++) userConfig[`k${String(i).padStart(2, '0')}`] = { type: 'boolean', ...(i === 52 ? { sensitive: true } : {}) };
    const r = await get(machine({ userConfig }));
    assert.deepEqual([r.body.options.length, r.body.options.at(-1).key, r.body.sensitiveCount], [50, 'k49', 0]);
    for (const bad of [[{ type: 'string' }], 'x', null, 5]) assert.deepEqual((await get(machine({ userConfig: bad }))).body.options, [], JSON.stringify(bad));
  });
});
