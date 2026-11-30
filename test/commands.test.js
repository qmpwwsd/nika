import { test, describe, after, mock } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { listCommands, orderCommands, parseFrontmatter } from '../src/collect/commands.js';
import * as collect from '../src/collect/commands.js';
import { BUILTIN_COMMANDS } from '../src/commands-builtin.js';

// Synthetic fixtures only (rules/project-rules.md section 7).
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'nika-commands-'));
after(() => fs.rmSync(root, { recursive: true, force: true }));

let n = 0;
/** A fresh fake machine: claude config dir and project dir. */
function machine() {
  const base = path.join(root, `m${n += 1}`);
  return { base, claudeDir: path.join(base, 'claude'), projectDir: path.join(base, 'project') };
}

function write(file, content) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
}

/** A markdown file with a frontmatter block built from `fields`. */
function doc(fields, body = 'Body text.') {
  const lines = Object.entries(fields).map(([k, v]) => `${k}: ${v}`);
  return `---\n${lines.join('\n')}\n---\n${body}\n`;
}

const command = (dir, name, fields = {}) => write(path.join(dir, 'commands', `${name}.md`), doc(fields));
const skill = (dir, folder, fields = {}) => write(path.join(dir, 'skills', folder, 'SKILL.md'), doc(fields));

/** Registers plugins as `{ key: installPathOrRecords }` in installed_plugins.json. */
function registerPlugins(claudeDir, plugins) {
  const out = {};
  for (const [key, v] of Object.entries(plugins)) out[key] = Array.isArray(v) ? v : [{ scope: 'user', installPath: v, version: '1.0.0' }];
  write(path.join(claudeDir, 'plugins', 'installed_plugins.json'), JSON.stringify({ version: 2, plugins: out }));
}

const cacheDir = (claudeDir, ...p) => path.join(claudeDir, 'plugins', 'cache', ...p);

let clock = 0;
/** Each call gets its own `now`, 1 minute apart, so the 10 s cache never serves another test's result. */
const list = (m, { project = false, applied, now = (clock += 60_000) } = {}) =>
  listCommands({ claudeDir: m.claudeDir, projectDir: project ? m.projectDir : undefined, applied, now });

/** True when both answers hold the very same entry objects (in any order): the cached scan was reused, not repeated. */
const sameScan = (a, b) => {
  const in_b = new Set(b);
  return a.length === b.length && a.every((e) => in_b.has(e));
};
const BUILTIN_NAMES = BUILTIN_COMMANDS.map((c) => c.name);

const nonBuiltin = (entries) => entries.filter((e) => e.source !== 'builtin');
const names = (entries) => entries.map((e) => e.name);

describe('parseFrontmatter', () => {
  test('(+) reads key: value scalars between the leading --- and the next ---, quotes stripped', () => {
    const text = '---\nname: demo\ndescription: "Say \'hi\' to: everyone"\nargument-hint: \'[who]\'\nempty:\nuser-invocable: false\n---\nname: not-this\n';
    assert.deepEqual(parseFrontmatter(text), {
      name: 'demo', description: 'Say \'hi\' to: everyone', 'argument-hint': '[who]', empty: '', 'user-invocable': 'false',
    });
  });

  test('(+) CRLF line endings work', () => {
    assert.deepEqual(parseFrontmatter('---\r\nname: demo\r\ndescription: text\r\n---\r\nbody\r\n'), { name: 'demo', description: 'text' });
  });

  test('(+) a description written as a folded or literal block joins its indented lines with one space', () => {
    for (const header of ['>', '>-', '|', '|-']) {
      const text = `---\ndescription: ${header}\n  first line\n\n    second  line\n\tthird\nname: demo\n---\nbody\n`;
      assert.deepEqual(parseFrontmatter(text), { description: 'first line second  line third', name: 'demo' }, header);
    }
    assert.deepEqual(parseFrontmatter('---\nname: demo\ndescription: |\n  last one\n---\n'), { name: 'demo', description: 'last one' });
  });

  test('(−) a block header on any other key gives an empty value, and its lines are ignored', () => {
    assert.deepEqual(parseFrontmatter('---\nargument-hint: >\n  [text]\nname: |-\n  other\ndescription: ok\n---\n'), { 'argument-hint': '', name: '', description: 'ok' });
  });

  test('(−) no leading --- gives {}', () => {
    for (const text of ['', 'name: demo\n', '\n---\nname: demo\n---\n', ' ---\nname: demo\n---\n', '# Title\n---\nname: demo\n---\n', '--- x\nname: demo\n---\n']) {
      assert.deepEqual(parseFrontmatter(text), {}, JSON.stringify(text));
    }
  });

  test('(−) a frontmatter block that is never closed gives null (the caller skips the file)', () => {
    assert.equal(parseFrontmatter('---\nname: demo\ndescription: text\n'), null);
    assert.equal(parseFrontmatter('---\n'), null);
    assert.equal(parseFrontmatter('---'), null);
  });

  test('(−) indented lines, list items, comments and lines without a key are ignored', () => {
    const text = '---\nname: demo\n  nested: x\n- item\n# comment\njust words\nkey:value\n1bad: x\n---\n';
    assert.deepEqual(parseFrontmatter(text), { name: 'demo' });
  });

  test('(−) a __proto__ key becomes an own property and pollutes nothing', () => {
    const fm = parseFrontmatter('---\n__proto__: polluted\nname: demo\n---\n');
    assert.equal({}.polluted, undefined);
    assert.equal(Object.getPrototypeOf(fm), Object.prototype);
    assert.equal(fm.name, 'demo');
  });

  test('(−) non-string input gives {}', () => {
    for (const v of [undefined, null, 42, {}, []]) assert.deepEqual(parseFrontmatter(v), {});
  });
});

