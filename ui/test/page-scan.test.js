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
function filesNaming(dir, what, root = REPO) {
  return listed(dir, '', root).filter((file) => {
    const text = read(file, root);
    return typeof what === 'string' ? text.includes(what) : what.test(text);
  });
}

const FETCH_OR_SECRET = /\bfetch\s*\(|XMLHttpRequest|WebSocket|EventSource|document\.cookie|window\.name/;
const BANNED_WORD = new RegExp('pony' + 'tail', 'i');

// A `url(`, an `@import` or a string of `image-set(` that does not start with ./ or ../ leaves the page's own files.
const NOT_LOCAL = [/url\((?!\s*["']?\.{1,2}\/)/gi, /@import(?!\s*(?:url\(|["']\.{1,2}\/))/gi];
const IMAGE_SET = /image-set\(([^;{}]*)/gi;
// The strings of an image-set, without those of type() and url(): the first are no address, the second are checked above.
const remoteString = (body) =>
  [...body.replace(/(?:type|url)\([^)]*\)/gi, '').matchAll(/(["'])(.*?)\1/g)].some((m) => !/^\.{1,2}\//.test(m[2]));

function remoteRefs(css) {
  const found = NOT_LOCAL.flatMap((re) => [...css.matchAll(re)]);
  found.push(...[...css.matchAll(IMAGE_SET)].filter((m) => remoteString(m[1])));
  return found.map((m) => ({ line: css.slice(0, m.index).split('\n').length }));
}

// The bundled fonts, their licences and their list, by their exact names; fonts.test.js checks what they hold.
const FONT_FILES = new Set(
  ['inter.woff2', 'jetbrains-mono.ttf', 'LICENSE-Inter.txt', 'LICENSE-JetBrainsMono.txt', 'fonts.json'].map(
    (name) => `fonts/${name}`,
  ),
);

/** What `ui/src` may hold: folders, regular .js, .css and .html files, FONT_FILES, and index.html as the only page. */
function strays(root) {
  const walk = (dir) =>
    fs.readdirSync(path.join(root, dir), { withFileTypes: true }).flatMap((entry) => {
      const name = dir ? `${dir}/${entry.name}` : entry.name;
      if (entry.isDirectory()) return walk(name);
      const page = entry.name.endsWith('.html') && name !== 'index.html';
      const allowed = (/\.(?:js|css|html)$/.test(entry.name) && !page) || FONT_FILES.has(name);
      return entry.isFile() && allowed ? [] : [name];
    });
  return walk('').sort();
}

test('(+) the scans read the files of ui/src', () => {
  assert.ok(listed('ui/src', '.js').includes('ui/src/shared/dom.js'));
  assert.deepEqual(listed('ui/src', '.html'), ['ui/src/index.html']);
  assert.ok(listed('ui/src', '.css').includes('ui/src/styles/index.css'));
});

test('(+) ui/src holds only regular .js, .css, .html and font files, and one page', () => {
  assert.deepEqual(strays(path.join(REPO, 'ui', 'src')), []);
});

test('(−) a link, another type and a second page are strays', () => {
  const root = path.join(tmp, 'strays');
  fs.mkdirSync(path.join(root, 'a'), { recursive: true });
  for (const name of ['index.html', 'a/ok.js', 'a/ok.css', 'a/x.mjs', 'a/x.svg', 'a/x.htm', 'a/index.html']) {
    fs.writeFileSync(path.join(root, name), '');
  }
  fs.symlinkSync(path.join(root, 'a', 'ok.js'), path.join(root, 'a', 'link.js'));
  fs.symlinkSync(path.join(root, 'a'), path.join(root, 'folder'));
  assert.deepEqual(strays(root), ['a/index.html', 'a/link.js', 'a/x.htm', 'a/x.mjs', 'a/x.svg', 'folder']);
});

test('(−) a font file is allowed only by its exact name in fonts/', () => {
  const root = path.join(tmp, 'fonts');
  for (const dir of ['fonts', 'a']) fs.mkdirSync(path.join(root, dir), { recursive: true });
  const names = ['fonts/inter.woff2', 'fonts/fonts.json', 'fonts/other.woff2', 'fonts/x.json', 'a/inter.woff2'];
  for (const name of names) fs.writeFileSync(path.join(root, name), '');
  assert.deepEqual(strays(root), ['a/inter.woff2', 'fonts/other.woff2', 'fonts/x.json']);
});

test('(+) no file of ui/src has a DOM sink', () => assert.deepEqual(faultsOf('ui/src', '.js', sinks), []));

test('(+) the fake and its preview have no DOM sink and no markup fault', () => {
  assert.ok(listed('ui/dev', '.js').includes('ui/dev/fake-host.js'));
  assert.deepEqual(faultsOf('ui/dev', '.js', sinks), []);
  assert.deepEqual(listed('ui/dev', '.html'), ['ui/dev/index.html', 'ui/dev/sheet.html']);
  assert.deepEqual(faultsOf('ui/dev', '.html', markupFaults), []);
});

test('(−) no file of ui/src names the control sheet of ui/dev', () => {
  assert.deepEqual(filesNaming('ui/src', /sheet\.(?:html|js)|dev\/sheet/), []);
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
  assert.deepEqual(
    found,
    SINK_LINES.map(([, sink], i) => ({ line: i + 1, sink })),
  );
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

test('(−) the scanner finds the spellings around a named sink', () => {
  const lines = [
    "el.setAttribute('STYLE', x);",
    "el.setAttributeNS(null, 'style', x);",
    "el['style'] = x;",
    "el['cssText'] = x;",
    'new window.Function(x);',
    '(0, eval)(x);',
    'frame.srcdoc = x;',
    'window.open(x);',
  ];
  const sink = ["setAttribute('style'", "setAttribute('style'", '.style =', '.cssText', 'new Function', 'eval('];
  sink.push('.srcdoc =', 'window.open(');
  const found = sinks(lines.join('\n'));
  assert.deepEqual(
    found,
    sink.map((name, i) => ({ line: i + 1, sink: name })),
  );
});

const HOST_TAGS = 'script style iframe frame object embed base meta link template noscript'.split(' ');

test('(−) the scanner finds an element of a tag that loads or runs something', () => {
  const lines = HOST_TAGS.flatMap((t) => [
    `document.createElement('${t}');`,
    `doc.createElement("${t.toUpperCase()}", x);`,
    `document.createElementNS(SVG, \`${t}\`);`,
  ]);
  const found = sinks(lines.join('\n')).map((f) => f.line);
  assert.deepEqual(
    found,
    lines.map((_, i) => i + 1),
  );
});

test('(+) safe code is no sink', () => {
  const code = [
    'el.textContent = x;',
    "el.style.setProperty('--w', x);",
    'const same = el.style === other;',
    "el.setAttribute('class', x);",
    'setTimeout(() => x(), 1);',
    'isFunction(x); retrieval(x);',
    "document.createElement('p'); document.createElement(tag); doc.createElementNS(SVG, 'path');",
    "el.srcdoc === x; el['style'] === other; dialog.open();",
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

test('(−) a rule holds in any case, with blanks in a scheme and on a prefixed href', () => {
  const samples = [
    ['<button ONCLICK="x()">x</button>', 'event attribute'],
    ['<p STYLE="color: red">x</p>', 'style attribute'],
    ['<STYLE>p {}</STYLE>', '<style>'],
    ['<a href="java\tscript:x">x</a>', 'javascript: URL'],
    ['<a href=" java script:x">x</a>', 'javascript: URL'],
    ['<use xlink:href="https://example.test/a.svg"></use>', 'remote address'],
  ];
  for (const [bad, fault] of samples) assert.deepEqual(markupFaults(page(bad)), [{ line: 2, fault }], bad);
});

test('(−) a tag that cannot be read is a fault, whatever follows it', () => {
  const probes = [
    [`<p title=it's onclick="x()">`, `<p title='a'>`],
    ['<p data-a=a"b style=color:red>', '<p title="a">'],
    ['<p title="a>', ''],
  ];
  for (const [bad, next] of probes) {
    assert.deepEqual(markupFaults(bad), [{ line: 1, fault: 'unreadable tag' }], bad);
    assert.deepEqual(markupFaults(`${bad}\n${next}`), [{ line: 1, fault: 'unreadable tag' }], bad);
    assert.deepEqual(markupFaults(page(bad)), [{ line: 2, fault: 'unreadable tag' }], bad);
  }
});

test('(−) every pair of a repeated attribute is checked', () => {
  const bad = ['<a href="https://example.test/" href="#/x">x</a>', '<a href="#/x" href="https://example.test/">x</a>'];
  for (const tag of bad) assert.deepEqual(markupFaults(page(tag)), [{ line: 2, fault: 'remote address' }], tag);
});

test('(+) a comment, the doctype and a tag name inside a quoted value are no fault', () => {
  const fine = [
    '<!doctype html>',
    '<!-- it\'s a "comment" -->',
    '<p title="<b onclick=x>" data-a=\'it"s\' data-b=a?b=c hidden>x</p>',
    '<br/>\n<p\n  class="a"\n>x</p >',
  ];
  for (const html of fine) assert.deepEqual(markupFaults(page(html)), [], html);
});

test('(−) a long tag that cannot be read is found at once', () => {
  const tag = `<p ${'data-aaaaaaaaaaaaaaaa=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb '.repeat(40)}"`;
  assert.deepEqual(markupFaults(tag), [{ line: 1, fault: 'unreadable tag' }]);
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

test('(+) no page file fetches or stores secrets', () => {
  assert.deepEqual(filesNaming('ui/src', FETCH_OR_SECRET), []);
});

test('(−) a file that fetches, stores secrets or says the banned word is found', () => {
  const root = path.join(tmp, 'words');
  fs.mkdirSync(path.join(root, 'ui'), { recursive: true });
  const calls = ['fetch(u)', 'fetch (u)', 'new XMLHttpRequest()', 'new WebSocket(u)', 'new EventSource(u)'];
  calls.push('document.cookie', 'window.name');
  for (const [i, code] of calls.entries()) fs.writeFileSync(path.join(root, 'ui', `c${i}.js`), `${code};\n`);
  fs.writeFileSync(path.join(root, 'ui', 'ok.js'), 'prefetch(u);\n');
  fs.writeFileSync(path.join(root, 'ui', 'word.js'), `// ${'Pony' + 'Tail'}\n`);
  assert.deepEqual(
    filesNaming('ui', FETCH_OR_SECRET, root),
    calls.map((_, i) => `ui/c${i}.js`),
  );
  assert.deepEqual(filesNaming('ui', BANNED_WORD, root), ['ui/word.js']);
});

test('(+) every sheet uses only local files', () => {
  assert.deepEqual(faultsOf('ui/src', '.css', remoteRefs), []);
});

test('(−) a sheet that loads something else is found', () => {
  const local = '@import "./a.css";\n@import url(../b.css);\np { background: url("./c.png"); }';
  assert.deepEqual(remoteRefs(local), []);
  const faults = ['url(https://example.test/a)', "url('//x')", 'url(/a.png)', 'url(data:x)', '@import "a.css";'];
  faults.push('@import"https://example.test/a.css";', 'p { b: image-set("https://example.test/a" 1x); }');
  faults.push('p { b: -webkit-image-set("./a.png" 1x, "//x" 2x); }');
  for (const bad of faults) assert.deepEqual(remoteRefs(`\n${bad}`), [{ line: 2 }], bad);
});

test('(+) a local file is no remote address, with blanks and in an image-set', () => {
  const local = [
    'p { b: url( "./a.png"); }',
    'p { b: url(\n  ../a.png); }',
    '@import"./a.css";',
    'p { b: image-set("./a.png" type("image/png") 1x, url(./b.png) 2x); content: "a:b"; }',
  ];
  for (const css of local) assert.deepEqual(remoteRefs(css), [], css);
});

test('(−) the word the owner banned is in no file of ui/', () => {
  assert.ok(listed('ui', '').length > 5);
  assert.deepEqual(filesNaming('ui', BANNED_WORD), []);
});
