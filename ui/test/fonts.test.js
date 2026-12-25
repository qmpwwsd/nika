// The two fonts the page carries: the approved bytes, their licences, and no other source of a font.
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { parseSheet } from './contrast.js';
import { filesOf } from './scan.js';

const SRC = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'src');
const FONTS = path.join(SRC, 'fonts');
const FONT_SHEET = 'styles/fonts.css';
const LIMIT = 1024 * 1024;
const FONT_FILE = /\.(?:woff2?|ttf|otf|ttc|eot)(?:[?#]|$)/i;
// The first bytes of each type the page may carry, and the `format()` that names it. No other extension passes.
const TYPES = {
  '.woff2': { magic: '774f4632', format: 'woff2' },
  '.ttf': { magic: '00010000', format: 'truetype' },
};

const read = (name) => fs.readFileSync(path.join(FONTS, name));
const manifest = () => JSON.parse(read('fonts.json').toString('utf8'));
const listed = () => manifest().map(({ file }) => file);

function hasTypeBytes(name, bytes) {
  const type = Object.hasOwn(TYPES, path.extname(name)) ? TYPES[path.extname(name)] : null;
  return type !== null && bytes.subarray(0, 4).toString('hex') === type.magic;
}

const SHEETS = filesOf(SRC, '.css').map((file) => ({
  file: path.relative(SRC, file).split(path.sep).join('/'),
  ...parseSheet(fs.readFileSync(file, 'utf8')),
}));

const urlsIn = (value) => [...value.matchAll(/url\(\s*(["']?)([^"')]*)\1\s*\)/gi)].map((found) => found[2]);
const unquoted = (value) => value.replace(/^(["'])(.*)\1$/, '$2');
const facesOf = (sheets) => sheets.flatMap(({ rules }) => rules.filter((rule) => rule.selector === '@font-face'));
const familiesOf = (faces) => faces.map(({ decls }) => unquoted(Object.fromEntries(decls)['font-family'] ?? ''));

/** Whether `target`, in the sheet `file`, is one of `names` in the fonts folder. */
function isListedFont(file, target, names) {
  if (!/^\.\.?\//.test(target)) return false;
  const found = path.posix.join(path.posix.dirname(file), target);
  return names.some((name) => found === `fonts/${name}`);
}

/** Why one `@font-face` rule may load something other than a listed file of the fonts folder. */
function faceFaults(file, { decls }, names) {
  const sources = decls.filter(([name]) => name === 'src').map(([, value]) => value);
  const found = sources.length === 1 ? /^url\(([^"'()\s]+)\) format\("([a-z0-9]+)"\)$/.exec(sources[0]) : null;
  if (!found) return [`${file}: src is not one url() with its format()`];
  const [, target, format] = found;
  if (!isListedFont(file, target, names)) return [`${file}: ${target} is no listed font`];
  return TYPES[path.extname(target)]?.format === format ? [] : [`${file}: ${target} is not ${format}`];
}

/** Each way the sheets take a font from anywhere but the listed files, or declare one outside the font sheet. */
function fontFaults(sheets, names) {
  return sheets.flatMap(({ file, imports, rules }) => {
    const imported = imports.filter((target) => FONT_FILE.test(target)).map((target) => `${file}: @import ${target}`);
    const found = rules.flatMap((rule) => {
      const faults = rule.selector === '@font-face' ? faceFaults(file, rule, names) : [];
      if (rule.selector === '@font-face' && file !== FONT_SHEET) faults.push(`${file}: @font-face`);
      const targets = rule.decls.flatMap(([, value]) => urlsIn(value));
      const fonts = targets.filter((target) => FONT_FILE.test(target) || /^data:(?:font|application)\//i.test(target));
      const outside = fonts.filter((target) => !isListedFont(file, target, names));
      return [...faults, ...outside.map((target) => `${file}: url(${target})`)];
    });
    return [...imported, ...found];
  });
}

/** Each file of `files`, relative to ui/src, that is a font outside the list or a stranger in the fonts folder. */
function unlisted(files, entries) {
  const names = entries.map(({ file }) => file);
  const allowed = new Set(['fonts.json', ...names, ...entries.map(({ licence }) => licence)].map((n) => `fonts/${n}`));
  return files.filter((file) => (file.startsWith('fonts/') || FONT_FILE.test(file)) && !allowed.has(file));
}

const sample = (css, file = FONT_SHEET) => [{ file, ...parseSheet(css) }];

test('(+) each font file has the SHA-256 of fonts.json and the first bytes of its type', () => {
  assert.deepEqual(manifest(), [
    {
      file: 'inter.woff2',
      family: 'Inter',
      version: '4.1',
      source: 'https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip',
      licence: 'LICENSE-Inter.txt',
      sha256: '693b77d4f32ee9b8bfc995589b5fad5e99adf2832738661f5402f9978429a8e3',
    },
    {
      file: 'jetbrains-mono.ttf',
      family: 'JetBrains Mono',
      version: '2.304',
      source: 'https://github.com/JetBrains/JetBrainsMono/releases/download/v2.304/JetBrainsMono-2.304.zip',
      licence: 'LICENSE-JetBrainsMono.txt',
      sha256: '662a196d58f1183bf2d77428b6d5283fe3f45161ab021bea4036bc98e5cac016',
    },
  ]);
  for (const { file, sha256 } of manifest()) {
    const bytes = read(file);
    assert.equal(crypto.createHash('sha256').update(bytes).digest('hex'), sha256, file);
    assert.ok(hasTypeBytes(file, bytes), file);
  }
});

test('(−) other first bytes and any other extension are refused', () => {
  const woff2 = Buffer.from('wOF2....');
  const ttf = Buffer.from([0, 1, 0, 0, 0]);
  assert.ok(hasTypeBytes('a.woff2', woff2) && hasTypeBytes('a.ttf', ttf));
  assert.ok(!hasTypeBytes('a.woff2', ttf) && !hasTypeBytes('a.ttf', woff2));
  for (const name of ['a.woff', 'a.otf', 'a.WOFF2', 'a', 'a.constructor']) {
    assert.ok(!hasTypeBytes(name, woff2) && !hasTypeBytes(name, ttf), name);
  }
});

test('(+) each family has its licence file with "SIL OPEN FONT LICENSE Version 1.1"', () => {
  for (const { family, licence } of manifest()) {
    assert.ok(read(licence).toString('utf8').includes('SIL OPEN FONT LICENSE Version 1.1'), family);
  }
});

test('(+) fonts.css declares the two faces from the two files', () => {
  const { imports, rules } = SHEETS.find(({ file }) => file === FONT_SHEET) ?? { imports: null, rules: [] };
  assert.deepEqual(imports, []);
  const face = (family, weight, src) => ({
    at: [],
    selector: '@font-face',
    decls: [
      ['font-family', `"${family}"`],
      ['font-weight', weight],
      ['font-display', 'block'],
      ['src', src],
    ],
  });
  assert.deepEqual(rules, [
    face('Inter', '100 900', 'url(../fonts/inter.woff2) format("woff2")'),
    face('JetBrains Mono', '100 800', 'url(../fonts/jetbrains-mono.ttf) format("truetype")'),
  ]);
});

test('(+) fonts.css, fonts.json and the font tokens name the same families', () => {
  const tokens = SHEETS.find(({ file }) => file === 'styles/tokens.css').rules.flatMap(({ decls }) => decls);
  const firsts = ['--font-ui', '--font-mono'].map((token) => {
    const [, value] = tokens.find(([name]) => name === token);
    return unquoted(value.split(',')[0].trim());
  });
  const wanted = manifest().map(({ family }) => family);
  assert.deepEqual(familiesOf(facesOf(SHEETS)).sort(), [...wanted].sort());
  assert.deepEqual(firsts.sort(), [...wanted].sort());
});

test('(−) no font comes from anywhere but ui/src/fonts, and no file there is unlisted', () => {
  assert.deepEqual(fontFaults(SHEETS, listed()), []);
  const files = filesOf(SRC, '').map((file) => path.relative(SRC, file).split(path.sep).join('/'));
  assert.deepEqual(unlisted(files, manifest()), []);
});

test('(−) a font from elsewhere, an unlisted file and a face outside fonts.css are found', () => {
  const names = ['inter.woff2', 'jetbrains-mono.ttf'];
  const face = (src) => `@font-face { font-family: "Inter"; src: ${src}; }`;
  const good = face('url(../fonts/inter.woff2) format("woff2")');
  assert.deepEqual(fontFaults(sample(good), names), []);
  const bad = [
    face('local("Inter")'),
    face('url(https://example.test/inter.woff2) format("woff2")'),
    face('url(//example.test/inter.woff2) format("woff2")'),
    face('url("data:font/woff2;base64,AAAA") format("woff2")'),
    'a { x: url("data:font/woff2;base64,AAAA"); }',
    face('url(../fonts/other.woff2) format("woff2")'),
    face('url(../fonts/../inter.woff2) format("woff2")'),
    face('url(./fonts/inter.woff2) format("woff2")'),
    face('url(../fonts/inter.woff2) format("truetype")'),
    face('url(../fonts/inter.woff2) format("woff2"), local("Inter")'),
    `@font-face { src: url(../fonts/inter.woff2) format("woff2"); src: local("Inter"); }`,
    '@font-face { font-family: "Inter"; }',
    'a { x: url("../elsewhere.ttf"); }',
    '@import "./inter.woff2";',
  ];
  for (const css of bad) assert.notDeepEqual(fontFaults(sample(css), names), [], css);
  assert.deepEqual(fontFaults(sample(good, 'styles/base.css'), names), ['styles/base.css: @font-face']);
  const entries = [{ file: 'inter.woff2', licence: 'LICENSE-Inter.txt' }];
  const files = ['fonts/inter.woff2', 'fonts/LICENSE-Inter.txt', 'fonts/fonts.json', 'styles/base.css'];
  assert.deepEqual(unlisted([...files, 'fonts/a.txt', 'app/b.ttf'], entries), ['fonts/a.txt', 'app/b.ttf']);
});

test('(−) the two files together stay under 1 MiB', () => {
  const sizes = listed().map((name) => read(name).length);
  assert.equal(sizes.length, 2);
  assert.ok(sizes[0] + sizes[1] < LIMIT, String(sizes));
});
