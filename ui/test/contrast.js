// Reads the page's sheets and computes the contrast of two colours. Whatever a reader does not know throws, so no rule
// and no colour drops out of a test unseen.

const STRING = /"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'/.source;
// Strings and comments are read in one pass, so a comment mark inside a string opens none.
const STRING_OR_COMMENT = new RegExp(`(${STRING})|/\\*[\\s\\S]*?\\*/`, 'g');
const STRINGS = new RegExp(STRING, 'g');
const TOKENS = new RegExp(`${STRING}|[{};]|[^{};"']+`, 'g');
const NESTING = /^@(?:media|container|keyframes)\s/;
const IMPORT = /^@import\s+(["'])([^"'\n]+)\1$/;
const DECLARATION = /^(--[a-z0-9-]+|-?[a-z][a-z-]*)\s*:\s*([\s\S]+)$/;
const HEX = /^#[0-9a-f]{6}$/i;

const squeezed = (text) => text.trim().replace(/\s+/g, ' ');

/**
 * `{ imports, rules }` of a sheet: each rule is `{ at, selector, decls }`, `at` the queries around it and `decls` its
 * `[name, value]` pairs.
 */
export function parseSheet(css) {
  const text = css.replace(STRING_OR_COMMENT, (_, string) => string ?? ' ');
  const tokens = text.match(TOKENS) ?? [];
  const open = text.replace(STRINGS, '').includes('/*');
  if (open || tokens.join('') !== text) throw new Error('unreadable sheet');
  const imports = [];
  const rules = [];
  const at = [];
  let rule = null;
  let buffer = '';

  function declare() {
    const source = squeezed(buffer);
    buffer = '';
    if (source === '') return;
    const found = DECLARATION.exec(source);
    if (!found) throw new Error(`unreadable declaration: ${source}`);
    rule.decls.push([found[1], found[2]]);
  }

  for (const token of tokens) {
    if (token === '{') {
      const prelude = squeezed(buffer);
      buffer = '';
      if (rule || prelude === '') throw new Error(`unreadable block: ${prelude}`);
      if (NESTING.test(prelude)) at.push(prelude);
      // `@font-face` holds declarations only, so it is read as a rule; a block inside it throws like one inside a rule.
      else if (prelude.startsWith('@') && prelude !== '@font-face') throw new Error(`unknown at-rule: ${prelude}`);
      else rule = { at: [...at], selector: prelude, decls: [] };
    } else if (token === '}') {
      if (rule) {
        declare();
        rules.push(rule);
        rule = null;
      } else if (squeezed(buffer) === '' && at.length > 0) at.pop();
      else throw new Error('unreadable end of a block');
    } else if (token === ';') {
      if (rule) declare();
      else {
        const statement = squeezed(buffer);
        const found = at.length === 0 ? IMPORT.exec(statement) : null;
        if (!found) throw new Error(`unreadable statement: ${statement}`);
        imports.push(found[2]);
        buffer = '';
      }
    } else buffer += token;
  }
  if (rule || at.length > 0 || squeezed(buffer) !== '') throw new Error('unfinished sheet');
  return { imports, rules };
}

const DARK_QUERY = '@media (prefers-color-scheme: dark)';

/** Which block of the token sheet `rule` is. */
function blockOf({ at, selector, decls }) {
  const query = at.join(' ');
  if (query === DARK_QUERY && selector === ':root:not([data-theme="light"])') return 'auto';
  if (query === '' && selector === ':root[data-theme="dark"]') return 'dark';
  if (query === '' && selector === ':root') return decls.some(([name]) => name === 'color-scheme') ? 'light' : 'shared';
  throw new Error(`unknown token block: ${query} ${selector}`);
}

/** The tokens of one block. A theme's block holds its `color-scheme` and colours of six hex digits. */
function tokensOf(block, decls) {
  const scheme = block === 'light' ? 'light' : 'dark';
  const tokens = new Map();
  let schemes = 0;
  for (const [name, value] of decls) {
    if (name === 'color-scheme' && block !== 'shared') {
      if (value !== scheme) throw new Error(`color-scheme of the ${block} block: ${value}`);
      schemes += 1;
    } else {
      if (!name.startsWith('--') || tokens.has(name)) throw new Error(`unknown or repeated declaration: ${name}`);
      if (block !== 'shared' && !HEX.test(value)) throw new Error(`not a colour: ${name}: ${value}`);
      tokens.set(name, value);
    }
  }
  if (block !== 'shared' && schemes !== 1) throw new Error(`color-scheme of the ${block} block`);
  return tokens;
}

/** `{ dark, light }` of the token sheet: the tokens each theme ends up with, the shared ones included. */
export function readTokens(cssText) {
  const { imports, rules } = parseSheet(cssText);
  if (imports.length > 0) throw new Error('the token sheet imports nothing');
  const blocks = {};
  for (const rule of rules) {
    const block = blockOf(rule);
    if (block in blocks) throw new Error(`a second ${block} block`);
    blocks[block] = tokensOf(block, rule.decls);
  }
  for (const block of ['shared', 'light', 'auto', 'dark']) {
    if (!blocks[block]) throw new Error(`missing ${block} block`);
  }
  const { shared, light, auto, dark } = blocks;
  if (auto.size !== dark.size || [...dark].some(([name, value]) => auto.get(name) !== value)) {
    throw new Error('the dark blocks differ');
  }
  const themed = (own) => {
    for (const name of own.keys()) {
      if (shared.has(name)) throw new Error(`shared and themed: ${name}`);
    }
    return new Map([...shared, ...own]);
  };
  return { dark: themed(dark), light: themed(light) };
}

/** The relative luminance of WCAG 2.2. */
function luminance(hex) {
  if (typeof hex !== 'string' || !HEX.test(hex)) throw new TypeError(`not a colour: ${hex}`);
  const [r, g, b] = [1, 3, 5].map((i) => {
    const channel = Number.parseInt(hex.slice(i, i + 2), 16) / 255;
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** The contrast ratio of two `#rrggbb` colours, in either order. */
export function ratio(hexA, hexB) {
  const [low, high] = [luminance(hexA), luminance(hexB)].sort((a, b) => a - b);
  return (high + 0.05) / (low + 0.05);
}