describe('listCommands', () => {
  test('(+) user, project and plugin commands and skills are listed with their source', async () => {
    const m = machine();
    command(m.claudeDir, 'ship', { description: 'Ship it', 'argument-hint': '[branch]' });
    skill(m.claudeDir, 'tidy', { description: 'Tidy up' });
    command(path.join(m.projectDir, '.claude'), 'lint', { description: 'Lint the project' });
    skill(path.join(m.projectDir, '.claude'), 'review', { name: 'review-pr', description: 'Review a PR' });
    const install = cacheDir(m.claudeDir, 'market-one', 'demo', '1.0.0');
    command(install, 'fmt', { description: 'Format files' });
    skill(install, 'audit', { description: 'Audit things' });
    registerPlugins(m.claudeDir, { 'demo@market-one': install });

    const got = nonBuiltin(await list(m, { project: true }));
    assert.deepEqual(got, [
      { name: 'review-pr', description: 'Review a PR', argHint: '', source: 'project' },
      { name: 'lint', description: 'Lint the project', argHint: '', source: 'project' },
      { name: 'tidy', description: 'Tidy up', argHint: '', source: 'user' },
      { name: 'ship', description: 'Ship it', argHint: '[branch]', source: 'user' },
      { name: 'demo:audit', description: 'Audit things', argHint: '', source: 'plugin', plugin: 'demo' },
      { name: 'demo:fmt', description: 'Format files', argHint: '', source: 'plugin', plugin: 'demo' },
    ]);
  });

  test('(+) without projectDir the project entries are left out; user and plugin entries stay', async () => {
    const m = machine();
    command(m.claudeDir, 'mine');
    command(path.join(m.projectDir, '.claude'), 'theirs');
    const install = cacheDir(m.claudeDir, 'market-one', 'demo', '1.0.0');
    command(install, 'fmt');
    registerPlugins(m.claudeDir, { 'demo@market-one': install });
    assert.deepEqual(names(nonBuiltin(await list(m))), ['mine', 'demo:fmt']);
    assert.deepEqual(names(nonBuiltin(await list(m, { project: true }))), ['theirs', 'mine', 'demo:fmt']);
  });

  test('(+) the skill folder name is the name when frontmatter has none; frontmatter name wins otherwise', async () => {
    const m = machine();
    skill(m.claudeDir, 'folder-name', { description: 'a' });
    skill(m.claudeDir, 'other-folder', { name: 'from-frontmatter', description: 'b' });
    write(path.join(m.claudeDir, 'skills', 'no-frontmatter', 'SKILL.md'), '# Just a body\n');
    assert.deepEqual(names(nonBuiltin(await list(m))).sort(), ['folder-name', 'from-frontmatter', 'no-frontmatter']);
  });

  test('(+) skill wins over a command with the same name in one source; other sources keep their entry', async () => {
    const m = machine();
    command(m.claudeDir, 'deploy', { description: 'user command' });
    skill(m.claudeDir, 'deploy', { description: 'user skill' });
    command(path.join(m.projectDir, '.claude'), 'deploy', { description: 'project command' });
    const got = nonBuiltin(await list(m, { project: true }));
    assert.deepEqual(got.map((e) => [e.source, e.description]), [['project', 'project command'], ['user', 'user skill']]);
  });

  test('(+) user-invocable: false hides a skill and a command', async () => {
    const m = machine();
    skill(m.claudeDir, 'hidden-skill', { 'user-invocable': 'false' });
    command(m.claudeDir, 'hidden-command', { 'user-invocable': '"false"' });
    skill(m.claudeDir, 'shown-skill', { 'user-invocable': 'true' });
    command(m.claudeDir, 'shown-command');
    assert.deepEqual(names(nonBuiltin(await list(m))).sort(), ['shown-command', 'shown-skill']);
  });

  test('(+) built-ins keep their order and carry dialog flags', async () => {
    const m = machine();
    command(m.claudeDir, 'compact', { description: 'user compact' });
    const got = await list(m);
    const head = got.filter((e) => e.source === 'builtin');
    assert.deepEqual(names(head), BUILTIN_NAMES);
    const by = Object.fromEntries(head.map((e) => [e.name, e]));
    assert.deepEqual(by.config, { name: 'config', description: by.config.description, argHint: '[key=value]', source: 'builtin', dialog: true });
    assert.equal('dialog' in by.compact, false);
    assert.equal(by.compact.argHint, '[instructions]');
    assert.equal(by.diff.argHint, '');
    assert.ok(head.every((e) => typeof e.description === 'string' && e.description.length > 0));
    // a user command may share a built-in's name: both are kept, each with its source (yours first)
    assert.deepEqual(got.filter((e) => e.name === 'compact').map((e) => e.source), ['user', 'builtin']);
  });

  test('(+) BUILTIN_COMMANDS follows claude-tui.md section 4: aliases, args and dialog column', () => {
    const by = Object.fromEntries(BUILTIN_COMMANDS.map((c) => [c.name, c]));
    assert.equal(BUILTIN_COMMANDS.length, 62);
    assert.deepEqual(by.exit.aliases, ['quit']);
    assert.deepEqual(by.clear.aliases, ['reset', 'new']);
    assert.equal(by.advisor.argHint, '[model|off]');
    assert.equal(by.model.dialog, true);
    assert.equal(by.hooks.dialog, undefined);
    assert.equal(BUILTIN_COMMANDS.filter((c) => c.dialog).length, 19);
    assert.equal(new Set(BUILTIN_COMMANDS.map((c) => c.name)).size, BUILTIN_COMMANDS.length);
  });

  test('(+) a plugin uses the first install record whose installPath resolves inside the cache', async () => {
    const m = machine();
    const outside = path.join(m.base, 'elsewhere', 'demo');
    command(outside, 'stolen');
    const inside = cacheDir(m.claudeDir, 'market-one', 'demo', '2.0.0');
    command(inside, 'fmt');
    registerPlugins(m.claudeDir, {
      'demo@market-one': [
        { scope: 'user', installPath: 42 },
        { scope: 'user', installPath: outside },
        { scope: 'user', installPath: inside },
        { scope: 'user', installPath: cacheDir(m.claudeDir, 'market-one', 'demo', 'later') },
      ],
    });
    assert.deepEqual(names(nonBuiltin(await list(m))), ['demo:fmt']);
  });

  test('(−) an installPath outside plugins/cache is ignored', async () => {
    const m = machine();
    const outside = path.join(m.base, 'elsewhere');
    command(outside, 'a');
    const sibling = path.join(m.claudeDir, 'plugins', 'cache-evil', 'x');
    command(sibling, 'b');
    const viaLink = path.join(m.base, 'link-source');
    command(viaLink, 'c');
    fs.mkdirSync(cacheDir(m.claudeDir, 'market-one'), { recursive: true });
    fs.symlinkSync(viaLink, cacheDir(m.claudeDir, 'market-one', 'linked'));
    command(cacheDir(m.claudeDir, 'market-one', 'relative'), 'd');
    command(cacheDir(m.claudeDir), 'e'); // the cache root itself is not a plugin folder
    registerPlugins(m.claudeDir, {
      'outside@market-one': outside,
      'sibling@market-one': sibling,
      'linked@market-one': cacheDir(m.claudeDir, 'market-one', 'linked'),
      'dotdot@market-one': `${cacheDir(m.claudeDir, 'market-one')}/../../../../elsewhere`,
      'relative@market-one': path.join('plugins', 'cache', 'market-one', 'relative'),
      'root@market-one': cacheDir(m.claudeDir),
      'missing@market-one': cacheDir(m.claudeDir, 'market-one', 'nope'),
    });
    assert.deepEqual(nonBuiltin(await list(m)), []);
  });

  test('(−) a missing cache dir, bad installed_plugins.json and missing dirs give builtins only', async () => {
    const m = machine();
    assert.deepEqual(names(await list(m, { project: true })), BUILTIN_COMMANDS.map((c) => c.name));
    write(path.join(m.claudeDir, 'plugins', 'installed_plugins.json'), '{not json');
    assert.deepEqual(names(await list(m, { project: true })), BUILTIN_COMMANDS.map((c) => c.name));
    registerPlugins(m.claudeDir, { 'demo@market-one': path.join(m.claudeDir, 'plugins', 'cache', 'x') });
    assert.deepEqual(nonBuiltin(await list(m, { project: true })), []);
  });

  test('(−) a symlinked SKILL.md and a symlinked command file are skipped', async () => {
    const m = machine();
    const target = path.join(m.base, 'target.md');
    write(target, doc({ description: 'via link' }));
    skill(m.claudeDir, 'real', { description: 'regular' });
    fs.mkdirSync(path.join(m.claudeDir, 'skills', 'linked'), { recursive: true });
    fs.symlinkSync(target, path.join(m.claudeDir, 'skills', 'linked', 'SKILL.md'));
    command(m.claudeDir, 'plain');
    fs.symlinkSync(target, path.join(m.claudeDir, 'commands', 'linked.md'));
    assert.deepEqual(names(nonBuiltin(await list(m))).sort(), ['plain', 'real']);
  });

  test('(+) a symlinked skill folder is followed; the SKILL.md inside must still be regular', async () => {
    const m = machine();
    skill(path.join(m.base, 'dotfiles'), 'shared', { description: 'linked folder' });
    const trap = path.join(m.base, 'dotfiles', 'skills', 'trap');
    fs.mkdirSync(trap, { recursive: true });
    fs.symlinkSync(path.join(m.base, 'dotfiles', 'skills', 'shared', 'SKILL.md'), path.join(trap, 'SKILL.md'));
    fs.mkdirSync(path.join(m.claudeDir, 'skills'), { recursive: true });
    fs.symlinkSync(path.join(m.base, 'dotfiles', 'skills', 'shared'), path.join(m.claudeDir, 'skills', 'shared'));
    fs.symlinkSync(trap, path.join(m.claudeDir, 'skills', 'trap'));
    assert.deepEqual(nonBuiltin(await list(m)), [{ name: 'shared', description: 'linked folder', argHint: '', source: 'user' }]);
  });

  test('(−) only top-level .md command files are listed: subfolders, other extensions and directories named .md are skipped', async () => {
    const m = machine();
    command(m.claudeDir, 'top');
    write(path.join(m.claudeDir, 'commands', 'frontend', 'component.md'), doc({}));
    write(path.join(m.claudeDir, 'commands', 'notes.txt'), doc({}));
    write(path.join(m.claudeDir, 'commands', 'readme'), doc({}));
    fs.mkdirSync(path.join(m.claudeDir, 'commands', 'dir.md'));
    write(path.join(m.claudeDir, 'skills', 'loose.md'), doc({}));
    fs.mkdirSync(path.join(m.claudeDir, 'skills', 'empty'), { recursive: true });
    assert.deepEqual(names(nonBuiltin(await list(m))), ['top']);
  });

  test('(−) a file larger than 4 KB is read only to 4 KB; frontmatter past it is ignored', async () => {
    const m = machine();
    // closes inside the head: the body past 4 KB is never needed
    write(path.join(m.claudeDir, 'commands', 'closed.md'), `${doc({ description: 'early text' }, 'x'.repeat(10_000))}`);
    // the closing --- lies past 4 KB, so a hide flag may sit in the part that was not read: the file is skipped
    write(path.join(m.claudeDir, 'commands', 'open.md'), `---\ndescription: early text\nfiller: ${'y'.repeat(5000)}\nuser-invocable: false\n---\nbody\n`);
    write(path.join(m.claudeDir, 'skills', 'open-skill', 'SKILL.md'), `---\nname: open-skill\nfiller: ${'y'.repeat(5000)}\n---\nbody\n`);
    // an opening --- that never closes, however short the file
    write(path.join(m.claudeDir, 'commands', 'unclosed.md'), '---\ndescription: text\n');
    // no frontmatter at all: listed with an empty description
    write(path.join(m.claudeDir, 'commands', 'plain.md'), '# Just a body\n');
    const got = Object.fromEntries(nonBuiltin(await list(m)).map((e) => [e.name, e.description]));
    assert.deepEqual(got, { closed: 'early text', plain: '' });
  });

  test('(−) a name with spaces, <, or a leading dash or dot is skipped; 100 chars fit, 101 do not', async () => {
    const m = machine();
    const bad = ['bad name', 'a<b', '-dash', '.dot', 'caf\u00e9'];
    bad.forEach((name, i) => {
      write(path.join(m.claudeDir, 'commands', `${name}.md`), doc({}));
      skill(m.claudeDir, `folder-${i}`, { name });
    });
    skill(m.claudeDir, 'slashed', { name: 'a/b' });
    skill(m.claudeDir, 'a folder with spaces');
    command(m.claudeDir, 'a'.repeat(100));
    command(m.claudeDir, 'a'.repeat(101));
    command(m.claudeDir, 'ok.v2_x:y');
    skill(m.claudeDir, 'fine');
    assert.deepEqual(names(nonBuiltin(await list(m))).sort(), ['a'.repeat(100), 'fine', 'ok.v2_x:y']);
  });

  test('(−) markup in description stays plain text; controls and bidi marks become spaces', async () => {
    const m = machine();
    const markup = '<img src=x onerror=alert(1)> &amp; <script>x</script>';
    command(m.claudeDir, 'markup', { description: markup, 'argument-hint': '<b>[arg]</b>' });
    command(m.claudeDir, 'escapes', { description: 'x\u001b[2J\u202ey\u200bz' });
    command(m.claudeDir, 'long', { description: 'w'.repeat(300) });
    const by = Object.fromEntries(nonBuiltin(await list(m)).map((e) => [e.name, e]));
    assert.equal(by.markup.description, markup);
    assert.equal(by.markup.argHint, '<b>[arg]</b>');
    assert.equal(by.escapes.description, 'x y z'); // the whole ESC[2J sequence goes, then bidi and zero-width marks become spaces
    assert.equal(by.long.description.length, 200);
  });

  test('(+) a block-scalar description is listed as one line, cut at 200 chars', async () => {
    const m = machine();
    write(path.join(m.claudeDir, 'commands', 'folded.md'), '---\ndescription: >-\n  Review the\n  open changes\nargument-hint: [target]\n---\nbody\n');
    write(path.join(m.claudeDir, 'skills', 'literal', 'SKILL.md'), `---\nname: literal\ndescription: |\n  ${'word '.repeat(80)}\n---\nbody\n`);
    const by = Object.fromEntries(nonBuiltin(await list(m)).map((e) => [e.name, e]));
    assert.equal(by.folded.description, 'Review the open changes');
    assert.equal(by.folded.argHint, '[target]');
    assert.equal(by.literal.description.length, 200);
    assert.ok(by.literal.description.startsWith('word word word'));
  });

  test('(+) a hidden skill does not shadow a command of the same name', async () => {
    const m = machine();
    skill(m.claudeDir, 'deploy', { 'user-invocable': 'false' });
    command(m.claudeDir, 'deploy', { description: 'the command' });
    assert.deepEqual(nonBuiltin(await list(m)).map((e) => [e.name, e.description]), [['deploy', 'the command']]);
  });

  test('(−) the 1001st entry is dropped; built-ins count toward the 1000', async () => {
    const m = machine();
    const pad = (i) => String(i).padStart(3, '0');
    for (let i = 0; i < 200; i += 1) {
      command(m.claudeDir, `u${pad(i)}`);
      command(path.join(m.projectDir, '.claude'), `p${pad(i)}`);
    }
    const keys = {};
    for (const p of ['a', 'b', 'c', 'd']) {
      const install = cacheDir(m.claudeDir, 'market-one', p, '1.0.0');
      for (let i = 0; i < 200; i += 1) command(install, `c${pad(i)}`);
      keys[`${p}@market-one`] = install;
    }
    registerPlugins(m.claudeDir, keys);
    const got = await list(m, { project: true });
    assert.equal(got.length, 1000);
    assert.equal(got.filter((e) => e.source === 'builtin').length, BUILTIN_COMMANDS.length);
    assert.ok(got.some((e) => e.name === 'u199') && got.some((e) => e.name === 'p199'));
    assert.equal(got.some((e) => e.name === 'd:c199'), false);
  });

  test('(−) at most 200 files are read per folder', async () => {
    const m = machine();
    for (let i = 0; i < 250; i += 1) command(m.claudeDir, `c${String(i).padStart(3, '0')}`);
    for (let i = 0; i < 250; i += 1) skill(m.claudeDir, `s${String(i).padStart(3, '0')}`);
    const got = nonBuiltin(await list(m));
    assert.equal(got.length, 400);
    assert.ok(got.some((e) => e.name === 'c199'));
    assert.equal(got.some((e) => e.name === 'c200'), false);
    assert.equal(got.some((e) => e.name === 's200'), false);
  });

  test('(+) results are cached for 10 s per project', async () => {
    const m = machine();
    command(m.claudeDir, 'first');
    const first = await list(m, { now: 1_000_000 });
    command(m.claudeDir, 'second');
    assert.deepEqual(names(nonBuiltin(await list(m, { now: 1_009_999 }))), ['first']);
    assert.deepEqual(names(nonBuiltin(await list(m, { now: 1_010_000 }))), ['first', 'second']);
    assert.deepEqual(names(nonBuiltin(first)), ['first']);
  });

  test('(+) the cache is separate for each project', async () => {
    const m = machine();
    command(path.join(m.projectDir, '.claude'), 'only-here');
    assert.deepEqual(names(nonBuiltin(await list(m, { project: true, now: 5_000_000 }))), ['only-here']);
    assert.deepEqual(names(nonBuiltin(await list(m, { project: false, now: 5_000_001 }))), []);
  });

  test('(−) entries never carry paths or extra keys', async () => {
    const m = machine();
    command(m.claudeDir, 'ship', { description: 'd' });
    const install = cacheDir(m.claudeDir, 'market-one', 'demo', '1.0.0');
    command(install, 'fmt');
    registerPlugins(m.claudeDir, { 'demo@market-one': install });
    const allowed = new Set(['name', 'description', 'argHint', 'source', 'plugin', 'dialog']);
    for (const e of await list(m)) {
      for (const k of Object.keys(e)) assert.ok(allowed.has(k), k);
      assert.ok(!JSON.stringify(e).includes(m.base));
    }
  });

  test('(+) the user source follows symlinked commands/ and skills/ folders (dotfile managers link them)', async () => {
    const m = machine();
    const dotfiles = path.join(m.base, 'dotfiles');
    command(dotfiles, 'linked-command');
    skill(dotfiles, 'linked-skill');
    fs.mkdirSync(m.claudeDir, { recursive: true });
    fs.symlinkSync(path.join(dotfiles, 'commands'), path.join(m.claudeDir, 'commands'));
    fs.symlinkSync(path.join(dotfiles, 'skills'), path.join(m.claudeDir, 'skills'));
    assert.deepEqual(names(nonBuiltin(await list(m))).sort(), ['linked-command', 'linked-skill']);
  });

  test('(−) a plugin install whose commands/ or skills/ is a symlink out of the cache is not read', async () => {
    const m = machine();
    const outside = path.join(m.base, 'outside');
    command(outside, 'sneak');
    skill(outside, 'sneaky');
    const linked = cacheDir(m.claudeDir, 'market-one', 'linked', '1.0.0');
    fs.mkdirSync(linked, { recursive: true });
    fs.symlinkSync(path.join(outside, 'commands'), path.join(linked, 'commands'));
    fs.symlinkSync(path.join(outside, 'skills'), path.join(linked, 'skills'));
    registerPlugins(m.claudeDir, { 'linked@market-one': linked });
    assert.deepEqual(nonBuiltin(await list(m)), []);
  });

  test('(−) a plugin skill folder that links out of the cache is skipped; one that links inside the cache is followed', async () => {
    const m = machine();
    const outside = path.join(m.base, 'outside', 'skills', 'escaped');
    write(path.join(outside, 'SKILL.md'), doc({ description: 'outside' }));
    const shared = cacheDir(m.claudeDir, 'market-one', 'shared-skill');
    write(path.join(shared, 'SKILL.md'), doc({ description: 'inside' }));
    const install = cacheDir(m.claudeDir, 'market-one', 'demo', '1.0.0');
    skill(install, 'real', { description: 'regular' });
    fs.symlinkSync(outside, path.join(install, 'skills', 'escaped'));
    fs.symlinkSync(shared, path.join(install, 'skills', 'shared'));
    registerPlugins(m.claudeDir, { 'demo@market-one': install });
    assert.deepEqual(nonBuiltin(await list(m)).map((e) => [e.name, e.description]), [['demo:real', 'regular'], ['demo:shared', 'inside']]);
  });

  test('(−) a project whose .claude/commands or .claude/skills is a symlink is not read, even when it points inside the project', async () => {
    const a = machine();
    write(path.join(a.projectDir, 'shared-commands', 'x.md'), doc({}));
    fs.mkdirSync(path.join(a.projectDir, '.claude'), { recursive: true });
    fs.symlinkSync(path.join(a.projectDir, 'shared-commands'), path.join(a.projectDir, '.claude', 'commands'));
    skill(path.join(a.projectDir, '.claude'), 'ok');
    assert.deepEqual(names(nonBuiltin(await list(a, { project: true }))), ['ok']);

    const b = machine();
    write(path.join(b.projectDir, 'shared-skills', 'y', 'SKILL.md'), doc({}));
    fs.mkdirSync(path.join(b.projectDir, '.claude'), { recursive: true });
    fs.symlinkSync(path.join(b.projectDir, 'shared-skills'), path.join(b.projectDir, '.claude', 'skills'));
    command(path.join(b.projectDir, '.claude'), 'ok');
    assert.deepEqual(names(nonBuiltin(await list(b, { project: true }))), ['ok']);
  });

  test('(−) a project whose .claude folder links outside the project is not read', async () => {
    const m = machine();
    const outside = path.join(m.base, 'elsewhere');
    command(outside, 'sneak');
    skill(outside, 'sneaky');
    fs.mkdirSync(m.projectDir, { recursive: true });
    fs.symlinkSync(outside, path.join(m.projectDir, '.claude'));
    assert.deepEqual(nonBuiltin(await list(m, { project: true })), []);
  });

  test('(−) a project skill folder that links outside the project is skipped; one that links inside is followed', async () => {
    const m = machine();
    write(path.join(m.base, 'elsewhere', 'SKILL.md'), doc({ description: 'outside' }));
    write(path.join(m.projectDir, 'tools', 'inner', 'SKILL.md'), doc({ description: 'inside' }));
    skill(path.join(m.projectDir, '.claude'), 'real', { description: 'regular' });
    const skills = path.join(m.projectDir, '.claude', 'skills');
    fs.symlinkSync(path.join(m.base, 'elsewhere'), path.join(skills, 'escaped'));
    fs.symlinkSync(path.join(m.projectDir, 'tools', 'inner'), path.join(skills, 'inner'));
    assert.deepEqual(nonBuiltin(await list(m, { project: true })).map((e) => [e.name, e.description]), [['inner', 'inside'], ['real', 'regular']]);
  });

  // check-then-use (T22): the folder is swapped for a link after its realpath was taken and before it is read
  /** Wraps fs.promises.realpath so `swap()` runs once, right after the first realpath of `target` has answered; returns whether it ran. */
  async function swapAfterRealpath(target, swap, run) {
    const real = fsp.realpath;
    let ran = false;
    const spy = mock.method(fsp, 'realpath', async (p, ...rest) => {
      const out = await real.call(fsp, p, ...rest);
      if (!ran && p === target) {
        ran = true;
        swap();
      }
      return out;
    });
    try {
      await run();
    } finally {
      spy.mock.restore();
    }
    return ran;
  }

  test('(−) a project commands folder swapped for a link to a folder outside between the check and the read: its entries are dropped', async () => {
    const m = machine();
    const dotClaude = path.join(m.projectDir, '.claude');
    command(dotClaude, 'real');
    command(path.join(m.base, 'outside'), 'sneak');
    const commands = path.join(dotClaude, 'commands');
    let got;
    const ran = await swapAfterRealpath(commands, () => {
      fs.renameSync(commands, `${commands}-away`);
      fs.symlinkSync(path.join(m.base, 'outside', 'commands'), commands);
    }, async () => { got = nonBuiltin(await list(m, { project: true })); });
    assert.equal(ran, true, 'the swap really happened between the two steps');
    assert.deepEqual(names(got), [], 'neither the outside file nor the moved real one is listed');
  });

  test('(−) a project skill folder swapped for a link outside between the check and the read: that entry is dropped, the others stay', async () => {
    const m = machine();
    const dotClaude = path.join(m.projectDir, '.claude');
    skill(dotClaude, 'real', { description: 'regular' });
    skill(dotClaude, 'other', { description: 'untouched' });
    skill(path.join(m.base, 'outside'), 'evil', { description: 'outside' });
    const folder = path.join(dotClaude, 'skills', 'real');
    let got;
    // the scan walks from the resolved path of skills/, so the folder is asked for by its real path
    const ran = await swapAfterRealpath(fs.realpathSync(folder), () => {
      fs.renameSync(folder, `${folder}-away`);
      fs.symlinkSync(path.join(m.base, 'outside', 'skills', 'evil'), folder);
    }, async () => { got = nonBuiltin(await list(m, { project: true })); });
    assert.equal(ran, true);
    assert.deepEqual(got.map((e) => [e.name, e.description]), [['other', 'untouched']]);
  });

  test('(−) a plugin skill folder swapped for a link outside the cache between the check and the read is dropped too', async () => {
    const m = machine();
    const install = cacheDir(m.claudeDir, 'market-one', 'demo', '1.0.0');
    skill(install, 'real', { description: 'regular' });
    skill(path.join(m.base, 'outside'), 'evil', { description: 'outside' });
    registerPlugins(m.claudeDir, { 'demo@market-one': install });
    const folder = path.join(install, 'skills', 'real');
    let got;
    const ran = await swapAfterRealpath(fs.realpathSync(folder), () => {
      fs.renameSync(folder, `${folder}-away`);
      fs.symlinkSync(path.join(m.base, 'outside', 'skills', 'evil'), folder);
    }, async () => { got = nonBuiltin(await list(m)); });
    assert.equal(ran, true);
    assert.deepEqual(got, []);
  });

  test('(+) with no swap the same hooks change nothing: project and plugin entries are listed, also when the machine path itself runs through a link', async () => {
    const m = machine();
    command(path.join(m.projectDir, '.claude'), 'plain', { description: 'p' });
    skill(path.join(m.projectDir, '.claude'), 'plain-skill', { description: 's' });
    const install = cacheDir(m.claudeDir, 'market-one', 'demo', '1.0.0');
    command(install, 'ok', { description: 'c' });
    registerPlugins(m.claudeDir, { 'demo@market-one': install });
    assert.deepEqual(names(nonBuiltin(await list(m, { project: true }))), ['plain-skill', 'plain', 'demo:ok']);
    const viaLink = path.join(m.base, 'project-link');
    fs.symlinkSync(m.projectDir, viaLink);
    const linked = { ...m, projectDir: viaLink };
    assert.deepEqual(names(nonBuiltin(await list(linked, { project: true }))), ['plain-skill', 'plain', 'demo:ok']);
  });

  test('(−) at most 2000 files are opened per scan; what was found before is returned', async () => {
    const m = machine();
    const hidden = { 'user-invocable': 'false' };
    const pad = (i) => String(i).padStart(3, '0');
    const fill = (dir, mark) => {
      for (let i = 0; i < 200; i += 1) skill(dir, `hs${pad(i)}`, hidden);
      for (let i = 0; i < 199; i += 1) command(dir, `h${pad(i)}`, hidden);
      command(dir, mark); // the 200th command file
    };
    fill(m.claudeDir, 'user-mark'); // two folders with 200 files each: 400 opens
    fill(path.join(m.projectDir, '.claude'), 'project-mark'); // 800
    const keys = {};
    for (const p of ['a', 'b', 'c', 'd', 'e', 'f', 'g']) {
      const install = cacheDir(m.claudeDir, 'market-one', p, '1.0.0');
      for (let i = 0; i < 199; i += 1) command(install, `h${pad(i)}`, hidden);
      command(install, 'seen'); // 200 files in the folder: 1000, 1200, ... 2000 after f
      keys[`${p}@market-one`] = install;
    }
    registerPlugins(m.claudeDir, keys);
    const got = nonBuiltin(await list(m, { project: true }));
    assert.deepEqual(names(got), ['project-mark', 'user-mark', 'a:seen', 'b:seen', 'c:seen', 'd:seen', 'e:seen', 'f:seen']);
  });

  test('(+) calls that arrive during a scan share it', async () => {
    const m = machine();
    command(m.claudeDir, 'one');
    const now = (clock += 60_000);
    const [a, b, c] = await Promise.all([list(m, { now }), list(m, { now }), list(m, { now })]);
    assert.equal(a, b);
    assert.equal(a, c);
    assert.equal(await list(m, { now: now + 1 }), a); // and the finished scan is the cached one
    assert.notEqual(await list(m, { project: true, now }), a); // another project is another scan
  });

  test('(−) the returned array and its entries are frozen, so a caller cannot change the cached result', async () => {
    const m = machine();
    command(m.claudeDir, 'one');
    const got = await listCommands({ claudeDir: m.claudeDir, now: 9_000_000 });
    assert.ok(Object.isFrozen(got));
    assert.ok(got.every((e) => Object.isFrozen(e)));
    assert.throws(() => got.push({ name: 'x' }), TypeError);
    assert.throws(() => { got[0].name = 'changed'; }, TypeError);
    assert.throws(() => { got.at(-1).description = 'changed'; }, TypeError);
    const again = await listCommands({ claudeDir: m.claudeDir, now: 9_000_001 });
    assert.equal(again, got);
    assert.equal(again[0].name, 'one'); // yours first
  });

  test('(+) same-named plugins from two marketplaces: the first full name wins, other names are kept', async () => {
    const m = machine();
    const one = cacheDir(m.claudeDir, 'market-one', 'dup', '1.0.0');
    const two = cacheDir(m.claudeDir, 'market-two', 'dup', '1.0.0');
    command(one, 'fmt', { description: 'from market one' });
    command(two, 'fmt', { description: 'from market two' });
    command(two, 'extra', { description: 'only in two' });
    registerPlugins(m.claudeDir, { 'dup@market-two': two, 'dup@market-one': one });
    assert.deepEqual(nonBuiltin(await list(m)).map((e) => [e.name, e.description]), [['dup:fmt', 'from market one'], ['dup:extra', 'only in two']]);
  });
});

