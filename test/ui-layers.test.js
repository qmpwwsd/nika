// Spec 11.2: the UI's import layers, checked without npm. A module imports only from layers below its own, two
// slices of one layer never import each other, and another slice is entered only through its index.js.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const UI = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'ui');
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'nika-ui-layers-'));
after(() => fs.rmSync(tmp, { recursive: true, force: true }));

/** The layers of ui/src, top to bottom. */
export const UI_LAYERS = ['app', 'pages', 'widgets', 'features', 'entities', 'shared'];
/** The layers that hold one folder per slice; `app` and `shared` have no slices. */
const SLICED = ['pages', 'widgets', 'features', 'entities'];

// Strings are matched first, so a `//` or `/*` inside one is no comment. An escaped character is taken too: `\/*` in a
// regex literal opens none.
const STRING_OR_COMMENT = /(\\.|'(?:\\.|[^'\\\n])*'|"(?:\\.|[^"\\\n])*"|`(?:\\.|[^`\\])*`)|\/\/[^\n]*|\/\*[\s\S]*?\*\//g;
// `import … from` and `export … from`; the side-effect `import '…'`, only where a statement starts, so the string
// 'import' is none; then `import(…)` of a literal.
const FROM = /(?<![.\w$])(?:import|export)\b[^'"`();]*?\bfrom\s*(['"])([^'"\n]*)\1/g;
const SIDE_EFFECT = /(?<=(?:^|[;}])\s*)import\s*(['"])([^'"\n]*)\1/gm;
const DYNAMIC = /(?<![.\w$])import\s*\(\s*(['"`])([^'"`$\n]*)\1/g;

/** The text without its comments; every newline stays, so line numbers hold. */
const stripComments = (text) => text.replace(STRING_OR_COMMENT, (all, code) => code ?? all.replace(/[^\n]/g, ' '));

/** `{ layer, slice }` of a path under `src`; only a sliced layer has a slice. */
function place(src, file) {
  const [layer, slice = ''] = path.relative(src, file).split(path.sep);
  return { layer, slice: SLICED.includes(layer) ? slice : '' };
}

/**
 * The rule that the import of `spec` in `file` breaks, or null. `known` holds every file of `src` in its real case.
 */
function brokenRule(src, known, file, spec) {
  if (!/^\.\.?\//.test(spec)) return 'bare';
  const target = path.resolve(path.dirname(file), spec);
  if (path.relative(src, target).split(path.sep)[0] === '..') return 'outside';
  if (!known.has(target)) return 'missing';
  const from = place(src, file);
  const to = place(src, target);
  const [fromRank, toRank] = [UI_LAYERS.indexOf(from.layer), UI_LAYERS.indexOf(to.layer)];
  // No layer, so no order to check. A .js file there is a `no-layer` finding itself; any other file there passes.
  if (fromRank < 0 || toRank < 0) return null;
  if (toRank < fromRank) return 'upward';
  if (from.layer === to.layer) return from.slice === to.slice ? null : 'same-layer';
  if (!SLICED.includes(to.layer)) return null;
  return target === path.join(src, to.layer, to.slice, 'index.js') ? null : 'not-index';
}

const finding = (file, line, rule, spec) => ({ file, line, rule, spec });

/**
 * Every break of the layer rules in the ui/ tree at `root`, as `{ file, line, rule, spec }`. A finding about where a
 * file or folder lies has line 0 and no spec.
 */
export function checkUiTree(root) {
  const src = path.resolve(root, 'src');
  const shown = (p) => path.relative(root, p).split(path.sep).join('/');
  const entries = fs.readdirSync(src, { recursive: true, withFileTypes: true });
  const at = (e) => path.join(e.parentPath, e.name);
  const known = new Set(entries.filter((e) => e.isFile()).map(at));
  const findings = [];
  for (const layer of SLICED) {
    for (const e of entries.filter((d) => d.parentPath === path.join(src, layer))) {
      if (e.isFile()) findings.push(finding(shown(at(e)), 0, 'no-slice', ''));
      else if (e.isDirectory() && !known.has(path.join(at(e), 'index.js'))) {
        findings.push(finding(shown(at(e)), 0, 'no-index', ''));
      }
    }
  }
  for (const file of [...known].filter((f) => f.endsWith('.js')).sort()) {
    if (!UI_LAYERS.includes(place(src, file).layer)) findings.push(finding(shown(file), 0, 'no-layer', ''));
    const code = stripComments(fs.readFileSync(file, 'utf8'));
    const imports = [FROM, SIDE_EFFECT, DYNAMIC].flatMap((re) => [...code.matchAll(re)]);
    imports.sort((a, b) => a.index - b.index);
    for (const m of imports) {
      const rule = brokenRule(src, known, file, m[2]);
      if (rule) findings.push(finding(shown(file), code.slice(0, m.index).split('\n').length, rule, m[2]));
    }
  }
  return findings;
}

/** A synthetic ui/ tree: `files` maps a path under src/ to its text. */
function tree(files) {
  const root = fs.mkdtempSync(path.join(tmp, 't-'));
  for (const [file, text] of Object.entries(files)) {
    const at = path.join(root, 'src', file);
    fs.mkdirSync(path.dirname(at), { recursive: true });
    fs.writeFileSync(at, text);
  }
  return root;
}

test('(+) the real ui/ tree breaks no layer rule', () => assert.deepEqual(checkUiTree(UI), []));

test('(−) an import from a higher layer is reported', () => {
  const root = tree({
    'shared/a.js': "import { x } from '../features/x/index.js';\n",
    'features/x/index.js': 'export const x = 1;\n',
  });
  assert.deepEqual(checkUiTree(root), [finding('src/shared/a.js', 1, 'upward', '../features/x/index.js')]);
});

test('(−) two slices of one layer never import each other', () => {
  const root = tree({
    'features/a/index.js': "import { b } from '../b/index.js';\nimport { m } from '../b/model.js';\n",
    'features/b/index.js': 'export const b = 1;\n',
    'features/b/model.js': 'export const m = 1;\n',
  });
  assert.deepEqual(checkUiTree(root), [
    finding('src/features/a/index.js', 1, 'same-layer', '../b/index.js'),
    finding('src/features/a/index.js', 2, 'same-layer', '../b/model.js'),
  ]);
});

test('(−) a deep import into another slice is reported; its index.js is the only door', () => {
  const root = tree({
    'widgets/w/index.js': "import { e } from '../../entities/e/index.js';\n",
    'widgets/w/x.js': "import { m } from '../../entities/e/model.js';\n",
    'entities/e/index.js': "export { m as e } from './model.js';\n",
    'entities/e/model.js': 'export const m = 1;\n',
  });
  assert.deepEqual(checkUiTree(root), [finding('src/widgets/w/x.js', 1, 'not-index', '../../entities/e/model.js')]);
});

test('(−) a bare specifier is reported (no npm)', () => {
  const root = tree({ 'shared/a.js': "import x from 'lodash';\nimport y from '/src/shared/b.js';\n" });
  assert.deepEqual(checkUiTree(root), [
    finding('src/shared/a.js', 1, 'bare', 'lodash'),
    finding('src/shared/a.js', 2, 'bare', '/src/shared/b.js'),
  ]);
});

test('(+) export-from and dynamic import() are read too, and imports inside one slice are free', () => {
  const root = tree({
    'app/index.js': "export * from '../pages/p/index.js';\nimport('../shared/a.js');\n",
    'app/boot.js': 'export const url = import.meta.url;\n',
    'pages/p/index.js': "export { view } from './view.js';\n",
    'pages/p/view.js': "import {\n  a,\n} from '../../shared/a.js';\nimport * as own from './parts/row.js';\n",
    'pages/p/parts/row.js': "export const row = () => import('../index.js');\n",
    'shared/a.js': "export const a = 'a';\n",
  });
  assert.deepEqual(checkUiTree(root), []);
});

test('(−) a bad export-from or dynamic import() is reported, in line order', () => {
  const root = tree({
    'shared/a.js': [
      "export const lazy = () => import('../app/index.js');",
      "export * as ns from 'lodash';",
      'export const other = () => import(`../app/other.js`, { with: {} });',
      'export {',
      '  x,',
      "} from '../app/x.js';",
    ].join('\n'),
    'app/index.js': '',
    'app/other.js': '',
    'app/x.js': '',
  });
  assert.deepEqual(checkUiTree(root), [
    finding('src/shared/a.js', 1, 'upward', '../app/index.js'),
    finding('src/shared/a.js', 2, 'bare', 'lodash'),
    finding('src/shared/a.js', 3, 'upward', '../app/other.js'),
    finding('src/shared/a.js', 4, 'upward', '../app/x.js'),
  ]);
});

test('(+) commented-out imports are not read', () => {
  const root = tree({
    'shared/a.js': [
      "// import x from 'lodash';",
      "/* export * from '../app/index.js';",
      "   import('lodash');",
      "import 'lodash'; */",
      'export const a = 1;',
    ].join('\n'),
  });
  assert.deepEqual(checkUiTree(root), []);
});

test('(−) a // or /* inside a string or a regex hides nothing, and block comments keep the line numbers', () => {
  const root = tree({
    'shared/a.js': [
      '/* one',
      '   two */',
      "export const types = 'image/*';",
      "export const trim = (u) => u.replace(/\\/*$/, '');",
      "export const lazy = () => ['https://example.test', import('lodash')]; /* end */",
    ].join('\n'),
  });
  assert.deepEqual(checkUiTree(root), [finding('src/shared/a.js', 5, 'bare', 'lodash')]);
});

test('(−) a side-effect import is read too', () => {
  const root = tree({
    'shared/a.js': "import '../app/x.js';\nexport const a = 1; import \"../app/y.js\";\n",
    'app/x.js': '',
    'app/y.js': '',
  });
  assert.deepEqual(checkUiTree(root), [
    finding('src/shared/a.js', 1, 'upward', '../app/x.js'),
    finding('src/shared/a.js', 2, 'upward', '../app/y.js'),
  ]);
});

test("(+) the word 'import' in a string is no side-effect import", () => {
  const root = tree({
    'shared/a.js': [
      "export const kinds = ['import', 'export'];",
      "export const is = (k) => k === 'import' || k === 'x';",
    ].join('\n'),
  });
  assert.deepEqual(checkUiTree(root), []);
});

test('(+) a deep import into shared/ or app/ is allowed: those layers have no slices', () => {
  const root = tree({
    'app/index.js': "import { r } from './boot/router.js';\n",
    'app/boot/router.js': "export { t as r } from '../../shared/dom/text.js';\n",
    'features/a/index.js': "import { t } from '../../shared/dom/text.js';\n",
    'shared/dom/text.js': 'export const t = 1;\n',
  });
  assert.deepEqual(checkUiTree(root), []);
});

test('(−) a specifier that resolves outside ui/src is reported', () => {
  const root = tree({ 'app/a.js': "import x from '../../x.js';\n", '../x.js': '' });
  assert.deepEqual(checkUiTree(root), [finding('src/app/a.js', 1, 'outside', '../../x.js')]);
});

test('(−) a specifier that resolves to no file is reported', () => {
  const root = tree({
    'app/a.js': "import x from '../shared/nope.js';\nimport y from '../shared/dom';\n",
    'shared/dom/text.js': '',
  });
  assert.deepEqual(checkUiTree(root), [
    finding('src/app/a.js', 1, 'missing', '../shared/nope.js'),
    finding('src/app/a.js', 2, 'missing', '../shared/dom'),
  ]);
});

test('(−) a path in the wrong case resolves to no file, on a case-insensitive disk too', () => {
  const root = tree({ 'shared/a.js': "import '../App/x.js';\n", 'app/x.js': '' });
  assert.deepEqual(checkUiTree(root), [finding('src/shared/a.js', 1, 'missing', '../App/x.js')]);
});

test('(−) a .js file in no layer is reported', () => {
  const root = tree({ 'main.js': '', 'utils/x.js': '' });
  assert.deepEqual(checkUiTree(root), [
    finding('src/main.js', 0, 'no-layer', ''),
    finding('src/utils/x.js', 0, 'no-layer', ''),
  ]);
});

test('(−) a file directly in a sliced layer is reported', () => {
  const root = tree({ 'features/loose.css': '', 'features/loose.js': 'export const x = 1;\n' });
  assert.deepEqual(checkUiTree(root), [
    finding('src/features/loose.css', 0, 'no-slice', ''),
    finding('src/features/loose.js', 0, 'no-slice', ''),
  ]);
});

test('(−) a slice without index.js is reported', () => {
  // The folders under app/ and shared/ are not slices, so they need no index.js.
  const root = tree({
    'app/boot/x.js': 'export const x = 1;\n',
    'shared/dom/text.js': 'export const t = 1;\n',
    'features/a/x.js': 'export const x = 1;\n',
  });
  assert.deepEqual(checkUiTree(root), [finding('src/features/a', 0, 'no-index', '')]);
});
