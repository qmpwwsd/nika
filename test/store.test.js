// Config store and project registry; temp dirs only, synthetic data only.
import { test, describe, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { configDir, stateDir, reportsDir, backupsDir } from '../src/paths.js';
import * as pathsMod from '../src/paths.js';
import { defaults, loadConfig, saveConfig, addProject, removeProject, listProjects, updateSettings, getProjectConfig, updateProjectConfig, getOrchestrator, setOrchestrator, effectiveModels, effectiveAgents, keyFor } from '../src/store.js';
import * as store from '../src/store.js';
import * as ids from '../src/ids.js';
import { sortIds } from '../public/plugin-view.js';

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'nika-store-'));
after(() => fs.rmSync(root, { recursive: true, force: true }));

const fresh = (n) => {
  const env = { NIKA_CONFIG_DIR: path.join(root, n, 'cfg'), XDG_STATE_HOME: path.join(root, n, 'state') };
  fs.mkdirSync(env.NIKA_CONFIG_DIR, { recursive: true });
  return env;
};
const mode = (p) => fs.statSync(p).mode & 0o777;
// 0.6.0 (RES): the run saved beside a pick, read from config.json and checked for its form (it is random)
const runIn = (file, key) => {
  const run = JSON.parse(fs.readFileSync(file, 'utf8')).perProject[key].orchestratorRun;
  assert.match(run, /^[0-9a-f]{16}$/);
  return run;
};

describe('paths', () => {
  test('(+) config and state dirs follow NIKA_CONFIG_DIR / XDG and end in /nika', () => {
    const env = { NIKA_CONFIG_DIR: '/x/cfg', XDG_STATE_HOME: '/x/state' };
    assert.equal(configDir(env), '/x/cfg/nika');
    assert.equal(stateDir(env), '/x/state/nika');
    assert.equal(configDir({ XDG_CONFIG_HOME: '/x/xdg' }), '/x/xdg/nika');
    assert.equal(configDir({}), path.join(os.homedir(), '.config', 'nika'));
    assert.equal(stateDir({}), path.join(os.homedir(), '.local', 'state', 'nika'));
    assert.equal(reportsDir('0123456789abcdef', env), '/x/state/nika/projects/0123456789abcdef/reports');
    assert.equal(backupsDir('0123456789abcdef', env), '/x/state/nika/backups/0123456789abcdef');
  });

  test('(−) relative NIKA_CONFIG_DIR / XDG values are ignored, never resolved against the cwd', () => {
    assert.equal(configDir({ NIKA_CONFIG_DIR: 'cfg', XDG_CONFIG_HOME: '/x/xdg' }), '/x/xdg/nika');
    assert.equal(configDir({ NIKA_CONFIG_DIR: './cfg', XDG_CONFIG_HOME: 'rel' }), path.join(os.homedir(), '.config', 'nika'));
    assert.equal(stateDir({ XDG_STATE_HOME: 'state' }), path.join(os.homedir(), '.local', 'state', 'nika'));
  });

  test('(−) project dirs refuse a malformed key', () => {
    assert.throws(() => reportsDir('../etc', {}), { code: 'EINVAL' });
    assert.throws(() => backupsDir('0123456789ABCDEF', {}), { code: 'EINVAL' });
  });
});

// 0.6.0 (FU-5): the one helper that shows the home folder as `~` (the CLI's `nika status` lines and the app tier's `folder`); synthetic homes only
describe('paths: homeTilde', () => {
  const HOME = '/srv/u';

  test('(+) a path inside the home folder shows it as ~ (one level or deeper, spaces kept)', () => {
    assert.equal(pathsMod.homeTilde(`${HOME}/x`, HOME), '~/x');
    assert.equal(pathsMod.homeTilde(`${HOME}/a/b c`, HOME), '~/a/b c');
    assert.equal(pathsMod.homeTilde(`${HOME}/`, HOME), '~/');
  });

  test('(+) without a home argument it uses os.homedir()', () => {
    assert.equal(pathsMod.homeTilde(path.join(os.homedir(), 'x')), '~/x');
  });

  test('(\u2212) the home folder alone, a sibling that only starts with its name and any other path stay as they are', () => {
    assert.equal(pathsMod.homeTilde(HOME, HOME), HOME);
    assert.equal(pathsMod.homeTilde(`${HOME}x/y`, HOME), `${HOME}x/y`);
    assert.equal(pathsMod.homeTilde('/opt/x', HOME), '/opt/x');
    assert.equal(pathsMod.homeTilde(`/a${HOME}/x`, HOME), `/a${HOME}/x`, 'only a leading home counts');
    assert.equal(pathsMod.homeTilde('', HOME), '');
  });

  test('(\u2212) an empty home shortens nothing (it would turn every absolute path into ~)', () => {
    assert.equal(pathsMod.homeTilde('/opt/x', ''), '/opt/x');
  });
});

// 0.6.0 (FU-5, review nit 2): the one display helper the CLI's `nika status` and the app tier's `folder` both call: clean(), then homeTilde
describe('paths: displayPath', () => {
  const HOME = '/srv/u';

  test('(+) a path is cleaned (escapes and controls go, runs of space fold) and then shows the home folder as ~', () => {
    assert.equal(pathsMod.displayPath(`${HOME}/x`, HOME), '~/x');
    assert.equal(pathsMod.displayPath(`${HOME}/a\u001b[31mb\u0007`, HOME), '~/ab');
    assert.equal(pathsMod.displayPath(`  ${HOME}/a   b  `, HOME), '~/a b');
    assert.equal(pathsMod.displayPath('/opt/x\u0007y\u009b', HOME), '/opt/x y', 'a lone control is a space, as clean() does everywhere');
    assert.equal(pathsMod.displayPath(`${HOME}/${'y'.repeat(1200)}`, HOME), `~/${'y'.repeat(1000 - HOME.length - 1)}`, 'cut at 1000 characters before the ~');
  });

  test('(+) without a home argument it uses os.homedir()', () => {
    assert.equal(pathsMod.displayPath(path.join(os.homedir(), 'x')), '~/x');
  });

  test('(\u2212) nothing to show gives null (the CLI prints it as an empty string, the server sends null)', () => {
    for (const p of [null, undefined, '', '   ', '\u0007', 5, {}, ['x']]) assert.equal(pathsMod.displayPath(p, HOME), null, String(p));
  });

  test('(\u2212) the home alone, a sibling that only starts with its name and any other path are cleaned but not shortened', () => {
    assert.equal(pathsMod.displayPath(HOME, HOME), HOME);
    assert.equal(pathsMod.displayPath(`${HOME}x/y`, HOME), `${HOME}x/y`);
    assert.equal(pathsMod.displayPath('/opt/x', HOME), '/opt/x');
  });
});

describe('config load/save', () => {
  test('(+) missing file yields defaults without warnings; save writes 0600 in a 0700 dir', async () => {
    const env = fresh('a');
    const { config, warnings } = await loadConfig(env);
    assert.deepEqual(config, defaults());
    assert.deepEqual(warnings, []);
    const file = await saveConfig(config, env);
    assert.equal(file, path.join(configDir(env), 'config.json'));
    assert.equal(mode(file), 0o600);
    assert.equal(mode(configDir(env)), 0o700);
    assert.deepEqual(fs.readdirSync(configDir(env)), ['config.json']); // no temp file left behind
    assert.deepEqual((await loadConfig(env)).config, defaults());
  });

  test('(−) tampered file: bad JSON, unknown keys, wrong types, __proto__ and bypassPermissions all fall back with warnings', async () => {
    const env = fresh('b');
    const dir = configDir(env);
    fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
    const file = path.join(dir, 'config.json');
    fs.writeFileSync(file, '{not json');
    let r = await loadConfig(env);
    assert.deepEqual(r.config, defaults());
    assert.match(r.warnings[0], /unreadable/);

    fs.writeFileSync(file, JSON.stringify({
      models: { orchestrator: 'opus', builder: 'gpt-5', extra: 1 },
      permissionMode: 'bypassPermissions',
      panePlacement: 'floating',
      limits: { maxAgents: 99, maxTurns: '80' },
      perProject: { zzzz: { plugins: ['a@b'] }, '0123456789abcdef': { plugins: ['ok@market', 'bad plugin'] } },
      projects: [{ key: 'nope', dir: '/p', name: 'p' }, 'junk'],
      rules: { localTemplate: '../x.md' },
      __proto__: { polluted: true },
      evil: 1,
    }));
    r = await loadConfig(env);
    const d = defaults();
    assert.deepEqual(r.config, { ...d, models: { ...d.models, orchestrator: 'opus' } });
    assert.equal(Object.prototype.hasOwnProperty.call(r.config, '__proto__'), false);
    assert.equal(r.config.polluted, undefined);
    assert.ok(r.warnings.length >= 9, r.warnings.join('\n'));
    assert.ok(r.warnings.some((w) => w.includes('permissionMode')));
    assert.ok(r.warnings.some((w) => w.includes('unknown key evil')));
  });

  test('(−) a symlinked config.json is not followed', async () => {
    const env = fresh('c');
    const dir = configDir(env);
    fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
    fs.writeFileSync(path.join(root, 'c', 'outside.json'), JSON.stringify({ permissionMode: 'auto' }));
    fs.symlinkSync(path.join(root, 'c', 'outside.json'), path.join(dir, 'config.json'));
    const r = await loadConfig(env);
    assert.equal(r.config.permissionMode, 'default');
    assert.equal(r.warnings.length, 1);
  });

  test('(−) saveConfig refuses invalid settings', async () => {
    await assert.rejects(saveConfig({ permissionMode: 'bypassPermissions' }, fresh('d')), { code: 'EINVAL' });
  });
});

describe('project registry', () => {
  test('(+) add (realpath, sha256 key, basename), duplicate returns the same, list, remove', async () => {
    const env = fresh('e');
    const dir = path.join(root, 'e', 'My Repo');
    fs.mkdirSync(dir);
    const link = path.join(root, 'e', 'link');
    fs.symlinkSync(dir, link);
    const p = await addProject(link, env);
    const real = fs.realpathSync(dir);
    assert.equal(p.dir, real);
    assert.equal(p.name, 'My Repo');
    assert.equal(p.key, crypto.createHash('sha256').update(real).digest('hex').slice(0, 16));
    assert.equal(p.key, keyFor(real));
    assert.match(p.addedAt, /^\d{4}-\d{2}-\d{2}T/);
    assert.deepEqual(await addProject(dir, env), p);
    assert.deepEqual(await listProjects(env), [p]);
    await store.setItemState('project', p.key, 'plugin', 'x@y', 'on', env);
    assert.equal(await removeProject(p.key, env), true);
    assert.equal(await removeProject(p.key, env), false);
    const { config } = await loadConfig(env);
    assert.deepEqual(config.projects, []);
    assert.deepEqual(config.perProject, {});
  });

  test('(−) relative path, missing dir, file and bad key are refused', async () => {
    const env = fresh('f');
    await assert.rejects(addProject('relative/dir', env), { code: 'EPATH' });
    await assert.rejects(addProject(path.join(root, 'f', 'missing'), env), { code: 'ENOENT' });
    fs.writeFileSync(path.join(root, 'f', 'file'), '');
    await assert.rejects(addProject(path.join(root, 'f', 'file'), env), { code: 'ENOTDIR' });
    await assert.rejects(removeProject('../../etc', env), { code: 'EINVAL' });
    assert.deepEqual(await listProjects(env), []);
  });
});

describe('updateSettings', () => {
  test('(+) partial patch merges one level deep, aliases accepted, result reloaded from disk', async () => {
    const env = fresh('g');
    const c = await updateSettings({ models: { scout: 'haiku' }, remoteControl: { enabled: true, prefix: 'team-x' }, limits: { maxAgents: 5 }, permissionMode: 'plan' }, env);
    assert.equal(c.models.scout, 'haiku');
    assert.equal(c.models.orchestrator, 'claude-fable-5-1');
    assert.deepEqual(c.remoteControl, { enabled: true, prefix: 'team-x' });
    assert.deepEqual(c.limits, { maxAgents: 5 });
    assert.equal(c.permissionMode, 'plan');
    assert.deepEqual((await loadConfig(env)).config, c);
    for (const m of ['default', 'manual', 'acceptEdits', 'auto', 'dontAsk']) assert.equal((await updateSettings({ permissionMode: m }, env)).permissionMode, m);
  });

  test('(−) bypassPermissions, bad model, unknown key, projects, bad plugin name and bad prefix are rejected', async () => {
    const env = fresh('h');
    for (const patch of [
      { permissionMode: 'bypassPermissions' },
      { models: { builder: 'gpt-5' } },
      { models: { builder: 'claude-x' } },
      { shell: true },
      { projects: [] },
      { plugins: { perProject: { '0123456789abcdef': ['no-marketplace'] } } },
      { perProject: { '0123456789abcdef': { plugins: ['ok@market'] } } },
      { perProject: {} },
      { remoteControl: { prefix: '-x' } },
      { panePlacement: 'floating' },
      { limits: { maxAgents: 0 } },
      { limits: { maxTurns: 80 } },
      { models: null },
      { limits: 'x' },
      { plugins: [] },
      'nope',
    ]) await assert.rejects(updateSettings(patch, env), { code: 'EINVAL' }, JSON.stringify(patch));
    assert.deepEqual((await loadConfig(env)).config, defaults());
  });
});

