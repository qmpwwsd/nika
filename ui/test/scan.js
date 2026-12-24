// Finds what no file of the 1.0 page may hold. The text is read as it is, comments included: a sink named in a comment
// is reported too, so nothing hides behind a comment marker inside a string.
import fs from 'node:fs';
import path from 'node:path';

// Tags that load or run something; `h` refuses them too.
const HOST_TAGS = 'script|style|iframe|frame|object|embed|base|meta|link|template|noscript';

const SINKS = [
  ['innerHTML', /\binnerHTML\b/g],
  ['outerHTML', /\bouterHTML\b/g],
  ['insertAdjacentHTML', /\binsertAdjacentHTML\b/g],
  ['document.write', /\bdocument\s*\.\s*write(?:ln)?\b/g],
  ['createContextualFragment', /\bcreateContextualFragment\b/g],
  ['DOMParser', /\bDOMParser\b/g],
  ['setHTMLUnsafe', /\bsetHTMLUnsafe\b/g],
  ['eval(', /\beval\s*\(|\(\s*0\s*,\s*eval\s*\)\s*\(/g],
  ['new Function', /\bnew\s+(?:[\w$]+\s*\.\s*)?Function\b|(?<![\w$.]|new\s)Function\s*\(/g],
  ["setAttribute('style'", /\bsetAttribute\s*\(\s*["'`]style["'`]/gi],
  ["setAttribute('style'", /\bsetAttributeNS\s*\([^;]*?,\s*["'`]style["'`]/gi],
  ['.cssText', /\.cssText\b|\[\s*["'`]cssText["'`]\s*\]/g],
  ['.style =', /(?:\.style|\[\s*["'`]style["'`]\s*\])\s*\+?=(?!=)/g],
  ["setTimeout('", /\bset(?:Timeout|Interval)\s*\(\s*["'`]/g],
  ['.srcdoc =', /\.srcdoc\s*\+?=(?!=)/g],
  ['window.open(', /\bwindow\s*\.\s*open\s*\(/g],
  ["createElement('", new RegExp(`\\bcreateElement\\s*\\(\\s*(["'\`])(?:${HOST_TAGS})\\1`, 'gi')],
  ["createElement('", new RegExp(`\\bcreateElementNS\\s*\\([^;]*?,\\s*(["'\`])(?:[\\w-]+:)?(?:${HOST_TAGS})\\1`, 'gi')],
];

const lineAt = (text, index) => text.slice(0, index).split('\n').length;

/** Every DOM sink in the JS `text`, as `{ line, sink }` in line order. */
export function sinks(text) {
  const faultsOf = ([sink, re]) => [...text.matchAll(re)].map((m) => ({ line: lineAt(text, m.index), sink }));
  const found = SINKS.flatMap(faultsOf);
  return found.sort((a, b) => a.line - b.line);
}

// A quote may only open a value, right after `=`; `<` may only stand inside a quoted one. An unquoted value takes all its
// characters at once (the lookahead), so a tag that does not match fails at once.
const TAG = /<([a-zA-Z][^\s/<>"'=]*)((?:=\s*(?:"[^"]*"|'[^']*'|[^\s"'<>]+(?![^\s"'<>]))|[^=<>"'])*)>/y;
const TAG_START = /<[a-zA-Z]/g;
const ATTRIBUTE = /([^\s/"'=<>]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+)))?/g;

/** Every attribute of one tag as `[lower-case name, value]`, a repeated name included. */
const attributes = (source) =>
  [...source.matchAll(ATTRIBUTE)].map((m) => [m[1].toLowerCase(), m[2] ?? m[3] ?? m[4] ?? '']);

/** The tags of `html` as TAG matches, and `{ index }` alone for a `<name` that is no readable tag. */
function tags(html) {
  let end = 0;
  return [...html.matchAll(TAG_START)].flatMap(({ index }) => {
    // Inside the tag before: the pattern lets a `<` there only into a quoted value.
    if (index < end) return [];
    TAG.lastIndex = index;
    const m = TAG.exec(html);
    if (m) end = TAG.lastIndex;
    return [m ?? { index }];
  });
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
  for (const m of tags(html)) {
    if (m[0] === undefined) {
      found.push({ line: lineAt(html, m.index), fault: 'unreadable tag' });
      continue;
    }
    const tag = m[1].toLowerCase();
    const pairs = attributes(m[2]);
    const faults = pairs.flatMap(([name, value]) => attributeFaults(name, value));
    if (tag === 'style') faults.push('<style>');
    if (tag === 'script') {
      // As in a browser, the first of a repeated name holds.
      const attrs = new Map(pairs.toReversed());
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