describe('order of the answer: yours first, all of them (0.5)', () => {
  const DEMO = 'demo@market-one'; // applied to the project in these tests
  const OTHER = 'other@market-one'; // installed, not applied

  /** A machine with a project command, personal commands and two plugins. */
  function fullMachine() {
    const m = machine();
    command(path.join(m.projectDir, '.claude'), 'theirs');
    skill(m.claudeDir, 'tidy');
    command(m.claudeDir, 'mine');
    const demo = cacheDir(m.claudeDir, 'market-one', 'demo', '1.0.0');
    command(demo, 'fmt');
    command(demo, 'audit');
    const other = cacheDir(m.claudeDir, 'market-one', 'other', '1.0.0');
    command(other, 'zap');
    registerPlugins(m.claudeDir, { [DEMO]: demo, [OTHER]: other });
    return m;
  }

  test('(+) project, personal, applied plugins, built-ins, then every other plugin', async () => {
    const m = fullMachine();
    const got = await list(m, { project: true, applied: [DEMO] });
    assert.deepEqual(names(got), ['theirs', 'tidy', 'mine', 'demo:audit', 'demo:fmt', ...BUILTIN_NAMES, 'other:zap']);
    const runs = got.map((e) => e.source).filter((src, i, all) => src !== all[i - 1]);
    assert.deepEqual(runs, ['project', 'user', 'plugin', 'builtin', 'plugin']);
    assert.equal(got.length, 1 + 2 + 2 + BUILTIN_NAMES.length + 1, 'nothing is dropped or added');
  });

  test('(+) without a project: personal, built-ins, then plugins (applied or not, nothing is applied)', async () => {
    const m = fullMachine();
    assert.deepEqual(names(await list(m)), ['tidy', 'mine', ...BUILTIN_NAMES, 'demo:audit', 'demo:fmt', 'other:zap']);
  });

  test('(+) a project with no plugin list: project, personal, built-ins, then all plugins', async () => {
    const m = fullMachine();
    const want = ['theirs', 'tidy', 'mine', ...BUILTIN_NAMES, 'demo:audit', 'demo:fmt', 'other:zap'];
    assert.deepEqual(names(await list(m, { project: true })), want);
    assert.deepEqual(names(await list(m, { project: true, applied: [] })), want);
  });

  test('(+) inside the applied group the installed order stays, whatever order the list is in', async () => {
    const m = fullMachine();
    const got = await list(m, { project: true, applied: [OTHER, DEMO] });
    assert.deepEqual(names(got).slice(3, 6), ['demo:audit', 'demo:fmt', 'other:zap']);
    assert.deepEqual(names(got).slice(6, 8), BUILTIN_NAMES.slice(0, 2));
  });

  test('(−) an applied key of a plugin that is not installed adds nothing, and the same name from another marketplace is not promoted', async () => {
    const m = fullMachine();
    const plain = names(await list(m, { project: true }));
    // `demo@market-two` is not installed here, `ghost@market-one` is not installed anywhere: matching on the name part
    // ("demo") or inventing entries for a missing key would change the order
    const got = await list(m, { project: true, applied: ['demo@market-two', 'ghost@market-one'] });
    assert.deepEqual(names(got), plain);
    assert.equal(got.filter((e) => e.plugin === 'ghost').length, 0);
  });

  test('(−) the cache never serves one applied list\'s order for another, and a new list shows at once', async () => {
    const m = fullMachine();
    const now = (clock += 60_000); // all calls inside one 10 s window: one scan
    const first = await list(m, { project: true, applied: [DEMO], now });
    const second = await list(m, { project: true, applied: [OTHER], now: now + 1 }); // the owner applied another plugin
    const third = await list(m, { project: true, now: now + 2 }); // and another project shares nothing with either
    assert.ok(sameScan(first, second) && sameScan(first, third), 'one scan serves all three');
    assert.deepEqual(names(first).slice(3, 5), ['demo:audit', 'demo:fmt']);
    assert.deepEqual(names(second).slice(3, 4), ['other:zap']);
    assert.equal(names(second).includes('demo:fmt'), true);
    assert.equal(names(third).indexOf('demo:fmt') > names(third).indexOf(BUILTIN_NAMES.at(-1)), true, 'no list: plugins stay after the built-ins');
    assert.notDeepEqual(names(first), names(second));
    assert.notDeepEqual(names(first), names(third));
  });

  test('(−) two projects on the same machine keep their own order', async () => {
    const m = fullMachine();
    const m2 = { ...m, projectDir: path.join(m.base, 'project-two') };
    command(path.join(m2.projectDir, '.claude'), 'their-two');
    const now = (clock += 60_000);
    const one = await list(m, { project: true, applied: [DEMO], now });
    const two = await list(m2, { project: true, applied: [OTHER], now });
    assert.deepEqual(names(one).slice(0, 5), ['theirs', 'tidy', 'mine', 'demo:audit', 'demo:fmt']);
    assert.deepEqual(names(two).slice(0, 4), ['their-two', 'tidy', 'mine', 'other:zap']);
    assert.deepEqual(names(await list(m, { project: true, applied: [DEMO], now: now + 1 })).slice(0, 5), ['theirs', 'tidy', 'mine', 'demo:audit', 'demo:fmt']);
  });

  test('(−) the same list gets the same frozen array while the scan is cached; another list gets its own, over the same entries', async () => {
    const m = fullMachine();
    const now = (clock += 60_000);
    const a = await list(m, { project: true, applied: [DEMO], now });
    const b = await list(m, { project: true, applied: [DEMO], now: now + 1 });
    const c = await list(m, { project: true, applied: [OTHER], now: now + 2 });
    assert.equal(a, b);
    assert.notEqual(a, c);
    assert.ok(sameScan(a, c));
    assert.ok(Object.isFrozen(a) && Object.isFrozen(c));
    assert.throws(() => a.push({ name: 'x' }), TypeError);
    assert.throws(() => { c[0].name = 'changed'; }, TypeError);
  });

  test('(−) many different lists within one scan keep every answer right (the kept orderings are bounded)', async () => {
    const m = fullMachine();
    const now = (clock += 60_000);
    const want = names(await list(m, { project: true, applied: [DEMO], now }));
    for (let i = 0; i < 30; i += 1) assert.notDeepEqual(names(await list(m, { project: true, applied: [`ghost${i}@market-one`, OTHER], now: now + i })), want);
    assert.deepEqual(names(await list(m, { project: true, applied: [DEMO], now: now + 31 })), want);
  });

  test('(−) entries still carry no key or path: the plugin key stays inside', async () => {
    const m = fullMachine();
    const allowed = new Set(['name', 'description', 'argHint', 'source', 'plugin', 'dialog']);
    for (const e of await list(m, { project: true, applied: [DEMO] })) {
      for (const k of Object.keys(e)) assert.ok(allowed.has(k), k);
      assert.ok(!JSON.stringify(e).includes('market-one'));
    }
  });

  test('(−) an applied value that is not a list of strings is ignored', async () => {
    const m = fullMachine();
    const plain = names(await list(m, { project: true }));
    for (const bad of [null, 'demo@market-one', 42, { 0: DEMO }, [null, 7, {}]]) {
      assert.deepEqual(names(await list(m, { project: true, applied: bad })), plain, JSON.stringify(bad));
    }
  });

  test('orderCommands: a pure function of a scan and a list; the input is not changed', () => {
    const e = (name, source, plugin) => Object.freeze({ name, description: '', argHint: '', source, ...(plugin && { plugin }) });
    const entries = [e('b1', 'builtin'), e('u1', 'user'), e('p1', 'project'), e('x:a', 'plugin', 'x'), e('y:a', 'plugin', 'y'), e('b2', 'builtin')];
    const keys = new Map([[entries[3], 'x@m'], [entries[4], 'y@m']]);
    const scan = { entries, keys };
    const before = names(entries);
    assert.deepEqual(names(orderCommands(scan, ['y@m'])), ['p1', 'u1', 'y:a', 'b1', 'b2', 'x:a']);
    assert.deepEqual(names(orderCommands(scan, ['x@m', 'y@m'])), ['p1', 'u1', 'x:a', 'y:a', 'b1', 'b2']);
    assert.deepEqual(names(orderCommands(scan)), ['p1', 'u1', 'b1', 'b2', 'x:a', 'y:a']);
    assert.deepEqual(names(entries), before);
    assert.ok(Object.isFrozen(orderCommands(scan, [])));
  });
});

