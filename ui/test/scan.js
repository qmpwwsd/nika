// Finds what no file of the 1.0 page may hold. The text is read as it is, comments included: a sink named in a comment
// is reported too, so nothing hides behind a comment marker inside a string.
import fs from 'node:fs';
import path from 'node:path';

const SINKS = [
  ['innerHTML', /\binnerHTML\b/g],
  ['outerHTML', /\bouterHTML\b/g],
  ['insertAdjacentHTML', /\binsertAdjacentHTML\b/g],
  ['document.write', /\bdocument\s*\.\s*write(?:ln)?\b/g],
  ['createContextualFragment', /\bcreateContextualFragment\b/g],
  ['DOMParser', /\bDOMParser\b/g],
  ['setHTMLUnsafe', /\bsetHTMLUnsafe\b/g],
  ['eval(', /\beval\s*\(/g],
  ['new Function', /\bnew\s+Function\b|(?<![\w$.]|new\s)Function\s*\(/g],
  ["setAttribute('style'", /\bsetAttribute\s*\(\s*["'`]style["'`]/g],
  ['.cssText', /\.cssText\b/g],
  ['.style =', /\.style\s*\+?=(?!=)/g],
  ["setTimeout('", /\bset(?:Timeout|Interval)\s*\(\s*["'`]/g],
];

const lineAt = (text, index) => text.slice(0, index).split('\n').length;

/** Every DOM sink in the JS `text`, as `{ line, sink }` in line order. */
export function sinks(text) {
  const faultsOf = ([sink, re]) => [...text.matchAll(re)].map((m) => ({ line: lineAt(text, m.index), sink }));
  const found = SINKS.flatMap(faultsOf);
  return found.sort((a, b) => a.line - b.line);
}

const TAG = /<([a-zA-Z][^\s/>]*)((?:"[^"]*"|'[^']*'|[^'">])*)>/g;
const ATTRIBUTE = /([^\s/"'=<>]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+)))?/g;

/** The attributes of one tag, as a Map of lower-case name to value. */
function attributes(source) {
  const pairs = [...source.matchAll(ATTRIBUTE)].map((m) => [m[1].toLowerCase(), m[2] ?? m[3] ?? m[4] ?? '']);
  return new Map(pairs);
}

/** The faults of one attribute: an inline style or handler, a script address or a remote one. */
function attributeFaults(name, value) {
  if (name === 'style') return ['style attribute'];
  if (name.startsWith('on')) return ['event attribute'];
  if (/^javascript:/i.test(value.replace(/[\s\p{Cc}]/gu, ''))) return ['javascript: URL'];
  if ((name.endsWith('href') || name === 'src') && /^\s*(?:https?:)?\/\//i.test(value)) return ['remote address'];
  return [];
}

/** Every break of the page's CSP rules in the HTML `text`, as `{ line, fault }` in line order. */
export function markupFaults(html) {
  const found = [...html.matchAll(/@import\b/g)].map((m) => ({ line: lineAt(html, m.index), fault: '@import' }));
  let modules = 0;
  for (const m of html.matchAll(TAG)) {
    const tag = m[1].toLowerCase();
    const attrs = attributes(m[2]);
    const faults = [...attrs].flatMap(([name, value]) => attributeFaults(name, value));
    if (tag === 'style') faults.push('<style>');
    if (tag === 'script') {
      const rest = html.slice(m.index + m[0].length);
      const body = rest.slice(0, rest.search(/<\/script/i));
      if (!attrs.has('src') || body.trim() !== '') faults.push('inline script');
      else if (attrs.get('type') !== 'module') faults.push('script not a module');
      else {
        modules += 1;
        if (modules > 1) faults.push('second script');
      }
    }
    for (const fault of faults) found.push({ line: lineAt(html, m.index), fault });
  }
  return found.sort((a, b) => a.line - b.line);
}

/** Every file under `root` whose name ends with `ext` (`''` for all), sorted. */
export function filesOf(root, ext) {
  const entries = fs.readdirSync(root, { recursive: true, withFileTypes: true });
  return entries
    .filter((e) => e.isFile() && e.name.endsWith(ext))
    .map((e) => path.join(e.parentPath, e.name))
    .sort();
}