describe('ui.theme', () => {
  const dirOf = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };

  test('(+) default is system; light and dark are saved, merged one level deep and reloaded', async () => {
    const env = fresh('ui1');
    assert.deepEqual(defaults().ui, { theme: 'system', singleKeyShortcuts: true, sidebar: 'full' });
    assert.deepEqual((await loadConfig(env)).config.ui, { theme: 'system', singleKeyShortcuts: true, sidebar: 'full' });
    assert.equal((await updateSettings({ ui: { theme: 'dark' } }, env)).ui.theme, 'dark');
    assert.equal((await loadConfig(env)).config.ui.theme, 'dark');
    assert.equal((await updateSettings({ permissionMode: 'plan' }, env)).ui.theme, 'dark', 'an unrelated patch keeps the theme');
    assert.equal((await updateSettings({ ui: { theme: 'light' } }, env)).ui.theme, 'light');
    assert.equal((await updateSettings({ ui: { theme: 'system' } }, env)).ui.theme, 'system');
  });

  test('(+) a config.json written before 0.2 (no ui group) loads with the default and no warning', async () => {
    const env = fresh('ui2');
    fs.writeFileSync(dirOf(env), JSON.stringify({ permissionMode: 'plan' }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.ui, { theme: 'system', singleKeyShortcuts: true, sidebar: 'full' });
    assert.deepEqual(r.warnings, []);
  });

  test('(−) a bad value in config.json falls back to system with a warning; unknown ui keys are dropped', async () => {
    const env = fresh('ui3');
    for (const bad of ['sepia', 'DARK', '', null, 1, ['dark'], { theme: 'dark' }]) {
      fs.writeFileSync(dirOf(env), JSON.stringify({ ui: { theme: bad } }));
      const r = await loadConfig(env);
      assert.equal(r.config.ui.theme, 'system', JSON.stringify(bad));
      assert.ok(r.warnings.some((w) => w.includes('ui.theme')), JSON.stringify(bad));
    }
    fs.writeFileSync(dirOf(env), JSON.stringify({ ui: { theme: 'light', accent: 'red' } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.ui, { theme: 'light', singleKeyShortcuts: true, sidebar: 'full' });
    assert.ok(r.warnings.some((w) => w.includes('unknown key ui.accent')));
    fs.writeFileSync(dirOf(env), JSON.stringify({ ui: 'dark' }));
    const s = await loadConfig(env);
    assert.deepEqual(s.config.ui, { theme: 'system', singleKeyShortcuts: true, sidebar: 'full' });
    assert.ok(s.warnings.some((w) => w.includes('ui invalid')));
  });

  test('(−) updateSettings and saveConfig refuse a bad theme (EINVAL) and leave the file alone', async () => {
    const env = fresh('ui4');
    await updateSettings({ ui: { theme: 'dark' } }, env);
    for (const patch of [{ ui: { theme: 'sepia' } }, { ui: { theme: null } }, { ui: { theme: 5 } }, { ui: 'dark' }, { ui: { accent: 'red' } }, { ui: null }]) {
      await assert.rejects(updateSettings(patch, env), { code: 'EINVAL' }, JSON.stringify(patch));
    }
    await assert.rejects(saveConfig({ ...defaults(), ui: { theme: 'neon' } }, env), { code: 'EINVAL' });
    assert.equal((await loadConfig(env)).config.ui.theme, 'dark');
  });
});

describe('ui.singleKeyShortcuts', () => {
  const fileOf = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };

  test('(+) defaults to true, also for a config.json written before 0.3, with no warning', async () => {
    const env = fresh('sk1');
    assert.equal(defaults().ui.singleKeyShortcuts, true);
    assert.equal((await loadConfig(env)).config.ui.singleKeyShortcuts, true);
    fs.writeFileSync(fileOf(env), JSON.stringify({ ui: { theme: 'dark' } }));
    const r = await loadConfig(env);
    assert.equal(r.config.ui.singleKeyShortcuts, true);
    assert.deepEqual(r.warnings, []);
  });

  test('(+) false round-trips, merges one level deep with the theme, and survives an unrelated patch', async () => {
    const env = fresh('sk2');
    assert.deepEqual((await updateSettings({ ui: { singleKeyShortcuts: false } }, env)).ui, { theme: 'system', singleKeyShortcuts: false, sidebar: 'full' });
    assert.equal((await loadConfig(env)).config.ui.singleKeyShortcuts, false);
    assert.deepEqual((await updateSettings({ ui: { theme: 'dark' } }, env)).ui, { theme: 'dark', singleKeyShortcuts: false, sidebar: 'full' }, 'a theme patch keeps the switch');
    assert.equal((await updateSettings({ permissionMode: 'plan' }, env)).ui.singleKeyShortcuts, false);
    assert.equal((await updateSettings({ ui: { singleKeyShortcuts: true } }, env)).ui.singleKeyShortcuts, true);
    assert.equal(JSON.parse(fs.readFileSync(fileOf(env), 'utf8')).ui.singleKeyShortcuts, true);
  });

  test('(−) a non-boolean value in config.json reads as true, with a warning naming the field', async () => {
    const env = fresh('sk3');
    for (const bad of ['false', 'no', 0, 1, null, [], {}, [false]]) {
      fs.writeFileSync(fileOf(env), JSON.stringify({ ui: { singleKeyShortcuts: bad } }));
      const r = await loadConfig(env);
      assert.equal(r.config.ui.singleKeyShortcuts, true, JSON.stringify(bad));
      assert.ok(r.warnings.some((w) => w.includes('ui.singleKeyShortcuts')), JSON.stringify(bad));
    }
  });

  test('(−) updateSettings and saveConfig refuse a non-boolean (EINVAL) and leave the saved value alone', async () => {
    const env = fresh('sk4');
    await updateSettings({ ui: { singleKeyShortcuts: false } }, env);
    for (const bad of ['false', 0, null, [], {}, 'off']) {
      await assert.rejects(updateSettings({ ui: { singleKeyShortcuts: bad } }, env), { code: 'EINVAL' }, JSON.stringify(bad));
    }
    await assert.rejects(saveConfig({ ...defaults(), ui: { theme: 'system', singleKeyShortcuts: 'yes' } }, env), { code: 'EINVAL' });
    assert.equal((await loadConfig(env)).config.ui.singleKeyShortcuts, false);
  });
});

// 0.6.0 (NAV): the remembered sidebar state (design-060-nav 3.1-3.3): 'full' or 'rail', saved only through updateSettings
describe('ui.sidebar', () => {
  const fileOf = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };

  test('(+) defaults to full, also for a config.json written before 0.6, with no warning; rail round-trips through saveConfig and loadConfig', async () => {
    const env = fresh('sb1');
    assert.equal(defaults().ui.sidebar, 'full');
    assert.equal((await loadConfig(env)).config.ui.sidebar, 'full');
    fs.writeFileSync(fileOf(env), JSON.stringify({ ui: { theme: 'dark', singleKeyShortcuts: false } }));
    const r = await loadConfig(env);
    assert.equal(r.config.ui.sidebar, 'full');
    assert.deepEqual(r.warnings, []);
    await saveConfig({ ...defaults(), ui: { theme: 'system', singleKeyShortcuts: true, sidebar: 'rail' } }, env);
    assert.equal((await loadConfig(env)).config.ui.sidebar, 'rail');
    assert.equal(JSON.parse(fs.readFileSync(fileOf(env), 'utf8')).ui.sidebar, 'rail');
  });

  test('(-) a bad value in config.json reads as full, with the warning naming the field', async () => {
    const env = fresh('sb2');
    for (const bad of ['hidden', 1, null, 'RAIL', '', ['rail'], { sidebar: 'rail' }, true]) {
      fs.writeFileSync(fileOf(env), JSON.stringify({ ui: { sidebar: bad } }));
      const r = await loadConfig(env);
      assert.equal(r.config.ui.sidebar, 'full', JSON.stringify(bad));
      assert.ok(r.warnings.includes('ui.sidebar invalid, default used'), JSON.stringify(bad));
    }
  });

  test('(+) updateSettings({ ui: { sidebar } }) keeps the theme and the shortcut switch, and the other order keeps the sidebar', async () => {
    const env = fresh('sb3');
    await updateSettings({ ui: { theme: 'dark', singleKeyShortcuts: false } }, env);
    assert.deepEqual((await updateSettings({ ui: { sidebar: 'rail' } }, env)).ui, { theme: 'dark', singleKeyShortcuts: false, sidebar: 'rail' });
    assert.deepEqual((await loadConfig(env)).config.ui, { theme: 'dark', singleKeyShortcuts: false, sidebar: 'rail' });
    // Settings' own Save sends ui: { theme, singleKeyShortcuts } only (settings.js formValue): the merge keeps the sidebar
    assert.deepEqual((await updateSettings({ ui: { theme: 'light', singleKeyShortcuts: true } }, env)).ui, { theme: 'light', singleKeyShortcuts: true, sidebar: 'rail' });
    assert.equal((await updateSettings({ permissionMode: 'plan' }, env)).ui.sidebar, 'rail', 'an unrelated patch keeps the sidebar');
    assert.equal((await updateSettings({ ui: { sidebar: 'full' } }, env)).ui.sidebar, 'full');
    assert.equal(JSON.parse(fs.readFileSync(fileOf(env), 'utf8')).ui.sidebar, 'full');
  });

  test('(-) updateSettings and saveConfig refuse a bad sidebar (EINVAL) and leave the file unchanged', async () => {
    const env = fresh('sb4');
    await updateSettings({ ui: { sidebar: 'rail' } }, env);
    const before = fs.readFileSync(fileOf(env));
    for (const bad of ['wide', 'Full', '', null, 0, ['rail'], {}]) {
      await assert.rejects(updateSettings({ ui: { sidebar: bad } }, env), { code: 'EINVAL' }, JSON.stringify(bad));
    }
    await assert.rejects(saveConfig({ ...defaults(), ui: { theme: 'system', singleKeyShortcuts: true, sidebar: 'hidden' } }, env), { code: 'EINVAL' });
    assert.ok(fs.readFileSync(fileOf(env)).equals(before), 'the file is byte for byte as before');
    assert.equal((await loadConfig(env)).config.ui.sidebar, 'rail');
  });
});

describe('mutation queue', () => {
  const dirs = (env, n) => Array.from({ length: n }, (_, i) => {
    const d = path.join(root, path.basename(path.dirname(env.NIKA_CONFIG_DIR)), `proj-${i}`);
    fs.mkdirSync(d, { recursive: true });
    return d;
  });

  test('(+) ten concurrent addProject calls are all saved', async () => {
    const env = fresh('q1');
    const added = await Promise.all(dirs(env, 10).map((d) => addProject(d, env)));
    assert.equal(new Set(added.map((p) => p.key)).size, 10);
    const saved = await listProjects(env);
    assert.deepEqual(saved.map((p) => p.key).sort(), added.map((p) => p.key).sort());
  });

  test('(+) concurrent add, remove and settings changes all land, in call order', async () => {
    const env = fresh('q2');
    const [a, b, c] = dirs(env, 3);
    const first = await addProject(a, env);
    const [, , , removed, settings] = await Promise.all([
      addProject(b, env),
      addProject(c, env),
      updateSettings({ limits: { maxAgents: 4 } }, env),
      removeProject(first.key, env),
      updateSettings({ permissionMode: 'plan' }, env),
    ]);
    assert.equal(removed, true);
    assert.equal(settings.permissionMode, 'plan');
    const { config } = await loadConfig(env);
    assert.deepEqual(config.projects.map((p) => path.basename(p.dir)).sort(), ['proj-1', 'proj-2']);
    assert.equal(config.limits.maxAgents, 4);
    assert.equal(config.permissionMode, 'plan');
  });

  test('(−) a rejected mutation does not block or lose the ones queued after it', async () => {
    const env = fresh('q3');
    const [a, b] = dirs(env, 2);
    const results = await Promise.allSettled([
      addProject(a, env),
      addProject('relative/dir', env),
      updateSettings({ permissionMode: 'bypassPermissions' }, env),
      removeProject('nothere', env),
      saveConfig({ ...defaults(), shell: true }, env),
      addProject(b, env),
    ]);
    assert.deepEqual(results.map((r) => r.status), ['fulfilled', 'rejected', 'rejected', 'rejected', 'rejected', 'fulfilled']);
    assert.deepEqual(results.slice(1, 5).map((r) => r.reason.code), ['EPATH', 'EINVAL', 'EINVAL', 'EINVAL']);
    assert.equal((await listProjects(env)).length, 2);
  });

  test('(−) updateSettings refuses an own __proto__ key and leaves the prototype and the file alone', async () => {
    const env = fresh('q4');
    await assert.rejects(updateSettings(JSON.parse('{"__proto__":{"limits":{"maxAgents":8}}}'), env), { code: 'EINVAL' });
    assert.equal(({}).limits, undefined);
    assert.deepEqual((await loadConfig(env)).config, defaults());
  });
});