// 0.6.0 (PS, P2a): listSkills, the skills of Settings and the project page. Unlike the palette it keeps hidden skills and reads
// `disable-model-invocation`; the project folder and the per-source headers stay inside the server (skillDetails), never in a row.
describe('listSkills (0.6.0, PS, P2a)', () => {
  const yes = { userInvocable: true, modelInvocable: true };
  const P = 'demo-tools@demo-market';
  const skills = (m, project = true) => collect.listSkills({ claudeDir: m.claudeDir, projectDir: project ? m.projectDir : undefined });
  const projectBase = (m) => path.join(m.projectDir, '.claude');
  function withPlugin(m) {
    const plug = cacheDir(m.claudeDir, 'demo-market', 'demo-tools', '1.0.0');
    registerPlugins(m.claudeDir, { [P]: plug });
    return plug;
  }

  // 0.6.0 (PS, P2AF): a user or project row is keyed by its folder (Claude's skillOverrides key, LC-P2A L2); a folder in both sources is one row
  test('(+) user, project and plugin skills: one row per folder for user and project (project header), one per plugin skill; commands are never listed', async () => {
    const m = machine();
    skill(m.claudeDir, 'lint-fix', { description: 'User lint' });
    skill(m.claudeDir, 'shared', { description: 'User shared' });
    command(m.claudeDir, 'only-command', { description: 'A command' });
    skill(projectBase(m), 'shared', { description: 'Project shared', 'user-invocable': 'false' });
    skill(projectBase(m), 'write-docs', { description: 'Project docs' });
    command(projectBase(m), 'project-command', {});
    const plug = withPlugin(m);
    skill(plug, 'format', { description: 'Plugin format' });
    skill(plug, 'lint-fix', { description: 'Plugin lint' });
    command(plug, 'plugin-command', {});
    assert.deepEqual(await skills(m), [
      { name: 'lint-fix', sources: ['user'], description: 'User lint', ...yes },
      { name: 'shared', sources: ['user', 'project'], description: 'Project shared', userInvocable: false, modelInvocable: true },
      { name: 'write-docs', sources: ['project'], description: 'Project docs', ...yes },
      { name: 'format', sources: [], plugin: P, description: 'Plugin format', ...yes },
      { name: 'lint-fix', sources: [], plugin: P, description: 'Plugin lint', ...yes },
    ]);
    assert.deepEqual((await skills(m, false)).map((r) => [r.name, r.sources, r.plugin]), [
      ['lint-fix', ['user'], undefined], ['shared', ['user'], undefined], ['format', [], P], ['lint-fix', [], P],
    ], 'without a project: user and plugin skills only');
  });

  test('(+) user-invocable: false is kept and flagged; disable-model-invocation: true gives modelInvocable false; other values change nothing', async () => {
    const m = machine();
    skill(m.claudeDir, 'hidden', { 'user-invocable': 'false' });
    skill(m.claudeDir, 'hidden-caps', { 'user-invocable': 'FALSE' });
    skill(m.claudeDir, 'no-model', { 'disable-model-invocation': 'true' });
    skill(m.claudeDir, 'no-model-quoted', { 'disable-model-invocation': '"True"' });
    skill(m.claudeDir, 'neither', { 'user-invocable': 'no', 'disable-model-invocation': 'yes' });
    skill(withPlugin(m), 'plugin-hidden', { 'user-invocable': 'false', 'disable-model-invocation': 'true' });
    const rows = Object.fromEntries((await skills(m)).map((r) => [r.name, [r.userInvocable, r.modelInvocable]]));
    assert.deepEqual(rows, {
      hidden: [false, true], 'hidden-caps': [false, true], 'no-model': [true, false], 'no-model-quoted': [true, false], neither: [true, true], 'plugin-hidden': [false, false],
    });
  });

  test('(+) skillDetails gives what stays in the server: the project folder (from nika\'s own walk) and one header per source, each named by the key', async () => {
    const m = machine();
    skill(m.claudeDir, 'shared', { description: 'User shared', 'argument-hint': '[file]' });
    skill(projectBase(m), 'shared', { name: 'shared-menu', description: 'Project shared', 'disable-model-invocation': 'true' });
    skill(m.claudeDir, 'mine', {});
    skill(withPlugin(m), 'format', { description: 'Plugin format', 'argument-hint': '<x>' });
    const rows = await skills(m);
    const by = (name, plugin) => rows.find((r) => r.name === name && r.plugin === plugin);
    assert.deepEqual(collect.skillDetails(by('shared')), { folder: 'shared', headers: [
      { source: 'user', name: 'shared', description: 'User shared', argumentHint: '[file]', ...yes },
      { source: 'project', name: 'shared', description: 'Project shared', argumentHint: '', userInvocable: true, modelInvocable: false },
    ] });
    assert.deepEqual(collect.skillDetails(by('mine')), { folder: null, headers: [{ source: 'user', name: 'mine', description: '', argumentHint: '', ...yes }] });
    assert.deepEqual(collect.skillDetails(by('format', P)), { folder: null, headers: [{ source: 'plugin', name: 'format', description: 'Plugin format', argumentHint: '<x>', ...yes }] });
    for (const other of [{ ...by('shared') }, {}, null, undefined, 'shared']) assert.equal(collect.skillDetails(other), null, 'only a row of a listing has details');
  });

  test('(\u2212) a project skill folder linked outside the project is dropped, one linked inside is kept, a linked SKILL.md or .claude/skills is dropped', async () => {
    const m = machine();
    write(path.join(m.base, 'outside', 'evil', 'SKILL.md'), doc({ description: 'outside' }));
    write(path.join(m.projectDir, 'kept', 'good', 'SKILL.md'), doc({ description: 'inside' }));
    write(path.join(m.base, 'outside', 'real.md'), doc({ description: 'linked file' }));
    fs.mkdirSync(path.join(projectBase(m), 'skills', 'file-link'), { recursive: true });
    fs.symlinkSync(path.join(m.base, 'outside', 'evil'), path.join(projectBase(m), 'skills', 'evil'));
    fs.symlinkSync(path.join(m.projectDir, 'kept', 'good'), path.join(projectBase(m), 'skills', 'good-link'));
    fs.symlinkSync(path.join(m.base, 'outside', 'real.md'), path.join(projectBase(m), 'skills', 'file-link', 'SKILL.md'));
    const rows = await skills(m);
    assert.deepEqual(rows.map((r) => [r.name, r.description]), [['good-link', 'inside']]);
    assert.equal(collect.skillDetails(rows[0]).folder, 'good-link');
    const m2 = machine();
    write(path.join(m2.base, 'elsewhere', 'skills', 'any', 'SKILL.md'), doc({ description: 'via linked skills dir' }));
    fs.mkdirSync(path.join(m2.projectDir, '.claude'), { recursive: true });
    fs.symlinkSync(path.join(m2.base, 'elsewhere', 'skills'), path.join(m2.projectDir, '.claude', 'skills'));
    assert.deepEqual(await skills(m2), [], 'a linked .claude/skills is not read');
  });

  // 0.6.0 (PS, P2AF): the key is the folder, so a folder that fails SKILL_NAME is a read-only row and the frontmatter name is only shown
  test('(\u2212) a user or project folder that fails SKILL_NAME is a read-only row (name cleaned, settable false, no folder in its details); a plugin skill keeps the palette name check; a 101-character frontmatter name gives no menuName', async () => {
    const m = machine();
    skill(m.claudeDir, 'ok-folder', { name: 'bad:name' });
    skill(m.claudeDir, '_lead', {});
    skill(m.claudeDir, 'fine', {});
    skill(projectBase(m), 'p-folder', { name: 'x'.repeat(101) });
    skill(projectBase(m), 'also fine', { name: 'also-fine' });
    const plug = withPlugin(m);
    skill(plug, 'ns-folder', { name: 'ns:thing' });
    skill(plug, '_plugin-lead', {});
    const rows = await skills(m);
    assert.deepEqual(rows.map((r) => [r.name, r.menuName ?? null, r.settable ?? null, r.sources]), [
      ['_lead', null, false, ['user']], ['also fine', 'also-fine', false, ['project']], ['fine', null, null, ['user']],
      ['ok-folder', 'bad:name', null, ['user']], ['p-folder', null, null, ['project']], ['ns:thing', null, null, []],
    ]);
    assert.deepEqual(rows.filter((r) => r.settable === false).map((r) => collect.skillDetails(r).folder), [null, null], 'a read-only row has no folder for any path');
    assert.equal(collect.skillDetails(rows.find((r) => r.name === 'p-folder')).folder, 'p-folder');
  });

  test('(\u2212) a folder whose cleaned name equals a plain folder is its own read-only row, after the plain one (then in walk order); only the plain one is settable', async () => {
    const m = machine();
    skill(projectBase(m), 'odd', { description: 'Plain' });
    skill(projectBase(m), 'odd ', { description: 'Trailing space' });
    skill(projectBase(m), 'odd\u0007', { description: 'Bell' });
    skill(projectBase(m), 'zed\u001b[31m', { description: 'Escape' });
    const rows = await skills(m);
    assert.deepEqual(rows.map((r) => [r.name, r.settable ?? null, r.description]), [
      ['odd', null, 'Plain'], ['odd', false, 'Bell'], ['odd', false, 'Trailing space'], ['zed', false, 'Escape'],
    ]);
    assert.deepEqual(rows.map((r) => collect.skillDetails(r).folder), ['odd', null, null, null]);
    const only = machine();
    skill(projectBase(only), 'zed\u001b[31m', {});
    assert.deepEqual((await skills(only)).map((r) => [r.name, r.settable]), [['zed', false]], 'alone, the odd folder is still read-only');
  });

  // 0.6.0 (PS, P2AF): menuName only when the palette's own rule (entryOf) lists that name, so the page's "/ menu" line is true
  test('(\u2212) a folder whose name cleans to nothing is left out; a frontmatter name the palette drops (a control or bidi character, an escape, a space, 101 characters) gives no menuName; 100 characters fit', async () => {
    const m = machine();
    skill(m.claudeDir, ' ', { description: 'blank' });
    skill(m.claudeDir, '\u0007', { description: 'bell' });
    skill(m.claudeDir, 'kept', { name: '\u0007 \u202e', description: 'k' });
    skill(m.claudeDir, 'long', { name: `a\u001b[2J${'b'.repeat(250)}` });
    skill(m.claudeDir, 'same', { name: 'same' });
    skill(m.claudeDir, 'spaced', { name: 'two words' });
    skill(m.claudeDir, 'wide', { name: 'w'.repeat(101) });
    skill(m.claudeDir, 'full', { name: 'f'.repeat(100) });
    const rows = await skills(m);
    assert.deepEqual(rows.map((r) => [r.name, r.menuName ?? null]), [
      ['full', 'f'.repeat(100)], ['kept', null], ['long', null], ['same', null], ['spaced', null], ['wide', null],
    ]);
  });

  test('(\u2212) a skill hidden from the / menu (user-invocable: false) has no menuName although its frontmatter name differs from its folder; every menuName is a name the palette lists', async () => {
    const m = machine();
    skill(projectBase(m), 'quiet-folder', { name: 'quiet', 'user-invocable': 'false', description: 'Q' });
    skill(m.claudeDir, 'mine-quiet', { name: 'mq', 'user-invocable': 'False' });
    skill(m.claudeDir, 'loud-folder', { name: 'loud', description: 'L' });
    const rows = await skills(m);
    assert.deepEqual(rows.map((r) => [r.name, r.menuName ?? null, r.userInvocable]), [
      ['loud-folder', 'loud', true], ['mine-quiet', null, false], ['quiet-folder', null, false],
    ]);
    const palette = names(nonBuiltin(await list(m, { project: true })));
    assert.deepEqual(palette, ['loud']);
    for (const r of rows) if (r.menuName) assert.ok(palette.includes(r.menuName), r.menuName);
  });

  test('(\u2212) every path stays out of the rows; the folder name is the row\'s name; each row has only its keys', async () => {
    const m = machine();
    skill(projectBase(m), 'FOLDER-MARKER', { name: 'visible', description: 'd' });
    skill(projectBase(m), 'odd folder', {});
    skill(m.claudeDir, 'mine', {});
    skill(withPlugin(m), 'format', {});
    const rows = await skills(m);
    const text = JSON.stringify(rows);
    for (const marker of [root, 'SKILL.md', 'demo-market/demo-tools', '.claude']) assert.ok(!text.includes(marker), marker);
    assert.deepEqual(rows.map((r) => r.name), ['FOLDER-MARKER', 'mine', 'odd folder', 'format']);
    const base = ['description', 'modelInvocable', 'name', 'sources', 'userInvocable'];
    assert.deepEqual(rows.map((r) => Object.keys(r).sort()), [
      [...base, 'menuName'].sort(), base, [...base, 'settable'].sort(), [...base, 'plugin'].sort(),
    ], 'a settable row has no settable field; menuName only when the frontmatter name differs');
  });

  test('(+) the key is the folder: a name that differs is menuName; two folders with one name are two rows; a folder named like another row\'s name does not collide', async () => {
    const m = machine();
    skill(projectBase(m), 'odd-folder', { name: 'odd-name', description: 'Odd' });
    skill(projectBase(m), 'twin-a', { name: 'twin', description: 'A' });
    skill(projectBase(m), 'twin-b', { name: 'twin', description: 'B' });
    skill(projectBase(m), 'alpha', { name: 'beta', description: 'alpha folder' });
    skill(projectBase(m), 'beta', { name: 'gamma', description: 'beta folder' });
    skill(m.claudeDir, 'odd-name', { description: 'User odd-name folder' });
    const rows = await skills(m);
    assert.deepEqual(rows.map((r) => [r.name, r.menuName ?? null, r.sources, r.description]), [
      ['alpha', 'beta', ['project'], 'alpha folder'], ['beta', 'gamma', ['project'], 'beta folder'],
      ['odd-folder', 'odd-name', ['project'], 'Odd'], ['odd-name', null, ['user'], 'User odd-name folder'],
      ['twin-a', 'twin', ['project'], 'A'], ['twin-b', 'twin', ['project'], 'B'],
    ]);
    assert.deepEqual(rows.map((r) => collect.skillDetails(r).folder), ['alpha', 'beta', 'odd-folder', null, 'twin-a', 'twin-b']);
  });

  test('(+) a user and a project folder of one name are one row; its menuName comes from the project\'s header, as the rest does', async () => {
    const m = machine();
    skill(m.claudeDir, 'both', { name: 'user-menu', description: 'Mine' });
    skill(projectBase(m), 'both', { name: 'project-menu', description: 'Theirs' });
    skill(m.claudeDir, 'plain-here', { name: 'user-only-menu' });
    skill(projectBase(m), 'plain-here', {});
    const rows = await skills(m);
    assert.deepEqual(rows.map((r) => [r.name, r.menuName ?? null, r.sources, r.description]), [
      ['both', 'project-menu', ['user', 'project'], 'Theirs'], ['plain-here', null, ['user', 'project'], ''],
    ]);
    assert.deepEqual(collect.skillDetails(rows[0]).headers.map((h) => [h.source, h.name]), [['user', 'both'], ['project', 'both']]);
  });

  // 0.6.0 (PS, P2AF): only listSkills changed its key; the palette still names a skill by its frontmatter name
  test('(+) the palette is unchanged: it lists the frontmatter name (`/odd-name`), while listSkills keys the same skill by its folder', async () => {
    const m = machine();
    skill(projectBase(m), 'odd-folder', { name: 'odd-name', description: 'Odd' });
    skill(m.claudeDir, 'plain', { description: 'Plain' });
    assert.deepEqual(nonBuiltin(await list(m, { project: true })), [
      { name: 'odd-name', description: 'Odd', argHint: '', source: 'project' },
      { name: 'plain', description: 'Plain', argHint: '', source: 'user' },
    ]);
    assert.deepEqual((await skills(m)).map((r) => [r.name, r.menuName ?? null]), [['odd-folder', 'odd-name'], ['plain', null]]);
  });

  test('(\u2212) the palette does not list a skill by its folder when the frontmatter names it otherwise', async () => {
    const m = machine();
    skill(projectBase(m), 'odd-folder', { name: 'odd-name' });
    const got = names(nonBuiltin(await list(m, { project: true })));
    assert.deepEqual(got, ['odd-name']);
    assert.equal(got.includes('odd-folder'), false);
  });

  test('(\u2212) at most 500 rows: user and project rows first, then plugin rows', async () => {
    const m = machine();
    const plug = withPlugin(m);
    for (let i = 0; i < 200; i++) {
      skill(m.claudeDir, `u${String(i).padStart(3, '0')}`, {});
      skill(projectBase(m), `p${String(i).padStart(3, '0')}`, {});
      skill(plug, `g${String(i).padStart(3, '0')}`, {});
    }
    const rows = await skills(m);
    assert.equal(rows.length, 500);
    assert.equal(rows.filter((r) => r.plugin).length, 100);
    assert.deepEqual([rows[0].name, rows[399].name, rows[400].name, rows[499].name], ['p000', 'u199', 'g000', 'g099']);
  });
});
