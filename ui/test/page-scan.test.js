// What no file of the 1.0 page may hold. The files are read from ui/src itself, so a new file is covered without an edit.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { filesOf, markupFaults, sinks } from './scan.js';

const REPO = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'nika-page-scan-'));
after(() => fs.rmSync(tmp, { recursive: true, force: true }));

const read = (file, root = REPO) => fs.readFileSync(path.resolve(root, file), 'utf8');

/** The files under `dir` with `ext`, as sorted paths relative to `root` with `/`. */
function listed(dir, ext, root = REPO) {
  const files = filesOf(path.join(root, dir), ext);
  return files.map((f) => path.relative(root, f).split(path.sep).join('/'));
}

/** Every fault `scan` finds in the files under `dir`, each with its file. */
function faultsOf(dir, ext, scan, root = REPO) {
  return listed(dir, ext, root).flatMap((file) => scan(read(file, root)).map((found) => ({ file, ...found })));
}

/** The files under `dir` whose text holds `what`, a string or a regular expression without the `g` flag. */
function filesNaming(dir, what) {
  return listed(dir, '').filter((file) => {
    const text = read(file);
    return typeof what === 'string' ? text.includes(what) : what.test(text);
  });
}

// A `url(` or an `@import` that does not start with ./ or ../ leaves the page's own files.
const NOT_LOCAL = [/url\(\s*(?!["']?\.{1,2}\/)/gi, /@import\s+(?!url\()(?!["']\.{1,2}\/)/gi];

function remoteRefs(css) {
  const found = NOT_LOCAL.flatMap((re) => [...css.matchAll(re)]);
  return found.map((m) => ({ line: css.slice(0, m.index).split('\n').length }));
}

test('(+) the scans read the files of ui/src', () => {
  assert.ok(listed('ui/src', '.js').includes('ui/src/shared/dom.js'));
  assert.deepEqual(listed('ui/src', '.html'), ['ui/src/index.html']);
  assert.deepEqual(listed('ui/src', '.css'), ['ui/src/styles/index.css']);
});

test('(+) no file of ui/src has a DOM sink', () => assert.deepEqual(faultsOf('ui/src', '.js', sinks), []));

test('(+) the fake and its preview have no DOM sink and no markup fault', () => {
  assert.ok(listed('ui/dev', '.js').includes('ui/dev/fake-host.js'));
  assert.deepEqual(faultsOf('ui/dev', '.js', sinks), []);
  assert.deepEqual(listed('ui/dev', '.html'), ['ui/dev/index.html']);
  assert.deepEqual(faultsOf('ui/dev', '.html', markupFaults), []);
});

const SINK_LINES = [
  ['el.innerHTML = x;', 'innerHTML'],
  ['el.outerHTML = x;', 'outerHTML'],
  ["el.insertAdjacentHTML('beforeend', x);", 'insertAdjacentHTML'],
  ['document.write(x);', 'document.write'],
  ['range.createContextualFragment(x);', 'createContextualFragment'],
  ['new DOMParser();', 'DOMParser'],
  ['el.setHTMLUnsafe(x);', 'setHTMLUnsafe'],
  ['eval(x);', 'eval('],
  ['new Function(x);', 'new Function'],
  ["el.setAttribute('style', x);", "setAttribute('style'"],
  ['el.style.cssText = x;', '.cssText'],
  ['el.style = x;', '.style ='],
  ["setTimeout('x()', 1);", "setTimeout('"],
];

test('(−) the scanner finds each sink', () => {
  const found = sinks(SINK_LINES.map(([code]) => code).join('\n'));
  assert.deepEqual(found, SINK_LINES.map(([, sink], i) => ({ line: i + 1, sink })));
});

test('(−) the scanner finds the other spellings of a sink', () => {
  const lines = [
    'document.writeln(x);',
    'Function(x)();',
    'el.setAttribute(\n  "style", x);',
    'el.style += x;',
    'setInterval(`x()`, 1);',
  ];
  const found = sinks(lines.join('\n')).map((f) => f.line);
  assert.deepEqual(found, [1, 2, 3, 5, 6]);
});

test('(+) safe code is no sink', () => {
  const code = [
    'el.textContent = x;',
    "el.style.setProperty('--w', x);",
    'const same = el.style === other;',
    "el.setAttribute('class', x);",
    'setTimeout(() => x(), 1);',
    'isFunction(x); retrieval(x);',
  ];
  assert.deepEqual(sinks(code.join('\n')), []);
});

test('(+) index.html has one module script, linked sheets and nothing inline', () => {
  const html = read('ui/src/index.html');
  assert.deepEqual(markupFaults(html), []);
  assert.equal([...html.matchAll(/<script type="module" src="app\/index\.js"><\/script>/g)].length, 1);
  assert.match(html, /<link rel="stylesheet" href="styles\/index\.css">/);
});

test('(+) every html file of ui/src is free of markup faults', () => {
  assert.deepEqual(faultsOf('ui/src', '.html', markupFaults), []);
});

/** A clean page with `bad` on line 2. */
const page = (bad) =>
  `<link rel="stylesheet" href="a.css">\n${bad}\n<script type="module" src="app/index.js"></script>\n`;

test('(−) the markup scanner finds each fault', () => {
  const samples = [
    ['<script>x</script>', 'inline script'],
    ['<style>p {}</style>', '<style>'],
    ['<p style="color: red">x</p>', 'style attribute'],
    ['<button onclick="x()">x</button>', 'event attribute'],
    ['<img/onerror=x src="a.png">', 'event attribute'],
    ['<a href="javascript:x">x</a>', 'javascript: URL'],
    ['<img src="http://example.test/a.png">', 'remote address'],
    ["<a href='https://example.test/'>x</a>", 'remote address'],
    ['<img src=//example.test/a.png>', 'remote address'],
    ['@import url(a.css);', '@import'],
  ];
  for (const [bad, fault] of samples) assert.deepEqual(markupFaults(page(bad)), [{ line: 2, fault }], bad);
});

test('(−) a second script and a script that is no module are faults', () => {
  const second = page('<script type="module" src="b.js"></script>');
  assert.deepEqual(markupFaults(second), [{ line: 3, fault: 'second script' }]);
  assert.deepEqual(markupFaults('<script src="a.js"></script>'), [{ line: 1, fault: 'script not a module' }]);
  const withBody = '<script type="module" src="a.js">x()</script>';
  assert.deepEqual(markupFaults(withBody), [{ line: 1, fault: 'inline script' }]);
});

test('(−) a fault in a new file is found, with its file and line', () => {
  const dir = path.join(tmp, 'ui', 'src', 'pages', 'new');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'view.js'), '\nel.innerHTML = x;\n');
  assert.deepEqual(faultsOf('ui/src', '.js', sinks, tmp), [
    { file: 'ui/src/pages/new/view.js', line: 2, sink: 'innerHTML' },
  ]);
});

test('(+) only app/index.js names the Tauri global', () => {
  assert.deepEqual(filesNaming('ui/src', '__TAURI__'), ['ui/src/app/index.js']);
});

test('(−) no page file fetches or stores secrets', () => {
  const calls = /\bfetch\(|XMLHttpRequest|WebSocket|EventSource|document\.cookie|window\.name/;
  assert.deepEqual(filesNaming('ui/src', calls), []);
});

test('(+) every sheet uses only local files', () => {
  assert.deepEqual(faultsOf('ui/src', '.css', remoteRefs), []);
});

test('(−) a sheet that loads something else is found', () => {
  const local = '@import "./a.css";\n@import url(../b.css);\np { background: url("./c.png"); }';
  assert.deepEqual(remoteRefs(local), []);
  for (const bad of ['url(https://example.test/a)', "url('//x')", 'url(/a.png)', 'url(data:x)', '@import "a.css";']) {
    assert.deepEqual(remoteRefs(`\n${bad}`), [{ line: 2 }], bad);
  }
});

test('(−) the word the owner banned is in no file of ui/', () => {
  const banned = new RegExp('pony' + 'tail', 'i');
  assert.ok(listed('ui', '').length > 5);
  assert.deepEqual(filesNaming('ui', banned), []);
});