describe('per-project config (0.3.4: perProject[key].plugins)', () => {
  const KEY = '0123456789abcdef';
  const NO_MODELS = { orchestrator: null, reasoner: null, builder: null, scout: null };
  const NO_ITEMS = { permissionMode: null, panePlacement: null, maxAgents: null };
  const cfgFile = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };
  const project = async (env, name = 'repo') => {
    const dir = path.join(root, env.NIKA_CONFIG_DIR.split(path.sep).at(-2), name);
    fs.mkdirSync(dir, { recursive: true });
    return addProject(dir, env);
  };

  test('(+) the default is an empty map and there is no plugins group any more', async () => {
    const d = defaults();
    assert.deepEqual(d.perProject, {});
    assert.equal('plugins' in d, false);
    assert.deepEqual((await loadConfig(fresh('pp0'))).config.perProject, {});
  });

  test('(+) a config with the legacy plugins.perProject loads as perProject[key].plugins, with no warning, and the next save writes only the new shape', async () => {
    const env = fresh('pp1');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ plugins: { perProject: { [KEY]: ['a@demo-market', 'b@demo-market', 'a@demo-market'], fedcba9876543210: [] } } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.warnings, []);
    assert.deepEqual(r.config.perProject, { [KEY]: { plugins: { 'a@demo-market': 'on', 'b@demo-market': 'on' } } }, 'the legacy [] is "none": no entry; a list becomes On (0.6.0)');
    assert.equal('plugins' in r.config, false);
    await updateSettings({ limits: { maxAgents: 2 } }, env);
    const disk = JSON.parse(fs.readFileSync(cfgFile(env), 'utf8'));
    assert.equal('plugins' in disk, false, 'the legacy key is not written back');
    assert.deepEqual(disk.perProject[KEY], { plugins: { 'a@demo-market': 'on', 'b@demo-market': 'on' } });
  });

  test('(+) when both shapes are present perProject wins and the legacy key is dropped without a warning', async () => {
    const env = fresh('pp2');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ perProject: { [KEY]: { plugins: ['new@demo-market'] } }, plugins: { perProject: { [KEY]: ['old@demo-market'], fedcba9876543210: ['x@demo-market'] } } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.warnings, []);
    assert.deepEqual(r.config.perProject, { [KEY]: { plugins: { 'new@demo-market': 'on' } } });
  });

  test('(−) a legacy entry that is not a list, or a key that is not a project key, is dropped with a warning', async () => {
    const env = fresh('pp3');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ plugins: { perProject: { [KEY]: 'a@demo-market', zzzz: ['a@demo-market'] } } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.perProject, {});
    assert.equal(r.warnings.length, 2, r.warnings.join('\n'));
    assert.ok(r.warnings.every((w) => w.startsWith('perProject.')), r.warnings.join('\n'));
  });

  test('(+) get, set item by item (saved), change and remove (the entry goes when it becomes empty); plugins and skills are maps (0.6.0)', async () => {
    const env = fresh('pp4');
    const p = await project(env);
    const none = { plugins: {}, skills: {}, models: NO_MODELS, ...NO_ITEMS };
    assert.deepEqual(await getProjectConfig(p.key, env), none);
    await store.setItemState('project', p.key, 'plugin', 'b@demo-market', 'on', env);
    assert.deepEqual(await store.setItemState('project', p.key, 'plugin', 'a@demo-market', 'on', env), { plugins: { 'b@demo-market': 'on', 'a@demo-market': 'on' }, skills: {} });
    assert.deepEqual(await getProjectConfig(p.key, env), { ...none, plugins: { 'b@demo-market': 'on', 'a@demo-market': 'on' } });
    assert.deepEqual((await loadConfig(env)).config.perProject, { [p.key]: { plugins: { 'b@demo-market': 'on', 'a@demo-market': 'on' } } });
    assert.equal(fs.statSync(cfgFile(env)).mode & 0o777, 0o600);
    await store.setItemState('project', p.key, 'plugin', 'a@demo-market', null, env);
    await store.setItemState('project', p.key, 'plugin', 'b@demo-market', null, env);
    assert.deepEqual(await store.setItemState('project', p.key, 'plugin', 'c@demo-market', 'off', env), { plugins: { 'c@demo-market': 'off' }, skills: {} });
    assert.deepEqual(await store.setItemState('project', p.key, 'plugin', 'c@demo-market', null, env), { plugins: {}, skills: {} });
    assert.deepEqual((await loadConfig(env)).config.perProject, {});
    assert.deepEqual(await getProjectConfig(p.key, env), none);
  });

  test('(+) a project keeps its own list; removeProject deletes it; updateSettings keeps perProject untouched', async () => {
    const env = fresh('pp5');
    const a = await project(env, 'one');
    const b = await project(env, 'two');
    await store.setItemState('project', a.key, 'plugin', 'a@demo-market', 'on', env);
    await store.setItemState('project', b.key, 'plugin', 'b@demo-market', 'on', env);
    await updateSettings({ permissionMode: 'plan' }, env);
    assert.deepEqual((await loadConfig(env)).config.perProject, { [a.key]: { plugins: { 'a@demo-market': 'on' } }, [b.key]: { plugins: { 'b@demo-market': 'on' } } });
    assert.equal(await removeProject(a.key, env), true);
    assert.deepEqual((await loadConfig(env)).config.perProject, { [b.key]: { plugins: { 'b@demo-market': 'on' } } });
  });

  test('(+) concurrent updates for two projects both survive (one serial queue)', async () => {
    const env = fresh('pp6');
    const a = await project(env, 'one');
    const b = await project(env, 'two');
    await Promise.all([store.setItemState('project', a.key, 'plugin', 'a@demo-market', 'on', env), store.setItemState('project', b.key, 'plugin', 'b@demo-market', 'on', env), updateSettings({ limits: { maxAgents: 4 } }, env)]);
    const { config } = await loadConfig(env);
    assert.deepEqual(Object.keys(config.perProject).sort(), [a.key, b.key].sort());
    assert.equal(config.limits.maxAgents, 4);
  });

  test('(−) a bad project key is EINVAL for get and update', async () => {
    const env = fresh('pp7');
    for (const key of ['', 'short', '0123456789ABCDEF', '../../etc/x', '__proto__', 5, null, undefined]) {
      await assert.rejects(getProjectConfig(key, env), { code: 'EINVAL' }, String(key));
      await assert.rejects(updateProjectConfig(key, { plugins: [] }, env), { code: 'EINVAL' }, String(key));
    }
  });

  test('(−) a key that is not a registered project is ENOENT and nothing is written', async () => {
    const env = fresh('pp8');
    await assert.rejects(store.setItemState('project', KEY, 'plugin', 'a@demo-market', 'on', env), { code: 'ENOENT' });
    await assert.rejects(updateProjectConfig(KEY, { maxAgents: 2 }, env), { code: 'ENOENT' });
    assert.deepEqual((await loadConfig(env)).config.perProject, {});
    assert.equal(fs.existsSync(cfgFile(env)), false, 'no config.json was created for a refused update');
  });

  test('(\u2212) a plugins patch in any shape is EINVAL (0.6.0: items are saved one at a time); a saved list of 200 loads as 200 On, 201 is dropped', async () => {
    const env = fresh('pp9');
    const p = await project(env);
    const many = Array.from({ length: 201 }, (_, i) => `p${i}@demo-market`);
    const ok = Array.from({ length: 200 }, (_, i) => `p${i}@demo-market`);
    for (const plugins of [ok, many, ['no-marketplace'], ['bad name@demo-market'], [5], [['a@demo-market']], [null], 'a@demo-market', null, {}, ['a@demo-market', '']]) {
      await assert.rejects(updateProjectConfig(p.key, { plugins }, env), (e) => e.code === 'EINVAL' && e.message === 'plugins and skills are saved one at a time', JSON.stringify(plugins).slice(0, 60));
    }
    const { config } = await loadConfig(env);
    fs.writeFileSync(cfgFile(env), JSON.stringify({ ...config, perProject: { [p.key]: { plugins: ok } } }));
    assert.equal(Object.keys((await getProjectConfig(p.key, env)).plugins).length, 200, 'a list of 200 migrates to 200 On');
    await assert.rejects(store.setItemState('project', p.key, 'plugin', 'one-more@demo-market', 'on', env), { code: 'ECOUNT' });
    fs.writeFileSync(cfgFile(env), JSON.stringify({ ...config, perProject: { [p.key]: { plugins: many } } }));
    const r = await loadConfig(env);
    assert.deepEqual([r.config.perProject, r.warnings], [{}, [`perProject.${p.key}.plugins invalid, dropped`]], 'a list of 201 is dropped on load');
  });

  test('(−) a patch with another key (not plugins, not models), no key, extra keys, a non-object or an own __proto__ is EINVAL', async () => {
    const env = fresh('pp10');
    const p = await project(env);
    for (const patch of [{ limits: { maxAgents: 2 } }, {}, { plugins: [], models: {} }, [], 'plugins', null, 5, JSON.parse('{"__proto__":{"plugins":["a@demo-market"]}}'), JSON.parse('{"plugins":[],"__proto__":[]}'), Object.create({ plugins: [] })]) {
      await assert.rejects(updateProjectConfig(p.key, patch, env), { code: 'EINVAL' }, JSON.stringify(patch));
    }
    assert.equal(({}).plugins, undefined);
    assert.deepEqual((await loadConfig(env)).config.perProject, {});
  });

  test('(−) updateSettings refuses perProject (it is saved on the project page) and the old plugins group', async () => {
    const env = fresh('pp11');
    await assert.rejects(updateSettings({ perProject: { [KEY]: { plugins: ['a@demo-market'] } } }, env), (e) => e.code === 'EINVAL' && /project page/.test(e.message));
    await assert.rejects(updateSettings({ plugins: { perProject: { [KEY]: ['a@demo-market'] } } }, env), { code: 'EINVAL' });
    assert.deepEqual((await loadConfig(env)).config, defaults());
  });

  test('(+) an empty list is a valid "none": it loads as no entry and no warning, alone or beside other keys of the entry', async () => {
    const env = fresh('pp13');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ perProject: { [KEY]: { plugins: [] }, fedcba9876543210: { plugins: [], colour: 'red' }, '0000000000000000': {} } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.perProject, {});
    assert.deepEqual(r.warnings, ['unknown key perProject.fedcba9876543210.colour dropped']);
    await updateSettings({ limits: { maxAgents: 2 } }, env);
    assert.deepEqual(JSON.parse(fs.readFileSync(cfgFile(env), 'utf8')).perProject, {}, 'nothing empty is written back');
  });

  test('(−) a hand-edited file: a bad list drops that entry, unknown inner keys drop with a warning, a non-string name never passes', async () => {
    const env = fresh('pp12');
    fs.writeFileSync(cfgFile(env), JSON.stringify({
      perProject: {
        [KEY]: { plugins: ['ok@demo-market'], colour: 'red' },
        fedcba9876543210: { plugins: [['a@demo-market']] },
        '0000000000000000': { plugins: Array.from({ length: 201 }, (_, i) => `p${i}@demo-market`) },
        '1111111111111111': 'a@demo-market',
        '2222222222222222': { plugins: 'a@demo-market' },
        '3333333333333333': { plugins: [] },
        'BAD KEY': { plugins: [] },
      },
    }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.perProject, { [KEY]: { plugins: { 'ok@demo-market': 'on' } } }, 'an empty list is "none": no entry');
    assert.equal(r.warnings.length, 6, r.warnings.join('\n'));
    assert.ok(r.warnings.some((w) => /unknown key perProject\.0123456789abcdef\.colour/.test(w)), r.warnings.join('\n'));
  });
});

describe('per-project orchestrator pick (0.4: perProject[key].orchestratorSessionId)', () => {
  const KEY = '0123456789abcdef';
  const ID = '11111111-1111-4111-8111-111111111111';
  const ID2 = '22222222-2222-4222-8222-222222222222';
  const LOWER = 'abababab-abab-4bab-8bab-abababababab'; // has letters, so its upper-case form differs
  const cfgFile = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };
  const project = async (env, name = 'repo') => {
    const dir = path.join(root, env.NIKA_CONFIG_DIR.split(path.sep).at(-2), name);
    fs.mkdirSync(dir, { recursive: true });
    return addProject(dir, env);
  };

  test('(+) set, get and clear through null: the id is saved at 0600 and the entry goes with it', async () => {
    const env = fresh('op1');
    const p = await project(env);
    assert.equal(await getOrchestrator(p.key, env), null);
    assert.equal(await setOrchestrator(p.key, ID, env), ID);
    assert.equal(await getOrchestrator(p.key, env), ID);
    assert.deepEqual(JSON.parse(fs.readFileSync(cfgFile(env), 'utf8')).perProject, { [p.key]: { orchestratorSessionId: ID, orchestratorRun: runIn(cfgFile(env), p.key) } });
    assert.equal(fs.statSync(cfgFile(env)).mode & 0o777, 0o600);
    assert.equal(await setOrchestrator(p.key, ID2, env), ID2, 'replacing a pick is allowed');
    assert.equal(await setOrchestrator(p.key, null, env), null);
    assert.equal(await getOrchestrator(p.key, env), null);
    assert.deepEqual((await loadConfig(env)).config.perProject, {});
  });

  test('(+) an entry that holds only an orchestrator id survives load and save; so does one beside a plugins list', async () => {
    const env = fresh('op2');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ perProject: { [KEY]: { orchestratorSessionId: ID }, fedcba9876543210: { plugins: ['a@demo-market'], orchestratorSessionId: ID2 } } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.warnings, []);
    assert.deepEqual(r.config.perProject, { [KEY]: { orchestratorSessionId: ID }, fedcba9876543210: { plugins: { 'a@demo-market': 'on' }, orchestratorSessionId: ID2 } });
    await updateSettings({ limits: { maxAgents: 2 } }, env);
    assert.deepEqual(JSON.parse(fs.readFileSync(cfgFile(env), 'utf8')).perProject, r.config.perProject, 'written back unchanged');
  });

  test('(+) the pick and the plugin list do not overwrite each other, and an empty plugin list keeps the entry while a pick is set', async () => {
    const env = fresh('op3');
    const p = await project(env);
    await store.setItemState('project', p.key, 'plugin', 'a@demo-market', 'on', env);
    await setOrchestrator(p.key, ID, env);
    const run = runIn(cfgFile(env), p.key);
    assert.deepEqual((await loadConfig(env)).config.perProject[p.key], { plugins: { 'a@demo-market': 'on' }, orchestratorSessionId: ID, orchestratorRun: run });
    await store.setItemState('project', p.key, 'plugin', 'a@demo-market', null, env);
    assert.deepEqual((await loadConfig(env)).config.perProject, { [p.key]: { orchestratorSessionId: ID, orchestratorRun: run } });
    await store.setItemState('project', p.key, 'plugin', 'b@demo-market', 'on', env);
    await setOrchestrator(p.key, null, env);
    assert.deepEqual((await loadConfig(env)).config.perProject, { [p.key]: { plugins: { 'b@demo-market': 'on' } } });
  });

  test('(+) removeProject deletes the pick with the entry; concurrent picks for two projects both survive', async () => {
    const env = fresh('op4');
    const a = await project(env, 'one');
    const b = await project(env, 'two');
    await Promise.all([setOrchestrator(a.key, ID, env), setOrchestrator(b.key, ID2, env), updateSettings({ limits: { maxAgents: 4 } }, env)]);
    const { config } = await loadConfig(env);
    const [runA, runB] = [runIn(cfgFile(env), a.key), runIn(cfgFile(env), b.key)];
    assert.notEqual(runA, runB);
    assert.deepEqual(config.perProject, { [a.key]: { orchestratorSessionId: ID, orchestratorRun: runA }, [b.key]: { orchestratorSessionId: ID2, orchestratorRun: runB } });
    assert.equal(config.limits.maxAgents, 4);
    assert.equal(await removeProject(a.key, env), true);
    assert.deepEqual((await loadConfig(env)).config.perProject, { [b.key]: { orchestratorSessionId: ID2, orchestratorRun: runB } });
  });

  test('(−) an id that is not a lowercase UUID is EINVAL (undefined is not a clear), and nothing is written', async () => {
    const env = fresh('op5');
    const p = await project(env);
    await setOrchestrator(p.key, ID, env);
    for (const bad of ['', 'x', LOWER.toUpperCase(), ID.slice(1), `${ID}0`, '../../etc/passwd', `${ID}\n`, 5, true, [], {}, undefined]) {
      await assert.rejects(setOrchestrator(p.key, bad, env), { code: 'EINVAL' }, JSON.stringify(bad));
    }
    assert.equal(await getOrchestrator(p.key, env), ID, 'the saved pick is untouched by refused updates');
  });

  test('(−) a bad project key is EINVAL for get and set; a key that is not registered is ENOENT and nothing is written', async () => {
    const env = fresh('op6');
    for (const key of ['', 'short', '0123456789ABCDEF', '../../etc/x', '__proto__', 5, null, undefined]) {
      await assert.rejects(getOrchestrator(key, env), { code: 'EINVAL' }, String(key));
      await assert.rejects(setOrchestrator(key, ID, env), { code: 'EINVAL' }, String(key));
    }
    await assert.rejects(setOrchestrator(KEY, ID, env), { code: 'ENOENT' });
    await assert.rejects(setOrchestrator(KEY, null, env), { code: 'ENOENT' }, 'clearing an unregistered project is refused too');
    assert.equal(fs.existsSync(cfgFile(env)), false, 'no config.json was created for a refused update');
  });

  test('(−) a hand-edited file: a bad id is dropped with a warning and the rest of the entry stays; an entry left empty goes', async () => {
    const env = fresh('op7');
    fs.writeFileSync(cfgFile(env), JSON.stringify({
      perProject: {
        [KEY]: { plugins: ['ok@demo-market'], orchestratorSessionId: '../../x' },
        fedcba9876543210: { orchestratorSessionId: LOWER.toUpperCase() },
        '0000000000000000': { orchestratorSessionId: 5 },
      },
    }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.perProject, { [KEY]: { plugins: { 'ok@demo-market': 'on' } } });
    assert.equal(r.warnings.length, 3, r.warnings.join('\n'));
    assert.ok(r.warnings.every((w) => /orchestratorSessionId/.test(w)), r.warnings.join('\n'));
  });

  test('(+) a bad plugin list drops only the plugin list: a valid pick beside it is kept, with a warning that names the plugins', async () => {
    const env = fresh('op9');
    fs.writeFileSync(cfgFile(env), JSON.stringify({
      perProject: {
        [KEY]: { plugins: ['ok@demo-market', 'bad plugin'], orchestratorSessionId: ID },
        fedcba9876543210: { plugins: 'not-a-list', orchestratorSessionId: ID2 },
      },
    }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.perProject, { [KEY]: { orchestratorSessionId: ID }, fedcba9876543210: { orchestratorSessionId: ID2 } });
    assert.equal(r.warnings.length, 2, r.warnings.join('\n'));
    assert.ok(r.warnings.every((w) => /^perProject\.[0-9a-f]{16}\.plugins invalid, dropped$/.test(w)), r.warnings.join('\n'));
  });

  test('(−) a bad key or an entry that is not an object still drops the whole entry, pick included; a bad plugin list with no pick leaves nothing', async () => {
    const env = fresh('op10');
    fs.writeFileSync(cfgFile(env), JSON.stringify({
      perProject: {
        zzzz: { plugins: ['a@b'], orchestratorSessionId: ID },
        [KEY]: 'junk',
        fedcba9876543210: { plugins: ['bad plugin'] },
      },
    }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.perProject, {});
    assert.ok(r.warnings.some((w) => /^perProject\.zzzz dropped$/.test(w)));
    assert.ok(r.warnings.some((w) => new RegExp(`^perProject\\.${KEY} dropped$`).test(w)));
  });

  test('(−) updateProjectConfig still refuses the pick as a patch key: it is set only through setOrchestrator', async () => {
    const env = fresh('op8');
    const p = await project(env);
    await assert.rejects(updateProjectConfig(p.key, { orchestratorSessionId: ID }, env), { code: 'EINVAL' });
    await assert.rejects(updateSettings({ perProject: { [p.key]: { orchestratorSessionId: ID } } }, env), { code: 'EINVAL' });
    assert.equal(await getOrchestrator(p.key, env), null);
  });
});

// 0.6.0 (RES): the run ties the children nika spawns to one orchestrator conversation. It is saved beside the pick.
describe('per-project orchestrator run (0.6.0, RES: perProject[key].orchestratorRun)', () => {
  const KEY = '0123456789abcdef';
  const ID = '11111111-1111-4111-8111-111111111111';
  const ID2 = '22222222-2222-4222-8222-222222222222';
  const RUN = 'aaaabbbbccccdddd';
  const cfgFile = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };
  const project = async (env, name = 'repo') => {
    const dir = path.join(root, env.NIKA_CONFIG_DIR.split(path.sep).at(-2), name);
    fs.mkdirSync(dir, { recursive: true });
    return addProject(dir, env);
  };
  const entry = async (env, key) => (await loadConfig(env)).config.perProject[key];
  /** The saved entry of `key` replaced by hand (a pick saved before 0.6.0 has no run). */
  const handWrite = async (env, key, value) => {
    const { config } = await loadConfig(env);
    fs.writeFileSync(cfgFile(env), JSON.stringify({ ...config, perProject: { ...config.perProject, [key]: value } }));
  };

  test('(+) RUN_ID and SIG accept 16 lowercase hex and nothing else', () => {
    for (const re of [ids.RUN_ID, ids.SIG]) {
      assert.ok(re instanceof RegExp);
      assert.equal(re.test(RUN), true);
      for (const bad of ['', 'a'.repeat(15), 'a'.repeat(17), 'A'.repeat(16), 'g'.repeat(16), `${RUN}\n`, ` ${RUN}`, ID]) assert.equal(re.test(bad), false, JSON.stringify(bad));
    }
  });

  test('(+) a new pick saves a new 16-hex run beside it; the same id keeps it; clearing the pick clears the run', async () => {
    const env = fresh('or1');
    const p = await project(env);
    await setOrchestrator(p.key, ID, env);
    const first = (await entry(env, p.key)).orchestratorRun;
    assert.match(String(first), /^[0-9a-f]{16}$/);
    assert.equal(JSON.parse(fs.readFileSync(cfgFile(env), 'utf8')).perProject[p.key].orchestratorRun, first, 'it is on disk, not only in memory');
    await setOrchestrator(p.key, ID, env);
    assert.equal((await entry(env, p.key)).orchestratorRun, first, 'the same id keeps the run');
    await setOrchestrator(p.key, null, env);
    assert.deepEqual((await loadConfig(env)).config.perProject, {}, 'DELETE clears the pick and the run');
    await setOrchestrator(p.key, ID, env);
    assert.notEqual((await entry(env, p.key)).orchestratorRun, first, 'the same id after a clear is a new pick');
  });

  test('(-) a new id never keeps the old run without keepRun', async () => {
    const env = fresh('or2');
    const p = await project(env);
    await setOrchestrator(p.key, ID, env);
    const first = (await entry(env, p.key)).orchestratorRun;
    await setOrchestrator(p.key, ID2, env);
    const second = (await entry(env, p.key)).orchestratorRun;
    assert.match(String(second), /^[0-9a-f]{16}$/);
    assert.notEqual(second, first);
    await setOrchestrator(p.key, ID, env, { keepRun: false });
    assert.notEqual((await entry(env, p.key)).orchestratorRun, first, 'back to the first id is a new conversation again');
  });

  test('(+) keepRun on a new id keeps the run in force; with no run in force it stays missing', async () => {
    const env = fresh('or3');
    const p = await project(env);
    await setOrchestrator(p.key, ID, env);
    const first = (await entry(env, p.key)).orchestratorRun;
    assert.equal(await setOrchestrator(p.key, ID2, env, { keepRun: true }), ID2);
    assert.deepEqual(await entry(env, p.key), { orchestratorSessionId: ID2, orchestratorRun: first });
    await handWrite(env, p.key, { orchestratorSessionId: ID2 });
    await setOrchestrator(p.key, ID, env, { keepRun: true });
    assert.deepEqual(await entry(env, p.key), { orchestratorSessionId: ID }, 'keepRun makes none up: ensureRun does that');
  });

  test('(+) ensureRun gives a saved pick with no run a run; a second call returns the same one and the pick never changes', async () => {
    const env = fresh('or4');
    const p = await project(env);
    await setOrchestrator(p.key, ID, env);
    await handWrite(env, p.key, { orchestratorSessionId: ID, models: { scout: 'haiku' } });
    const run = await store.ensureRun(p.key, ID, env);
    assert.match(String(run), /^[0-9a-f]{16}$/);
    assert.deepEqual(await entry(env, p.key), { orchestratorSessionId: ID, orchestratorRun: run, models: { scout: 'haiku' } });
    const bytes = fs.readFileSync(cfgFile(env), 'utf8');
    assert.equal(await store.ensureRun(p.key, ID, env), run);
    assert.equal(fs.readFileSync(cfgFile(env), 'utf8'), bytes, 'a run that is there is returned without a write');
    await handWrite(env, p.key, { orchestratorSessionId: ID, orchestratorRun: 'not-a-run' });
    const again = await store.ensureRun(p.key, ID, env);
    assert.match(String(again), /^[0-9a-f]{16}$/, 'a bad saved run counts as missing');
    assert.deepEqual(await entry(env, p.key), { orchestratorSessionId: ID, orchestratorRun: again });
  });

  test('(-) ensureRun after the pick changed, or with no pick to expect, writes nothing and returns null', async () => {
    const env = fresh('or5');
    const p = await project(env);
    assert.equal(await store.ensureRun(p.key, ID, env), null, 'no pick saved');
    for (const none of [undefined, null, '', 'x', 5]) assert.equal(await store.ensureRun(p.key, none, env), null, String(none));
    assert.deepEqual((await loadConfig(env)).config.perProject, {}, 'no entry was made');
    await setOrchestrator(p.key, ID2, env);
    await handWrite(env, p.key, { orchestratorSessionId: ID2 });
    const bytes = fs.readFileSync(cfgFile(env), 'utf8');
    assert.equal(await store.ensureRun(p.key, ID, env), null, 'another pick is saved now');
    for (const none of [undefined, null]) assert.equal(await store.ensureRun(p.key, none, env), null, String(none));
    assert.equal(fs.readFileSync(cfgFile(env), 'utf8'), bytes);
    assert.equal(await store.ensureRun(KEY, ID, env), null, 'a project that is not registered has no pick');
    assert.equal((await loadConfig(env)).config.perProject[KEY], undefined);
  });

  test('(-) ensureRun compares and writes in one turn of the store queue: a pick saved just before it is never undone', async () => {
    const env = fresh('or6');
    const p = await project(env);
    await setOrchestrator(p.key, ID, env);
    await handWrite(env, p.key, { orchestratorSessionId: ID });
    const [, run] = await Promise.all([setOrchestrator(p.key, ID2, env), store.ensureRun(p.key, ID, env)]);
    assert.equal(run, null);
    assert.equal(await getOrchestrator(p.key, env), ID2);
    await handWrite(env, p.key, { orchestratorSessionId: ID2 });
    const [made] = await Promise.all([store.ensureRun(p.key, ID2, env), updateSettings({ limits: { maxAgents: 2 } }, env)]);
    const { config } = await loadConfig(env);
    assert.equal(config.perProject[p.key].orchestratorRun, made, 'a later save keeps the run');
    assert.equal(config.limits.maxAgents, 2);
  });

  test('(-) ensureRun with a bad project key is EINVAL, and a request-style patch cannot set the run', async () => {
    const env = fresh('or7');
    const p = await project(env);
    for (const key of ['', 'short', '__proto__', null]) await assert.rejects(store.ensureRun(key, ID, env), { code: 'EINVAL' }, String(key));
    await assert.rejects(updateProjectConfig(p.key, { orchestratorRun: RUN }, env), { code: 'EINVAL' });
    await assert.rejects(updateSettings({ perProject: { [p.key]: { orchestratorRun: RUN } } }, env), { code: 'EINVAL' });
    assert.equal((await loadConfig(env)).config.perProject[p.key], undefined);
  });

  test('(+) a pick with its run loads with no warning, is written back unchanged and goes with the project', async () => {
    const env = fresh('or8');
    const p = await project(env);
    await handWrite(env, p.key, { orchestratorSessionId: ID, orchestratorRun: RUN });
    const r = await loadConfig(env);
    assert.deepEqual(r.warnings, []);
    assert.deepEqual(r.config.perProject[p.key], { orchestratorSessionId: ID, orchestratorRun: RUN });
    await updateSettings({ limits: { maxAgents: 2 } }, env);
    assert.deepEqual(JSON.parse(fs.readFileSync(cfgFile(env), 'utf8')).perProject[p.key], { orchestratorSessionId: ID, orchestratorRun: RUN });
    assert.equal(await removeProject(p.key, env), true);
    assert.deepEqual((await loadConfig(env)).config.perProject, {});
  });

  test('(-) a bad run, or a run with no valid pick, is dropped with a warning and the rest of the entry stays', async () => {
    const bad = ['', 'x', 'a'.repeat(15), 'a'.repeat(17), 'A'.repeat(16), 'g'.repeat(16), `${RUN}\n`, 5, true, null, [RUN], { run: RUN }];
    for (const [i, value] of bad.entries()) {
      const env = fresh(`or9-${i}`);
      fs.writeFileSync(cfgFile(env), JSON.stringify({ perProject: { [KEY]: { orchestratorSessionId: ID, orchestratorRun: value } } }));
      const r = await loadConfig(env);
      assert.deepEqual(r.config.perProject, { [KEY]: { orchestratorSessionId: ID } }, JSON.stringify(value));
      assert.deepEqual(r.warnings, [`perProject.${KEY}.orchestratorRun invalid, dropped`], JSON.stringify(value));
    }
    const env = fresh('or10');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ perProject: {
      [KEY]: { plugins: ['ok@demo-market'], orchestratorRun: RUN },
      fedcba9876543210: { orchestratorRun: RUN },
      '0000000000000000': { orchestratorSessionId: '../../x', orchestratorRun: RUN },
    } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.perProject, { [KEY]: { plugins: { 'ok@demo-market': 'on' } } });
    assert.equal(r.warnings.filter((w) => /\.orchestratorRun has no orchestrator, dropped$/.test(w)).length, 3, r.warnings.join('\n'));
    assert.equal(r.warnings.length, 4, r.warnings.join('\n'));
  });
});

describe('per-project models (0.4: perProject[key].models)', () => {
  const KEY = '0123456789abcdef';
  const NO_ITEMS = { permissionMode: null, panePlacement: null, maxAgents: null };
  const ID = '11111111-1111-4111-8111-111111111111';
  const NONE = { orchestrator: null, reasoner: null, builder: null, scout: null };
  const cfgFile = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };
  const project = async (env, name = 'repo') => {
    const dir = path.join(root, env.NIKA_CONFIG_DIR.split(path.sep).at(-2), name);
    fs.mkdirSync(dir, { recursive: true });
    return addProject(dir, env);
  };
  const onDisk = (env) => JSON.parse(fs.readFileSync(cfgFile(env), 'utf8')).perProject;

  test('(+) get answers { plugins, models } with all four roles null for a project without an entry', async () => {
    const env = fresh('pm1');
    const p = await project(env);
    assert.deepEqual(await getProjectConfig(p.key, env), { plugins: {}, skills: {}, models: NONE, ...NO_ITEMS });
  });

  test('(+) set, replace and clear roles: only non-null roles are stored (in role order, 0600); the answer has all four keys', async () => {
    const env = fresh('pm2');
    const p = await project(env);
    const set = await updateProjectConfig(p.key, { models: { scout: 'haiku', builder: 'claude-opus-5-5', reasoner: null, orchestrator: null } }, env);
    assert.deepEqual(set, { plugins: {}, skills: {}, models: { orchestrator: null, reasoner: null, builder: 'claude-opus-5-5', scout: 'haiku' }, ...NO_ITEMS });
    assert.deepEqual(await getProjectConfig(p.key, env), set);
    assert.deepEqual(onDisk(env), { [p.key]: { models: { builder: 'claude-opus-5-5', scout: 'haiku' } } });
    assert.equal(fs.statSync(cfgFile(env)).mode & 0o777, 0o600);
    const next = await updateProjectConfig(p.key, { models: { orchestrator: 'opus[1m]', reasoner: null, builder: null, scout: 'haiku' } }, env);
    assert.deepEqual(next.models, { orchestrator: 'opus[1m]', reasoner: null, builder: null, scout: 'haiku' }, 'a Custom ID that matches MODEL_ID is stored, even outside the catalog');
    assert.deepEqual(onDisk(env), { [p.key]: { models: { orchestrator: 'opus[1m]', scout: 'haiku' } } });
  });

  test('(+) all four null removes the models, and the entry when nothing else is left', async () => {
    const env = fresh('pm3');
    const p = await project(env);
    await updateProjectConfig(p.key, { models: { ...NONE, scout: 'haiku' } }, env);
    assert.deepEqual(await updateProjectConfig(p.key, { models: NONE }, env), { plugins: {}, skills: {}, models: NONE, ...NO_ITEMS });
    assert.deepEqual(onDisk(env), {});
    assert.deepEqual((await loadConfig(env)).config.perProject, {});
  });

  test('(+) models, plugins and the orchestrator pick do not overwrite each other', async () => {
    const env = fresh('pm4');
    const p = await project(env);
    await store.setItemState('project', p.key, 'plugin', 'a@demo-market', 'on', env);
    await setOrchestrator(p.key, ID, env);
    await updateProjectConfig(p.key, { models: { ...NONE, builder: 'sonnet' } }, env);
    const run = runIn(cfgFile(env), p.key);
    assert.deepEqual(onDisk(env)[p.key], { plugins: { 'a@demo-market': 'on' }, orchestratorSessionId: ID, orchestratorRun: run, models: { builder: 'sonnet' } });
    await store.setItemState('project', p.key, 'plugin', 'a@demo-market', null, env);
    assert.deepEqual(await getProjectConfig(p.key, env), { plugins: {}, skills: {}, models: { ...NONE, builder: 'sonnet' }, ...NO_ITEMS }, 'a plugins save keeps the models');
    assert.deepEqual(onDisk(env)[p.key], { orchestratorSessionId: ID, orchestratorRun: run, models: { builder: 'sonnet' } });
    await updateProjectConfig(p.key, { models: NONE }, env);
    assert.deepEqual(onDisk(env), { [p.key]: { orchestratorSessionId: ID, orchestratorRun: run } }, 'a models save keeps the pick');
    await updateProjectConfig(p.key, { models: { ...NONE, scout: 'haiku' } }, env);
    await setOrchestrator(p.key, null, env);
    assert.deepEqual(onDisk(env), { [p.key]: { models: { scout: 'haiku' } } }, 'forgetting the pick keeps the models');
  });

  test('(+) an entry that holds only models survives load and save, with no warning; removeProject deletes it', async () => {
    const env = fresh('pm5');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ perProject: { [KEY]: { models: { scout: 'haiku', orchestrator: 'claude-opus-5-5' } } } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.warnings, []);
    assert.deepEqual(r.config.perProject, { [KEY]: { models: { scout: 'haiku', orchestrator: 'claude-opus-5-5' } } });
    await updateSettings({ limits: { maxAgents: 2 } }, env);
    assert.deepEqual(onDisk(env), r.config.perProject, 'written back unchanged');
    const p = await project(fresh('pm5b'));
    const env2 = { NIKA_CONFIG_DIR: path.join(root, 'pm5b', 'cfg'), XDG_STATE_HOME: path.join(root, 'pm5b', 'state') };
    await updateProjectConfig(p.key, { models: { ...NONE, scout: 'haiku' } }, env2);
    assert.equal(await removeProject(p.key, env2), true);
    assert.deepEqual((await loadConfig(env2)).config.perProject, {});
  });

  test('(−) a config whose perProject.<key>.models is {} drops the empty map: no entry is kept for it alone, nothing warns, nothing crashes; beside other keys only the map goes', async () => {
    const env = fresh('pm5c');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ perProject: { [KEY]: { models: {} }, aaaaaaaaaaaaaaaa: { plugins: ['a@demo-market'], models: {} }, bbbbbbbbbbbbbbbb: { orchestratorSessionId: ID, models: {} } } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.warnings, []);
    assert.deepEqual(r.config.perProject, { aaaaaaaaaaaaaaaa: { plugins: { 'a@demo-market': 'on' } }, bbbbbbbbbbbbbbbb: { orchestratorSessionId: ID } });
    assert.deepEqual(effectiveModels(r.config, KEY), r.config.models, 'a project with no entry uses the defaults');
    await updateSettings({ limits: { maxAgents: 2 } }, env); // a save writes the cleaned shape back
    assert.deepEqual(onDisk(env), r.config.perProject);
  });

  test('(+) a stored config that names a 5.5 model loads unchanged: no migration, no warning', async () => {
    const env = fresh('pm55');
    const models = { orchestrator: 'claude-fable-5-1', reasoner: 'claude-opus-5-5', builder: 'claude-sonnet-5-5', scout: 'claude-haiku-5-5' };
    const own = { builder: 'claude-sonnet-5-5', reasoner: 'claude-opus-5-5' };
    fs.writeFileSync(cfgFile(env), JSON.stringify({ models, perProject: { [KEY]: { models: own } } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.warnings, []);
    assert.deepEqual(r.config.models, models);
    assert.deepEqual(r.config.perProject[KEY].models, own);
  });

  test('(+) effectiveModels: the project\'s id wins per role, the Settings default fills the rest; the config is not changed', async () => {
    const env = fresh('pm6');
    const p = await project(env);
    const q = await project(env, 'other');
    await updateProjectConfig(p.key, { models: { ...NONE, builder: 'claude-opus-5-5', scout: 'sonnet[1m]' } }, env);
    const { config } = await loadConfig(env);
    const before = JSON.stringify(config);
    assert.deepEqual(effectiveModels(config, p.key), { orchestrator: 'claude-fable-5-1', reasoner: 'claude-opus-5-6', builder: 'claude-opus-5-5', scout: 'sonnet[1m]' });
    assert.deepEqual(effectiveModels(config, q.key), config.models, 'a project without an entry uses the defaults');
    assert.deepEqual(effectiveModels(config, KEY), config.models, 'so does a key that is not registered');
    assert.equal(JSON.stringify(config), before);
    assert.deepEqual(effectiveModels({ models: config.models }, p.key), config.models, 'a config without perProject is the defaults');
  });

  test('(−) a hand-edited file: an unknown role and a bad id drop only that role, a non-object drops only models; each with a warning', async () => {
    const env = fresh('pm7');
    fs.writeFileSync(cfgFile(env), JSON.stringify({
      perProject: {
        [KEY]: { plugins: ['ok@demo-market'], models: { builder: 'claude-opus-5-5', helper: 'haiku', scout: 'not a model', reasoner: null, orchestrator: 5 } },
        fedcba9876543210: { models: ['haiku'] },
        '0000000000000000': { models: 'haiku', orchestratorSessionId: ID },
        '1111111111111111': { models: { scout: '--model' } },
        '2222222222222222': JSON.parse('{"models":{"__proto__":"haiku","scout":"haiku"}}'),
      },
    }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.perProject, {
      [KEY]: { plugins: { 'ok@demo-market': 'on' }, models: { builder: 'claude-opus-5-5' } },
      '0000000000000000': { orchestratorSessionId: ID },
      '2222222222222222': { models: { scout: 'haiku' } },
    });
    const w = r.warnings.join('\n');
    assert.match(w, new RegExp(`unknown key perProject\\.${KEY}\\.models\\.helper dropped`));
    for (const role of ['scout', 'reasoner', 'orchestrator']) assert.match(w, new RegExp(`perProject\\.${KEY}\\.models\\.${role} invalid, dropped`), role);
    assert.match(w, /perProject\.fedcba9876543210\.models invalid, dropped/);
    assert.match(w, /perProject\.0000000000000000\.models invalid, dropped/);
    assert.match(w, /perProject\.1111111111111111\.models\.scout invalid, dropped/);
    assert.match(w, /perProject\.2222222222222222\.models\.__proto__/);
    assert.equal(({}).scout, undefined);
  });

  test('(−) a patch with both plugins and models, with neither, or with a stray key is EINVAL and nothing is written', async () => {
    const env = fresh('pm8');
    const p = await project(env);
    const saved = fs.readFileSync(cfgFile(env), 'utf8');
    for (const patch of [{ plugins: ['a@demo-market'], models: NONE }, {}, { models: NONE, limits: {} }, { model: NONE }, JSON.parse('{"__proto__":{"models":{}}}'), Object.create({ models: NONE })]) {
      await assert.rejects(updateProjectConfig(p.key, patch, env), { code: 'EINVAL' }, JSON.stringify(patch));
    }
    assert.equal(fs.readFileSync(cfgFile(env), 'utf8'), saved, 'a refused update writes nothing');
  });

  test('(−) models must be a plain object with exactly the four role keys, each a MODEL_ID or null', async () => {
    const env = fresh('pm9');
    const p = await project(env);
    await updateProjectConfig(p.key, { models: { ...NONE, scout: 'haiku' } }, env);
    const saved = fs.readFileSync(cfgFile(env), 'utf8');
    const bad = [
      {}, { scout: 'haiku' }, { orchestrator: null, reasoner: null, builder: null }, // roles missing
      { ...NONE, helper: 'haiku' }, JSON.parse('{"orchestrator":null,"reasoner":null,"builder":null,"scout":null,"__proto__":null}'), // a fifth key
      { ...NONE, scout: undefined }, { ...NONE, scout: '' }, { ...NONE, scout: 5 }, { ...NONE, scout: true }, { ...NONE, scout: ['haiku'] }, // not an id and not null
      { ...NONE, scout: 'Haiku' }, { ...NONE, scout: 'haiku ' }, { ...NONE, scout: 'haiku\n' }, { ...NONE, scout: '--model' }, { ...NONE, scout: 'claude-' }, { ...NONE, scout: `claude-${'a'.repeat(61)}` }, { ...NONE, scout: 'gpt-5' }, // MODEL_ID says no
      null, 'haiku', 5, [], [null, null, null, null],
    ];
    for (const models of bad) await assert.rejects(updateProjectConfig(p.key, { models }, env), { code: 'EINVAL' }, JSON.stringify(models));
    assert.equal(fs.readFileSync(cfgFile(env), 'utf8'), saved, 'the saved models are untouched by refused updates');
  });

  test('(−) a key that is not a registered project is ENOENT and nothing is written; a bad key is EINVAL', async () => {
    const env = fresh('pm10');
    await assert.rejects(updateProjectConfig(KEY, { models: { ...NONE, scout: 'haiku' } }, env), { code: 'ENOENT' });
    assert.equal(fs.existsSync(cfgFile(env)), false);
    for (const key of ['', 'short', '0123456789ABCDEF', '__proto__', 5, null, undefined]) {
      await assert.rejects(updateProjectConfig(key, { models: NONE }, env), { code: 'EINVAL' }, String(key));
    }
  });
});

describe('per-project agent settings (0.4.0: permissionMode, panePlacement, maxAgents in perProject[key])', () => {
  const KEY = '0123456789abcdef';
  const ID = '11111111-1111-4111-8111-111111111111';
  const NONE = { orchestrator: null, reasoner: null, builder: null, scout: null };
  const NO_ITEMS = { permissionMode: null, panePlacement: null, maxAgents: null };
  const cfgFile = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };
  const project = async (env, name = 'repo') => {
    const dir = path.join(root, env.NIKA_CONFIG_DIR.split(path.sep).at(-2), name);
    fs.mkdirSync(dir, { recursive: true });
    return addProject(dir, env);
  };
  const onDisk = (env) => JSON.parse(fs.readFileSync(cfgFile(env), 'utf8')).perProject;

  test('(+) get answers the three as null for a project without an entry', async () => {
    const env = fresh('pa1');
    const p = await project(env);
    assert.deepEqual(await getProjectConfig(p.key, env), { plugins: {}, skills: {}, models: NONE, ...NO_ITEMS });
  });

  test('(+) set, replace and clear each of the three: stored in 0600 config.json, the answer has all three keys, null removes the key and then the entry', async () => {
    const env = fresh('pa2');
    const p = await project(env);
    const base = { plugins: {}, skills: {}, models: NONE };
    assert.deepEqual(await updateProjectConfig(p.key, { permissionMode: 'plan' }, env), { ...base, ...NO_ITEMS, permissionMode: 'plan' });
    assert.deepEqual(await updateProjectConfig(p.key, { panePlacement: 'under-last' }, env), { ...base, permissionMode: 'plan', panePlacement: 'under-last', maxAgents: null });
    assert.deepEqual(await updateProjectConfig(p.key, { maxAgents: 8 }, env), { ...base, permissionMode: 'plan', panePlacement: 'under-last', maxAgents: 8 });
    assert.deepEqual(await getProjectConfig(p.key, env), { ...base, permissionMode: 'plan', panePlacement: 'under-last', maxAgents: 8 });
    assert.deepEqual(onDisk(env), { [p.key]: { permissionMode: 'plan', panePlacement: 'under-last', maxAgents: 8 } });
    assert.equal(fs.statSync(cfgFile(env)).mode & 0o777, 0o600);
    for (const mode of ['default', 'manual', 'acceptEdits', 'plan', 'auto', 'dontAsk']) assert.equal((await updateProjectConfig(p.key, { permissionMode: mode }, env)).permissionMode, mode, mode);
    for (const n of [1, 5]) assert.equal((await updateProjectConfig(p.key, { maxAgents: n }, env)).maxAgents, n);
    assert.equal((await updateProjectConfig(p.key, { panePlacement: 'beside' }, env)).panePlacement, 'beside');
    assert.deepEqual(await updateProjectConfig(p.key, { panePlacement: null }, env), { ...base, permissionMode: 'dontAsk', panePlacement: null, maxAgents: 5 });
    assert.deepEqual(onDisk(env), { [p.key]: { permissionMode: 'dontAsk', maxAgents: 5 } });
    await updateProjectConfig(p.key, { permissionMode: null }, env);
    assert.deepEqual(await updateProjectConfig(p.key, { maxAgents: null }, env), { ...base, ...NO_ITEMS });
    assert.deepEqual(onDisk(env), {}, 'the entry goes when nothing is left in it');
    assert.deepEqual(await updateProjectConfig(p.key, { maxAgents: null }, env), { ...base, ...NO_ITEMS }, 'clearing what is not set is fine');
  });

  test('(+) the three, plugins, models and the orchestrator pick do not overwrite each other', async () => {
    const env = fresh('pa3');
    const p = await project(env);
    await store.setItemState('project', p.key, 'plugin', 'a@demo-market', 'on', env);
    await updateProjectConfig(p.key, { models: { ...NONE, scout: 'haiku' } }, env);
    await setOrchestrator(p.key, ID, env);
    await updateProjectConfig(p.key, { permissionMode: 'auto' }, env);
    await updateProjectConfig(p.key, { maxAgents: 2 }, env);
    const run = runIn(cfgFile(env), p.key);
    assert.deepEqual(onDisk(env)[p.key], { plugins: { 'a@demo-market': 'on' }, orchestratorSessionId: ID, orchestratorRun: run, models: { scout: 'haiku' }, permissionMode: 'auto', maxAgents: 2 });
    await store.setItemState('project', p.key, 'plugin', 'a@demo-market', null, env);
    await updateProjectConfig(p.key, { models: NONE }, env);
    assert.deepEqual(onDisk(env)[p.key], { orchestratorSessionId: ID, orchestratorRun: run, permissionMode: 'auto', maxAgents: 2 }, 'a plugins or models save keeps the three');
    await updateProjectConfig(p.key, { permissionMode: null }, env);
    await updateProjectConfig(p.key, { maxAgents: null }, env);
    assert.deepEqual(onDisk(env)[p.key], { orchestratorSessionId: ID, orchestratorRun: run }, 'clearing the three keeps the pick');
    await updateProjectConfig(p.key, { panePlacement: 'under-last' }, env);
    await setOrchestrator(p.key, null, env);
    assert.deepEqual(onDisk(env), { [p.key]: { panePlacement: 'under-last' } }, 'forgetting the pick keeps the three');
  });

  test('(+) an entry that holds only the three survives load and save with no warning; updateSettings keeps it; removeProject deletes it', async () => {
    const env = fresh('pa4');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ perProject: { [KEY]: { permissionMode: 'acceptEdits', panePlacement: 'under-last', maxAgents: 4 } } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.warnings, []);
    assert.deepEqual(r.config.perProject, { [KEY]: { permissionMode: 'acceptEdits', panePlacement: 'under-last', maxAgents: 4 } });
    await updateSettings({ permissionMode: 'plan', limits: { maxAgents: 2 } }, env);
    assert.deepEqual(onDisk(env), r.config.perProject, 'a Settings save writes the project values back unchanged');
    const env2 = fresh('pa4b');
    const p = await project(env2);
    await updateProjectConfig(p.key, { maxAgents: 6 }, env2);
    assert.equal(await removeProject(p.key, env2), true);
    assert.deepEqual((await loadConfig(env2)).config.perProject, {});
  });

  test('(+) effectiveAgents: the project\'s value wins per item, Settings fills the rest; the config is not changed', async () => {
    const env = fresh('pa5');
    const p = await project(env);
    const q = await project(env, 'other');
    await updateSettings({ permissionMode: 'plan', panePlacement: 'under-last', limits: { maxAgents: 5 } }, env);
    await updateProjectConfig(p.key, { permissionMode: 'auto' }, env);
    await updateProjectConfig(p.key, { maxAgents: 2 }, env);
    const { config } = await loadConfig(env);
    const before = JSON.stringify(config);
    assert.deepEqual(effectiveAgents(config, p.key), { permissionMode: 'auto', panePlacement: 'under-last', maxAgents: 2 });
    assert.deepEqual(effectiveAgents(config, q.key), { permissionMode: 'plan', panePlacement: 'under-last', maxAgents: 5 }, 'a project without an entry uses Settings');
    assert.deepEqual(effectiveAgents(config, KEY), { permissionMode: 'plan', panePlacement: 'under-last', maxAgents: 5 }, 'so does a key that is not registered');
    assert.equal(JSON.stringify(config), before);
    await updateProjectConfig(p.key, { panePlacement: 'beside' }, env); // the project's value may equal the default and still wins over a changed Settings value
    assert.equal(effectiveAgents((await loadConfig(env)).config, p.key).panePlacement, 'beside');
    const { perProject, ...noProjects } = config;
    assert.deepEqual(effectiveAgents(noProjects, p.key), { permissionMode: 'plan', panePlacement: 'under-last', maxAgents: 5 }, 'a config without perProject is Settings');
  });

  test('(−) a hand-edited file: a bad value drops only that key, with a warning; the others and the entry stay; bypassPermissions is dropped', async () => {
    const env = fresh('pa6');
    fs.writeFileSync(cfgFile(env), JSON.stringify({
      perProject: {
        [KEY]: { plugins: ['ok@demo-market'], permissionMode: 'bypassPermissions', panePlacement: 'above', maxAgents: 4 },
        fedcba9876543210: { permissionMode: 'plan', maxAgents: 0 },
        '0000000000000000': { maxAgents: 9, panePlacement: 'beside' },
        '1111111111111111': { maxAgents: 2.5, permissionMode: 5 },
        '2222222222222222': { maxAgents: '3', panePlacement: ['beside'], permissionMode: null },
        '3333333333333333': { maxAgents: 3, helper: 1 },
      },
    }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.perProject, {
      [KEY]: { plugins: { 'ok@demo-market': 'on' }, maxAgents: 4 },
      fedcba9876543210: { permissionMode: 'plan' },
      '0000000000000000': { panePlacement: 'beside' },
      '3333333333333333': { maxAgents: 3 },
    });
    const w = r.warnings.join('\n');
    assert.match(w, new RegExp(`perProject\\.${KEY}\\.permissionMode invalid, dropped`));
    assert.match(w, new RegExp(`perProject\\.${KEY}\\.panePlacement invalid, dropped`));
    assert.match(w, /perProject\.fedcba9876543210\.maxAgents invalid, dropped/);
    assert.match(w, /perProject\.0000000000000000\.maxAgents invalid, dropped/);
    for (const k of ['1111111111111111', '2222222222222222']) assert.match(w, new RegExp(`perProject\\.${k}\\.maxAgents invalid, dropped`));
    assert.match(w, /perProject\.1111111111111111\.permissionMode invalid, dropped/);
    assert.match(w, /perProject\.2222222222222222\.panePlacement invalid, dropped/);
    assert.match(w, /perProject\.2222222222222222\.permissionMode invalid, dropped/);
    assert.match(w, /unknown key perProject\.3333333333333333\.helper dropped/);
    assert.equal(r.config.permissionMode, 'default', 'Settings itself is untouched');
  });

  test('(−) bypassPermissions is EINVAL ("never allowed") and nothing is written; a saved value stays', async () => {
    const env = fresh('pa7');
    const p = await project(env);
    await updateProjectConfig(p.key, { permissionMode: 'plan' }, env);
    const saved = fs.readFileSync(cfgFile(env), 'utf8');
    await assert.rejects(updateProjectConfig(p.key, { permissionMode: 'bypassPermissions' }, env), { code: 'EINVAL', message: 'bypassPermissions is never allowed' });
    assert.equal(fs.readFileSync(cfgFile(env), 'utf8'), saved);
    assert.equal(effectiveAgents((await loadConfig(env)).config, p.key).permissionMode, 'plan');
  });

  test('(−) a mode that is not a PERMISSION_MODE, a placement that is not beside/under-last, a limit outside 1 to 8 or not a whole number is EINVAL; nothing is written', async () => {
    const env = fresh('pa8');
    const p = await project(env);
    await updateProjectConfig(p.key, { maxAgents: 3 }, env);
    const saved = fs.readFileSync(cfgFile(env), 'utf8');
    const bad = [
      ['permissionMode', ['', 'Plan', 'plan ', 'yolo', 'bypass', 5, true, ['plan'], {}, undefined]],
      ['panePlacement', ['', 'above', 'Beside', 'under_last', 'under-last ', 5, true, ['beside'], {}, undefined]],
      ['maxAgents', [0, 9, -1, 1.5, NaN, Infinity, '3', '', true, [3], {}, undefined, 1e9]],
    ];
    for (const [field, values] of bad) {
      for (const v of values) await assert.rejects(updateProjectConfig(p.key, { [field]: v }, env), { code: 'EINVAL' }, `${field} ${String(v)}`);
    }
    assert.equal(fs.readFileSync(cfgFile(env), 'utf8'), saved, 'refused updates write nothing');
  });

  test('(−) a patch with two fields (also one of the three next to another), a stray key, none or an own __proto__ is EINVAL; nothing is written', async () => {
    const env = fresh('pa9');
    const p = await project(env);
    const saved = fs.readFileSync(cfgFile(env), 'utf8');
    for (const patch of [
      { permissionMode: 'plan', maxAgents: 2 }, { panePlacement: 'beside', maxAgents: 2 }, { permissionMode: null, panePlacement: null, maxAgents: null },
      { permissionMode: 'plan', plugins: [] }, { maxAgents: 2, models: NONE }, { maxAgents: 2, limits: {} },
      { limits: { maxAgents: 2 } }, { permission: 'plan' }, JSON.parse('{"__proto__":{"maxAgents":2}}'), JSON.parse('{"maxAgents":2,"__proto__":[]}'), Object.create({ maxAgents: 2 }),
    ]) {
      await assert.rejects(updateProjectConfig(p.key, patch, env), { code: 'EINVAL' }, JSON.stringify(patch));
    }
    assert.equal(fs.readFileSync(cfgFile(env), 'utf8'), saved);
  });

  test('(−) a key that is not a registered project is ENOENT and nothing is written; a bad key is EINVAL', async () => {
    const env = fresh('pa10');
    for (const patch of [{ permissionMode: 'plan' }, { panePlacement: 'beside' }, { maxAgents: 2 }, { maxAgents: null }]) {
      await assert.rejects(updateProjectConfig(KEY, patch, env), { code: 'ENOENT' }, JSON.stringify(patch));
    }
    assert.equal(fs.existsSync(cfgFile(env)), false);
    for (const key of ['', 'short', '0123456789ABCDEF', '__proto__', 5, null, undefined]) {
      await assert.rejects(updateProjectConfig(key, { maxAgents: 2 }, env), { code: 'EINVAL' }, String(key));
    }
  });

  test('(+) concurrent one-field saves of the same project all survive (one serial queue)', async () => {
    const env = fresh('pa11');
    const p = await project(env);
    await Promise.all([updateProjectConfig(p.key, { permissionMode: 'dontAsk' }, env), updateProjectConfig(p.key, { panePlacement: 'under-last' }, env), updateProjectConfig(p.key, { maxAgents: 7 }, env)]);
    assert.deepEqual(onDisk(env), { [p.key]: { permissionMode: 'dontAsk', panePlacement: 'under-last', maxAgents: 7 } });
  });
});

describe('compaction (0.4, auto-compact for the sessions nika starts)', () => {
  const fileOf = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };
  const DEFAULT = { enabled: true, pct: 80, window: 400000 };

  test('(+) defaults to on, 80 %, 400k, also for a config.json written before 0.4, with no warning', async () => {
    const env = fresh('cp1');
    assert.deepEqual(defaults().compaction, DEFAULT);
    assert.deepEqual((await loadConfig(env)).config.compaction, DEFAULT);
    fs.writeFileSync(fileOf(env), JSON.stringify({ ui: { theme: 'dark' } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.compaction, DEFAULT);
    assert.deepEqual(r.warnings, []);
  });

  test('(+) every window and the pct edges round-trip, merge one level deep, and survive an unrelated patch', async () => {
    const env = fresh('cp2');
    for (const window of [200000, 400000, 1000000, 'model']) {
      assert.deepEqual((await updateSettings({ compaction: { window } }, env)).compaction, { ...DEFAULT, window });
      assert.equal((await loadConfig(env)).config.compaction.window, window);
    }
    for (const pct of [20, 95, 57]) assert.equal((await updateSettings({ compaction: { pct } }, env)).compaction.pct, pct);
    assert.deepEqual((await updateSettings({ compaction: { enabled: false } }, env)).compaction, { enabled: false, pct: 57, window: 'model' }, 'a one-key patch keeps the other two');
    assert.deepEqual((await updateSettings({ permissionMode: 'plan' }, env)).compaction, { enabled: false, pct: 57, window: 'model' });
    assert.deepEqual(JSON.parse(fs.readFileSync(fileOf(env), 'utf8')).compaction, { enabled: false, pct: 57, window: 'model' });
    assert.deepEqual((await updateSettings({ compaction: DEFAULT }, env)).compaction, DEFAULT);
  });

  test('(−) a bad value in config.json falls back to its default with a warning naming the field; the good fields stay', async () => {
    const env = fresh('cp3');
    const cases = [
      ['pct', [19, 96, 0, 100, 80.5, '80', null, [80], NaN]],
      ['window', [100000, 300000, 2000000, '400000', 'Model', 'auto', null, 400000.5, [400000]]],
      ['enabled', ['true', 'false', 0, 1, null, [], {}]],
    ];
    for (const [field, values] of cases) {
      for (const bad of values) {
        fs.writeFileSync(fileOf(env), JSON.stringify({ compaction: { enabled: false, pct: 60, window: 200000, [field]: bad } }));
        const r = await loadConfig(env);
        const want = { enabled: false, pct: 60, window: 200000, [field]: DEFAULT[field] };
        assert.deepEqual(r.config.compaction, want, `${field} ${JSON.stringify(bad)}`);
        assert.ok(r.warnings.some((w) => w.includes(`compaction.${field}`)), `${field} ${JSON.stringify(bad)}`);
      }
    }
    fs.writeFileSync(fileOf(env), JSON.stringify({ compaction: { pct: 70, flag: '--autocompact' } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.compaction, { ...DEFAULT, pct: 70 });
    assert.ok(r.warnings.some((w) => w.includes('unknown key compaction.flag')));
    for (const raw of ['on', 5, null, [80]]) {
      fs.writeFileSync(fileOf(env), JSON.stringify({ compaction: raw }));
      const s = await loadConfig(env);
      assert.deepEqual(s.config.compaction, DEFAULT, JSON.stringify(raw));
      assert.ok(s.warnings.some((w) => w.includes('compaction invalid')), JSON.stringify(raw));
    }
  });

  test('(−) updateSettings and saveConfig refuse a fraction, 19, 96, an unknown window and a non-boolean; the saved value stays', async () => {
    const env = fresh('cp4');
    await updateSettings({ compaction: { enabled: true, pct: 65, window: 1000000 } }, env);
    for (const patch of [
      { compaction: { pct: 80.5 } }, { compaction: { pct: 19 } }, { compaction: { pct: 96 } }, { compaction: { pct: '80' } }, { compaction: { pct: null } },
      { compaction: { window: 300000 } }, { compaction: { window: '400000' } }, { compaction: { window: 'auto' } },
      { compaction: { enabled: 'yes' } }, { compaction: { enabled: 1 } }, { compaction: { cmd: 'x' } }, { compaction: 'on' }, { compaction: null }, { compaction: [] },
    ]) await assert.rejects(updateSettings(patch, env), { code: 'EINVAL' }, JSON.stringify(patch));
    await assert.rejects(saveConfig({ ...defaults(), compaction: { enabled: true, pct: 99, window: 400000 } }, env), { code: 'EINVAL' });
    assert.deepEqual((await loadConfig(env)).config.compaction, { enabled: true, pct: 65, window: 1000000 });
  });
});

describe('attachments (0.5, W2: how long the session window keeps uploaded files)', () => {
  const fileOf = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };

  test('(+) keepDays defaults to 7, also for a config.json written before 0.5, with no warning', async () => {
    const env = fresh('at1');
    assert.deepEqual(defaults().attachments, { keepDays: 7 });
    assert.deepEqual((await loadConfig(env)).config.attachments, { keepDays: 7 });
    fs.writeFileSync(fileOf(env), JSON.stringify({ ui: { theme: 'dark' } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.attachments, { keepDays: 7 });
    assert.deepEqual(r.warnings, []);
  });

  test('(+) 1 and 30 and a value between are kept; they round-trip through updateSettings and survive an unrelated patch', async () => {
    const env = fresh('at2');
    for (const keepDays of [1, 30, 14, 7]) {
      fs.writeFileSync(fileOf(env), JSON.stringify({ attachments: { keepDays } }));
      const r = await loadConfig(env);
      assert.equal(r.config.attachments.keepDays, keepDays);
      assert.deepEqual(r.warnings, []);
    }
    for (const keepDays of [1, 30, 12]) {
      assert.deepEqual((await updateSettings({ attachments: { keepDays } }, env)).attachments, { keepDays });
      assert.equal((await loadConfig(env)).config.attachments.keepDays, keepDays);
    }
    assert.equal((await updateSettings({ permissionMode: 'plan' }, env)).attachments.keepDays, 12);
    assert.deepEqual(JSON.parse(fs.readFileSync(fileOf(env), 'utf8')).attachments, { keepDays: 12 });
  });

  test('(−) 0, 31, a string, a fraction, null, NaN, a list or a negative in config.json is the default with a warning naming the field', async () => {
    const env = fresh('at3');
    for (const bad of [0, 31, 100, -1, '7', 7.5, null, [7], {}, true]) {
      fs.writeFileSync(fileOf(env), JSON.stringify({ attachments: { keepDays: bad } }));
      const r = await loadConfig(env);
      assert.equal(r.config.attachments.keepDays, 7, JSON.stringify(bad));
      assert.ok(r.warnings.some((w) => w.includes('attachments.keepDays')), JSON.stringify(bad));
    }
    fs.writeFileSync(fileOf(env), '{"attachments":{"keepDays":NaN}}'); // not JSON at all: the whole file falls back
    assert.equal((await loadConfig(env)).config.attachments.keepDays, 7);
  });

  test('(−) an unknown key in the group is dropped with a warning; a group that is not an object is the default', async () => {
    const env = fresh('at4');
    fs.writeFileSync(fileOf(env), JSON.stringify({ attachments: { keepDays: 3, dir: '/elsewhere' } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.attachments, { keepDays: 3 });
    assert.ok(r.warnings.some((w) => w.includes('unknown key attachments.dir')));
    for (const raw of ['7', 7, null, [7]]) {
      fs.writeFileSync(fileOf(env), JSON.stringify({ attachments: raw }));
      const s = await loadConfig(env);
      assert.deepEqual(s.config.attachments, { keepDays: 7 }, JSON.stringify(raw));
      assert.ok(s.warnings.some((w) => w.includes('attachments invalid')), JSON.stringify(raw));
    }
  });

  test('(−) updateSettings and saveConfig refuse 0, 31, a string, a fraction, null and an unknown key; the saved value stays', async () => {
    const env = fresh('at5');
    await updateSettings({ attachments: { keepDays: 20 } }, env);
    for (const patch of [
      { attachments: { keepDays: 0 } }, { attachments: { keepDays: 31 } }, { attachments: { keepDays: '7' } }, { attachments: { keepDays: 7.5 } },
      { attachments: { keepDays: null } }, { attachments: { keepDays: NaN } }, { attachments: { dir: '/x' } }, { attachments: 'on' }, { attachments: null }, { attachments: [] },
    ]) await assert.rejects(updateSettings(patch, env), { code: 'EINVAL' }, JSON.stringify(patch));
    await assert.rejects(saveConfig({ ...defaults(), attachments: { keepDays: 99 } }, env), { code: 'EINVAL' });
    assert.deepEqual((await loadConfig(env)).config.attachments, { keepDays: 20 });
  });
});

describe('fit (0.5.4, P2: the Fit mode setting)', () => {
  const fileOf = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };
  const MODES = ['auto', 'fill', 'terminal', 'off'];

  // M-1
  test('(+) M-1: fit defaults to { mode: "auto" }, also for a config.json written before 0.5.3 and for one with only fit {}, with no warning', async () => {
    const env = fresh('ft1');
    assert.deepEqual(defaults().fit, { mode: 'auto' });
    assert.deepEqual((await loadConfig(env)).config.fit, { mode: 'auto' });
    for (const raw of [{ ui: { theme: 'dark' } }, { fit: {} }]) {
      fs.writeFileSync(fileOf(env), JSON.stringify(raw));
      const r = await loadConfig(env);
      assert.deepEqual(r.config.fit, { mode: 'auto' }, JSON.stringify(raw));
      assert.deepEqual(r.warnings, [], JSON.stringify(raw));
    }
  });

  // M-2
  test('(+) M-2: each of the four modes round-trips through updateSettings and loadConfig, is written to config.json, and survives an unrelated patch', async () => {
    const env = fresh('ft2');
    for (const mode of [...MODES, 'terminal', 'auto']) {
      assert.deepEqual((await updateSettings({ fit: { mode } }, env)).fit, { mode }, mode);
      const r = await loadConfig(env);
      assert.deepEqual([r.config.fit, r.warnings], [{ mode }, []], mode);
      assert.deepEqual(JSON.parse(fs.readFileSync(fileOf(env), 'utf8')).fit, { mode }, mode);
    }
    await updateSettings({ fit: { mode: 'fill' } }, env);
    assert.deepEqual((await updateSettings({ permissionMode: 'plan' }, env)).fit, { mode: 'fill' }, 'an unrelated patch keeps the mode');
    assert.equal((await loadConfig(env)).config.permissionMode, 'plan');
    for (const mode of MODES) {
      fs.writeFileSync(fileOf(env), JSON.stringify({ fit: { mode } }));
      assert.deepEqual((await loadConfig(env)).config.fit, { mode }, `read from a hand-written file: ${mode}`);
    }
  });

  // M-3
  test('(\u2212) M-3: an unknown mode, a fit that is not an object and an unknown inner key in config.json fall back to auto / are dropped, each with a warning', async () => {
    const env = fresh('ft3');
    for (const bad of ['max', 'FILL', 'Fill', ' fill', 'fill ', '', null, 1, true, [], ['fill'], {}]) {
      fs.writeFileSync(fileOf(env), JSON.stringify({ fit: { mode: bad } }));
      const r = await loadConfig(env);
      assert.deepEqual(r.config.fit, { mode: 'auto' }, JSON.stringify(bad));
      assert.ok(r.warnings.some((x) => x.includes('fit.mode invalid')), JSON.stringify(bad));
    }
    for (const raw of ['auto', 'fill', 5, null, ['fill'], true]) {
      fs.writeFileSync(fileOf(env), JSON.stringify({ fit: raw }));
      const r = await loadConfig(env);
      assert.deepEqual(r.config.fit, { mode: 'auto' }, JSON.stringify(raw));
      assert.ok(r.warnings.some((x) => x.includes('fit invalid')), JSON.stringify(raw));
    }
    fs.writeFileSync(fileOf(env), JSON.stringify({ fit: { mode: 'terminal', extra: 'x' } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.fit, { mode: 'terminal' }, 'the good key stays, the unknown one is dropped');
    assert.ok(r.warnings.some((x) => x.includes('unknown key fit.extra')));
  });

  test('(\u2212) M-3b: updateSettings and saveConfig refuse an unknown mode, a non-string, an unknown inner key and a non-object; the saved mode stays', async () => {
    const env = fresh('ft4');
    await updateSettings({ fit: { mode: 'terminal' } }, env);
    for (const patch of [
      { fit: { mode: 'max' } }, { fit: { mode: 'FILL' } }, { fit: { mode: '' } }, { fit: { mode: null } }, { fit: { mode: 1 } }, { fit: { mode: ['off'] } },
      { fit: { mode: 'fill', extra: 1 } }, { fit: { extra: 1 } }, { fit: 'fill' }, { fit: null }, { fit: [] },
    ]) await assert.rejects(updateSettings(patch, env), { code: 'EINVAL' }, JSON.stringify(patch));
    await assert.rejects(saveConfig({ ...defaults(), fit: { mode: 'max' } }, env), { code: 'EINVAL' });
    assert.deepEqual((await loadConfig(env)).config.fit, { mode: 'terminal' });
  });
});

// 0.6.0 (PS, P2a): plugin and skill states at two levels, Settings (`defaults`) and a project (`perProject[key]`). The new exports are
// read through the module namespaces, so each test fails by its own name until its code exists. Synthetic names only.
describe('plugin and skill states at two levels (0.6.0, PS, P2a)', () => {
  const KEY = '0123456789abcdef';
  const P1 = 'alpha@demo-market';
  const P2 = 'beta@demo-market';
  const P3 = 'Gamma@other-market';
  const P4 = 'delta@demo-market';
  const S1 = 'lint-fix';
  const S2 = 'write-docs';
  const S3 = 'review';
  const NO_MODELS = { orchestrator: null, reasoner: null, builder: null, scout: null };
  const NO_ITEMS = { permissionMode: null, panePlacement: null, maxAgents: null };
  const FULL = "nika's settings file is full (256 KB). Remove some plugin or skill choices.";
  const cfgFile = (env) => { fs.mkdirSync(configDir(env), { recursive: true, mode: 0o700 }); return path.join(configDir(env), 'config.json'); };
  const project = async (env, name = 'repo') => {
    const dir = path.join(root, env.NIKA_CONFIG_DIR.split(path.sep).at(-2), name);
    fs.mkdirSync(dir, { recursive: true });
    return addProject(dir, env);
  };
  const disk = (env) => JSON.parse(fs.readFileSync(cfgFile(env), 'utf8'));
  const mapOf = (n, name, state = 'on') => Object.fromEntries(Array.from({ length: n }, (_, i) => [name(i), state]));
  const plugin = (i) => `p${i}@demo-market`;
  const skill = (i) => `s${i}`;

  /**
   * A valid copy of `base` whose config.json text (pretty JSON plus the final newline, as nika writes it) is exactly `bytes` long. It
   * fills the Settings maps and three other projects' maps with long names, then sets the length of the last name so the size comes
   * out exact.
   */
  function configOfSize(bytes, base = defaults()) {
    const cfg = structuredClone(base);
    cfg.defaults = { plugins: {}, skills: {} };
    const maps = [['plugin', cfg.defaults.plugins], ['skill', cfg.defaults.skills]];
    for (const k of ['aaaaaaaaaaaaaaaa', 'bbbbbbbbbbbbbbbb', 'cccccccccccccccc']) {
      cfg.perProject[k] = { plugins: {}, skills: {} };
      maps.push(['plugin', cfg.perProject[k].plugins], ['skill', cfg.perProject[k].skills]);
    }
    const size = () => Buffer.byteLength(`${JSON.stringify(cfg, null, 2)}\n`);
    let n = 0;
    const nameOf = (kind, len) => {
      const id = String(n++).padStart(5, '0');
      return kind === 'plugin' ? `${id.padEnd(len, 'p')}@${'m'.repeat(100)}` : id.padEnd(len, 's');
    };
    const room = () => maps.find(([, m]) => Object.keys(m).length < 200);
    const add = (len) => { const [kind, m] = room(); m[nameOf(kind, len)] = 'on'; };
    while (size() < bytes - 5000) for (let i = 0; i < 20; i++) add(100);
    while (size() < bytes - 400) add(100);
    for (;;) {
      const [kind, m] = room();
      const name = nameOf(kind, 5);
      m[name] = 'on';
      const need = bytes - size();
      assert.ok(need >= 0, 'configOfSize overshot');
      delete m[name];
      if (need <= 95) { m[nameOf(kind, 5 + need)] = 'on'; break; }
      m[nameOf(kind, 100)] = 'on';
    }
    assert.equal(size(), bytes, 'the helper built the size it was asked for');
    assert.ok(maps.every(([, m]) => Object.keys(m).length > 0), 'no map is left empty (an empty map would not load back)');
    return cfg;
  }

  test('(+) ids: SKILL_NAME is COMMAND_NAME without the colon; SKILL_STATES and PLUGIN_STATES are Claude\'s values', () => {
    for (const ok of ['a', 'Z', '7', S1, 'A.b_c-1', 'constructor', 'a'.repeat(100)]) assert.ok(ids.SKILL_NAME.test(ok), ok);
    for (const no of ['', '__proto__', '_a', '-a', '.a', ':x', 'demo:lint', 'a b', 'a/b', 'a'.repeat(101), 'a\n', '\u00e9t\u00e9']) assert.ok(!ids.SKILL_NAME.test(no), JSON.stringify(no));
    assert.deepEqual(ids.SKILL_STATES, ['on', 'name-only', 'user-invocable-only', 'off']);
    assert.deepEqual(ids.PLUGIN_STATES, ['on', 'off']);
  });

  test('(+) defaults round-trips On and Off and the four skill values; the default is two empty maps', async () => {
    assert.deepEqual(defaults().defaults, { plugins: {}, skills: {} });
    const env = fresh('ps1');
    assert.deepEqual((await loadConfig(env)).config.defaults, { plugins: {}, skills: {} });
    const want = { plugins: { [P1]: 'on', [P2]: 'off' }, skills: { [S1]: 'on', [S2]: 'name-only', [S3]: 'user-invocable-only', x: 'off' } };
    fs.writeFileSync(cfgFile(env), JSON.stringify({ defaults: want }));
    const r = await loadConfig(env);
    assert.deepEqual([r.config.defaults, r.warnings], [want, []]);
    await saveConfig(r.config, env);
    assert.deepEqual(disk(env).defaults, want);
    assert.deepEqual((await loadConfig(env)).config.defaults, want);
  });

  test('(+) migration: a 0.3.4 plugins array becomes { id: "on" }, so does the legacy plugins.perProject, and the next save writes the map', async () => {
    const env = fresh('ps2');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ perProject: { [KEY]: { plugins: [P1, P2, P1], maxAgents: 2 }, fedcba9876543210: { plugins: [] } } }));
    let r = await loadConfig(env);
    assert.deepEqual([r.config.perProject, r.warnings], [{ [KEY]: { plugins: { [P1]: 'on', [P2]: 'on' }, maxAgents: 2 } }, []]);
    await updateSettings({ permissionMode: 'plan' }, env);
    assert.deepEqual(disk(env).perProject, { [KEY]: { plugins: { [P1]: 'on', [P2]: 'on' }, maxAgents: 2 } });
    const legacy = fresh('ps2b');
    fs.writeFileSync(cfgFile(legacy), JSON.stringify({ plugins: { perProject: { [KEY]: [P3] } } }));
    r = await loadConfig(legacy);
    assert.deepEqual([r.config.perProject, r.warnings], [{ [KEY]: { plugins: { [P3]: 'on' } } }, []]);
    await updateSettings({ permissionMode: 'plan' }, legacy);
    assert.deepEqual([disk(legacy).perProject, 'plugins' in disk(legacy)], [{ [KEY]: { plugins: { [P3]: 'on' } } }, false]);
  });

  test('(\u2212) migration: a bad 0.3.4 array is dropped with today\'s warning; the other keys of the entry stay', async () => {
    const env = fresh('ps3');
    fs.writeFileSync(cfgFile(env), JSON.stringify({ perProject: {
      [KEY]: { plugins: [P1, 'bad plugin'], maxAgents: 2 },
      fedcba9876543210: { plugins: Array.from({ length: 201 }, (_, i) => plugin(i)), permissionMode: 'plan' },
    } }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.perProject, { [KEY]: { maxAgents: 2 }, fedcba9876543210: { permissionMode: 'plan' } });
    assert.deepEqual(r.warnings, [`perProject.${KEY}.plugins invalid, dropped`, 'perProject.fedcba9876543210.plugins invalid, dropped']);
  });

  test('(+) setItemState at Settings: set, change, null removes; the answer is the two Settings maps', async () => {
    const env = fresh('ps4');
    assert.deepEqual(await store.setItemState('settings', null, 'plugin', P1, 'on', env), { plugins: { [P1]: 'on' }, skills: {} });
    assert.deepEqual(await store.setItemState('settings', null, 'plugin', P1, 'off', env), { plugins: { [P1]: 'off' }, skills: {} });
    for (const st of ['on', 'name-only', 'user-invocable-only', 'off']) {
      assert.deepEqual(await store.setItemState('settings', null, 'skill', S1, st, env), { plugins: { [P1]: 'off' }, skills: { [S1]: st } }, st);
    }
    assert.deepEqual(disk(env).defaults, { plugins: { [P1]: 'off' }, skills: { [S1]: 'off' } });
    assert.equal(fs.statSync(cfgFile(env)).mode & 0o777, 0o600);
    assert.deepEqual(await store.setItemState('settings', null, 'plugin', P1, null, env), { plugins: {}, skills: { [S1]: 'off' } });
    assert.deepEqual(await store.setItemState('settings', null, 'skill', S1, null, env), { plugins: {}, skills: {} });
    assert.deepEqual(await store.setItemState('settings', null, 'skill', S2, null, env), { plugins: {}, skills: {} }, 'removing an unset item is a no-op');
    assert.deepEqual((await loadConfig(env)).config.defaults, { plugins: {}, skills: {} });
  });

  test('(+) setItemState at a project: its entry is created on the first item, other keys stay, null removes, an empty map or entry is not kept', async () => {
    const env = fresh('ps5');
    const p = await project(env);
    assert.deepEqual(disk(env).perProject, {});
    assert.deepEqual(await store.setItemState('project', p.key, 'skill', S1, 'name-only', env), { plugins: {}, skills: { [S1]: 'name-only' } });
    assert.deepEqual(disk(env).perProject, { [p.key]: { skills: { [S1]: 'name-only' } } }, 'the entry is created on its first item');
    await updateProjectConfig(p.key, { maxAgents: 2 }, env);
    assert.deepEqual(await store.setItemState('project', p.key, 'plugin', P1, 'on', env), { plugins: { [P1]: 'on' }, skills: { [S1]: 'name-only' } });
    assert.deepEqual(await store.setItemState('project', p.key, 'plugin', P1, 'off', env), { plugins: { [P1]: 'off' }, skills: { [S1]: 'name-only' } });
    assert.deepEqual(await getProjectConfig(p.key, env), { plugins: { [P1]: 'off' }, skills: { [S1]: 'name-only' }, models: NO_MODELS, ...NO_ITEMS, maxAgents: 2 });
    assert.deepEqual(disk(env).defaults, { plugins: {}, skills: {} }, 'a project item never touches Settings');
    assert.deepEqual(await store.setItemState('project', p.key, 'skill', S1, null, env), { plugins: { [P1]: 'off' }, skills: {} });
    assert.deepEqual(disk(env).perProject, { [p.key]: { plugins: { [P1]: 'off' }, maxAgents: 2 } }, 'an empty skills map is not kept');
    assert.deepEqual(await store.setItemState('project', p.key, 'plugin', P1, null, env), { plugins: {}, skills: {} });
    assert.deepEqual(disk(env).perProject, { [p.key]: { maxAgents: 2 } });
    await updateProjectConfig(p.key, { maxAgents: null }, env);
    assert.deepEqual(disk(env).perProject, {}, 'an empty entry is not kept');
  });

  test('(\u2212) setItemState refuses a bad level, key, kind, name or state (EINVAL, with EKIND, ENAME or ESTATE) and writes nothing', async () => {
    const env = fresh('ps6');
    const p = await project(env);
    const before = fs.readFileSync(cfgFile(env));
    for (const [level, key] of [['global', null], ['Settings', null], [null, null], ['settings', p.key], ['project', null], ['project', 'BAD'], ['project', '__proto__']]) {
      await assert.rejects(store.setItemState(level, key, 'plugin', P1, 'on', env), { code: 'EINVAL' }, `${level} ${key}`);
    }
    await assert.rejects(store.setItemState('project', KEY, 'plugin', P1, 'on', env), { code: 'ENOENT' }, 'not a registered project');
    const cases = [
      ['plugins', P1, 'on', 'EKIND'], ['Plugin', P1, 'on', 'EKIND'], [null, P1, 'on', 'EKIND'], ['__proto__', P1, 'on', 'EKIND'],
      ['plugin', '__proto__', 'on', 'ENAME'], ['skill', '__proto__', 'on', 'ENAME'], ['plugin', 'a@', 'on', 'ENAME'], ['plugin', 'no-marketplace', 'on', 'ENAME'],
      ['skill', ':x', 'on', 'ENAME'], ['skill', 'demo:lint', 'on', 'ENAME'], ['skill', 'a'.repeat(101), 'on', 'ENAME'], ['skill', P1, 'on', 'ENAME'], ['plugin', 5, 'on', 'ENAME'],
      ['plugin', P1, 'name-only', 'ESTATE'], ['plugin', P1, 'user-invocable-only', 'ESTATE'], ['skill', S1, 'bypass', 'ESTATE'], ['plugin', P1, 'ON', 'ESTATE'],
      ['skill', S1, undefined, 'ESTATE'], ['skill', S1, true, 'ESTATE'], ['skill', S1, '', 'ESTATE'], ['skill', S1, 'toString', 'ESTATE'],
    ];
    for (const [kind, name, state, code] of cases) {
      for (const [level, key] of [['settings', null], ['project', p.key]]) {
        await assert.rejects(store.setItemState(level, key, kind, name, state, env), (e) => e.code === 'EINVAL' && e.detail === code, `${level} ${kind} ${String(name).slice(0, 20)} ${state}`);
      }
    }
    assert.deepEqual(fs.readFileSync(cfgFile(env)), before, 'nothing written');
  });

  test('(\u2212) setItemState: a new item in a map of 200 is ECOUNT and nothing is written; an item already there can change or go, the other map is not full', async () => {
    const env = fresh('ps7');
    const p = await project(env);
    const { config } = await loadConfig(env);
    config.defaults = { plugins: {}, skills: mapOf(200, skill) };
    config.perProject[p.key] = { plugins: mapOf(200, plugin) };
    await saveConfig(config, env);
    const before = fs.readFileSync(cfgFile(env));
    for (const name of ['one-more', 'toString', 'valueOf']) { // names Object.prototype has count as new (constructor is refused as a name, 0.6.0)
      await assert.rejects(store.setItemState('settings', null, 'skill', name, 'on', env), { code: 'ECOUNT' }, name);
    }
    await assert.rejects(store.setItemState('project', p.key, 'plugin', 'more@demo-market', 'on', env), { code: 'ECOUNT' });
    assert.deepEqual(fs.readFileSync(cfgFile(env)), before, 'nothing written');
    assert.equal((await store.setItemState('settings', null, 'skill', skill(0), 'off', env)).skills[skill(0)], 'off');
    assert.equal(Object.keys((await store.setItemState('settings', null, 'plugin', P1, 'on', env)).plugins).length, 1, 'the plugins map is not full');
    assert.equal(Object.keys((await store.setItemState('project', p.key, 'plugin', plugin(0), null, env)).plugins).length, 199);
    assert.equal(Object.keys((await store.setItemState('project', p.key, 'plugin', 'more@demo-market', 'on', env)).plugins).length, 200);
    assert.deepEqual((await store.setItemState('project', p.key, 'skill', S1, 'on', env)).skills, { [S1]: 'on' });
  });

  test('(+) effectivePlugins and effectiveSkills: the project wins per item, the default fills in, unset is absent, from says where; sortIds order', () => {
    const cfg = {
      ...defaults(),
      defaults: { plugins: { [P2]: 'on', [P1]: 'off', [P3]: 'on' }, skills: { [S2]: 'off', [S1]: 'name-only' } },
      perProject: { [KEY]: { plugins: { [P4]: 'off', [P1]: 'on' }, skills: { [S2]: 'user-invocable-only', zeta: 'on', Beta: 'off' } } },
    };
    const before = JSON.stringify(cfg);
    const plugins = store.effectivePlugins(cfg, KEY);
    assert.deepEqual(plugins, {
      [P1]: { state: 'on', from: 'project' }, [P2]: { state: 'on', from: 'settings' }, [P3]: { state: 'on', from: 'settings' }, [P4]: { state: 'off', from: 'project' },
    });
    assert.deepEqual(Object.keys(plugins), sortIds([P3, P4, P2, P1]));
    assert.deepEqual(Object.keys(plugins), [P1, P2, P4, P3]);
    const skills = store.effectiveSkills(cfg, KEY);
    assert.deepEqual(skills, {
      Beta: { state: 'off', from: 'project' }, [S1]: { state: 'name-only', from: 'settings' }, [S2]: { state: 'user-invocable-only', from: 'project' }, zeta: { state: 'on', from: 'project' },
    });
    assert.deepEqual(Object.keys(skills), sortIds(['zeta', S2, S1, 'Beta']));
    assert.deepEqual(store.effectivePlugins(cfg, 'fedcba9876543210'), { [P1]: { state: 'off', from: 'settings' }, [P2]: { state: 'on', from: 'settings' }, [P3]: { state: 'on', from: 'settings' } }, 'a project with no entry gets the defaults');
    assert.deepEqual(store.effectiveSkills(cfg, 'fedcba9876543210'), { [S1]: { state: 'name-only', from: 'settings' }, [S2]: { state: 'off', from: 'settings' } });
    assert.deepEqual([store.effectivePlugins(defaults(), KEY), store.effectiveSkills(defaults(), KEY)], [{}, {}], 'nothing set: nothing in the answer');
    plugins[P1].state = 'off';
    assert.equal(JSON.stringify(cfg), before, 'pure: the config is untouched, also when the answer is changed');
    assert.equal(store.effectivePlugins(cfg, KEY)[P1].state, 'on');
  });

  test('(\u2212) validation on load: a map that is not an object or holds more than 200 entries, and each bad entry, are dropped with warnings; the rest stays', async () => {
    const env = fresh('ps8');
    const text = JSON.stringify({
      permissionMode: 'plan',
      defaults: { plugins: { [P1]: 'on', 'bad name@demo-market': 'on', [P2]: 'name-only', [P3]: 'ON', [P4]: null }, skills: [S1] },
      perProject: {
        [KEY]: { plugins: { [P1]: 'off' }, skills: { [S1]: 'on', ':x': 'on', [S2]: 'bypass', [S3]: 'user-invocable-only' }, maxAgents: 2 },
        fedcba9876543210: { skills: mapOf(201, skill), plugins: { [P1]: 'on' } },
        '0000000000000000': { plugins: 'on', skills: null },
        '1111111111111111': { plugins: {}, skills: {}, permissionMode: 'auto' },
      },
    }).replace('"lint-fix":"on"', '"lint-fix":"on","__proto__":"on"');
    fs.writeFileSync(cfgFile(env), text);
    const r = await loadConfig(env);
    assert.equal(r.config.permissionMode, 'plan');
    assert.deepEqual(r.config.defaults, { plugins: { [P1]: 'on' }, skills: {} });
    assert.deepEqual(r.config.perProject, {
      [KEY]: { plugins: { [P1]: 'off' }, skills: { [S1]: 'on', [S3]: 'user-invocable-only' }, maxAgents: 2 },
      fedcba9876543210: { plugins: { [P1]: 'on' } },
      '1111111111111111': { permissionMode: 'auto' },
    });
    assert.equal(Object.getPrototypeOf(r.config.perProject[KEY].skills), Object.prototype);
    assert.deepEqual(r.warnings.sort(), [
      'defaults.plugins.Gamma@other-market invalid, dropped', 'defaults.plugins.bad name@demo-market invalid, dropped',
      'defaults.plugins.beta@demo-market invalid, dropped', 'defaults.plugins.delta@demo-market invalid, dropped', 'defaults.skills invalid, default used',
      `perProject.${KEY}.skills.:x invalid, dropped`, `perProject.${KEY}.skills.__proto__ invalid, dropped`, `perProject.${KEY}.skills.write-docs invalid, dropped`,
      'perProject.0000000000000000.plugins invalid, dropped', 'perProject.0000000000000000.skills invalid, dropped',
      'perProject.fedcba9876543210.skills invalid, dropped',
    ].sort());
    for (const bad of ['x', 5, null, []]) {
      fs.writeFileSync(cfgFile(env), JSON.stringify({ defaults: bad, permissionMode: 'auto' }));
      const b = await loadConfig(env);
      assert.deepEqual([b.config.defaults, b.config.permissionMode, b.warnings], [{ plugins: {}, skills: {} }, 'auto', ['defaults invalid, default used']], JSON.stringify(bad));
    }
  });

  test('(+) a config.json of exactly 256 KB (with its newline) is written and loads back whole', async () => {
    const env = fresh('ps9');
    const cfg = configOfSize(256 * 1024);
    const file = await saveConfig(cfg, env);
    assert.equal(fs.statSync(file).size, 256 * 1024);
    const r = await loadConfig(env);
    assert.deepEqual([r.config, r.warnings], [cfg, []]);
  });

  test('(\u2212) one byte more is EFBIG with the config-full message and the file stays as it was; a setItemState that would pass 256 KB too', async () => {
    const env = fresh('ps10');
    const p = await project(env);
    const before = fs.readFileSync(cfgFile(env));
    await assert.rejects(saveConfig(configOfSize(256 * 1024 + 1), env), (e) => e.code === 'EFBIG' && e.configFull === true && e.message === FULL);
    assert.deepEqual(fs.readFileSync(cfgFile(env)), before, 'the file is unchanged');
    assert.deepEqual(fs.readdirSync(configDir(env)), ['config.json'], 'no temp file left behind');
    await saveConfig(configOfSize(256 * 1024 - 10, (await loadConfig(env)).config), env);
    const kept = fs.readFileSync(cfgFile(env));
    assert.equal(kept.length, 256 * 1024 - 10);
    const first = Object.keys((await loadConfig(env)).config.defaults.skills)[0];
    await assert.rejects(store.setItemState('project', p.key, 'skill', 'a'.repeat(100), 'user-invocable-only', env), (e) => e.code === 'EFBIG' && e.configFull === true && e.message === FULL);
    await assert.rejects(store.setItemState('settings', null, 'skill', first, 'user-invocable-only', env), (e) => e.code === 'EFBIG' && e.configFull === true, 'a longer state of an item already there');
    assert.deepEqual(fs.readFileSync(cfgFile(env)), kept, 'the file is unchanged');
    const smaller = await store.setItemState('settings', null, 'skill', first, null, env);
    assert.equal(Object.keys(smaller.skills).length, 199, 'a change that makes the file smaller still saves');
  });

  test('(\u2212) updateSettings({ defaults }) and updateProjectConfig(key, { plugins } or { skills }) are EINVAL: items are saved one at a time', async () => {
    const env = fresh('ps11');
    const p = await project(env);
    await store.setItemState('settings', null, 'plugin', P1, 'on', env);
    await store.setItemState('project', p.key, 'plugin', P2, 'on', env);
    const before = fs.readFileSync(cfgFile(env));
    for (const patch of [{ defaults: { plugins: { [P2]: 'on' } } }, { defaults: {} }, { defaults: null }, { defaults: { plugins: { [P2]: 'on' } }, permissionMode: 'plan' }]) {
      await assert.rejects(updateSettings(patch, env), (e) => e.code === 'EINVAL' && e.message === 'plugin and skill defaults are saved one at a time', JSON.stringify(patch));
    }
    for (const patch of [{ plugins: [P1] }, { plugins: { [P1]: 'on' } }, { plugins: [] }, { skills: { [S1]: 'on' } }, { skills: {} }]) {
      await assert.rejects(updateProjectConfig(p.key, patch, env), (e) => e.code === 'EINVAL' && e.message === 'plugins and skills are saved one at a time', JSON.stringify(patch));
    }
    assert.deepEqual(fs.readFileSync(cfgFile(env)), before, 'nothing written');
  });

  // 0.6.0 (PS, P2a): a name that is an Object.prototype key would make Apply refuse the whole settings.local.json
  test('(\u2212) setItemState refuses the skill names constructor, prototype and __proto__ (EINVAL ENAME) at both levels, for a state and for null; nothing is written', async () => {
    const env = fresh('ps-r1a');
    const p = await project(env);
    const before = fs.readFileSync(cfgFile(env));
    for (const name of ['constructor', 'prototype', '__proto__']) {
      for (const [level, key] of [['settings', null], ['project', p.key]]) {
        for (const state of ['off', 'on', null]) {
          await assert.rejects(store.setItemState(level, key, 'skill', name, state, env), (e) => e.code === 'EINVAL' && e.detail === 'ENAME', `${level} ${name} ${state}`);
        }
      }
    }
    assert.deepEqual(fs.readFileSync(cfgFile(env)), before, 'nothing written');
    assert.deepEqual(await store.setItemState('project', p.key, 'skill', 'Constructor', 'off', env), { plugins: {}, skills: { Constructor: 'off' } }, 'only the exact names');
  });

  test('(\u2212) on load, a skill state named constructor or prototype is dropped with a warning, at Settings and at a project; the other states stay', async () => {
    const env = fresh('ps-r1b');
    fs.writeFileSync(cfgFile(env), JSON.stringify({
      defaults: { plugins: { [P1]: 'on' }, skills: { constructor: 'off', [S1]: 'on' } },
      perProject: { [KEY]: { skills: { prototype: 'name-only', [S2]: 'off', constructor: 'on' } } },
    }));
    const r = await loadConfig(env);
    assert.deepEqual(r.config.defaults, { plugins: { [P1]: 'on' }, skills: { [S1]: 'on' } });
    assert.deepEqual(r.config.perProject, { [KEY]: { skills: { [S2]: 'off' } } });
    assert.deepEqual(r.warnings.sort(), ['defaults.skills.constructor invalid, dropped', `perProject.${KEY}.skills.constructor invalid, dropped`, `perProject.${KEY}.skills.prototype invalid, dropped`].sort());
  });
});
