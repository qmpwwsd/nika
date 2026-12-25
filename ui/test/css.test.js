// What every sheet of the page must keep: tokens for colours, visible focus and scrollbars, and no motion for those who
// ask for none. The sheets are read from ui/src itself, so a new one is covered without an edit.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { parseSheet } from './contrast.js';
import { filesOf } from './scan.js';

const STYLES = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'src', 'styles');
const SRC = path.dirname(STYLES);

const SHEETS = filesOf(SRC, '.css').map((file) => ({
  file: path.relative(SRC, file).split(path.sep).join('/'),
  ...parseSheet(fs.readFileSync(file, 'utf8')),
}));
const RULES = SHEETS.flatMap(({ file, rules }) => rules.map((rule) => ({ file, ...rule })));

/** The rules of the text `css`, for the samples that prove a check. */
const rulesOf = (css) => parseSheet(css).rules.map((rule) => ({ file: 'sample.css', ...rule }));
const declarations = (rules) => rules.flatMap((rule) => rule.decls.map(([name, value]) => ({ ...rule, name, value })));
const where = ({ file, selector, name, value }) => `${file}: ${selector} { ${name}: ${value} }`;
const selectors = (selector) => selector.split(/\s*,\s*/);

/** Each `var()` whose name no sheet of `rules` defines, or that names nothing. */
function undefinedVars(rules) {
  const all = declarations(rules);
  const defined = new Set(all.filter(({ name }) => name.startsWith('--')).map(({ name }) => name));
  return all.flatMap((found) => {
    const uses = [...found.value.matchAll(/var\(\s*([^,)]*?)\s*[,)]/g)];
    const unread = found.value.split('var(').length - 1 !== uses.length;
    return unread || uses.some((use) => !defined.has(use[1])) ? [where(found)] : [];
  });
}

// The named colours of CSS and the system colours; `transparent` and `currentColor` are no colour of a theme's own.
const NAMED = `
  aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood
  cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod darkgray
  darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen
  darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue dimgray dimgrey dodgerblue
  firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow grey honeydew
  hotpink indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan
  lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen lightskyblue lightslategray
  lightslategrey lightsteelblue lightyellow lime limegreen linen magenta maroon mediumaquamarine mediumblue
  mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen mediumturquoise mediumvioletred
  midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid
  palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple
  rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue
  slateblue slategray slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white
  whitesmoke yellow yellowgreen
  accentcolor accentcolortext activetext buttonborder buttonface buttontext canvas canvastext field fieldtext graytext
  highlight highlighttext linktext mark marktext selecteditem selecteditemtext visitedtext
  activeborder activecaption appworkspace background buttonhighlight buttonshadow captiontext inactiveborder
  inactivecaption inactivecaptiontext infobackground infotext menu menutext scrollbar threeddarkshadow threedface
  threedhighlight threedlightshadow threedshadow window windowframe windowtext
`;
const COLOUR = [
  /#[0-9a-f]{3,8}\b/i,
  /\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color|color-mix|light-dark|device-cmyk|contrast-color)\(/i,
  new RegExp(`(?<![\\w-])(?:${NAMED.trim().split(/\s+/).join('|')})(?![\\w-])`, 'i'),
  // Every -webkit- word but the two layout ones: WebKit's colour keywords are no list to rely on. A function passes.
  /(?<![\w-])-webkit-(?!(?:box|inline-box|fill-available)(?![\w-]))[a-z-]+(?![\w(-])/i,
  // An escape can spell any of the names above.
  /\\/,
];

/** Each declaration that holds a colour of its own. A string or an address is no colour. */
function coloursIn(rules) {
  return declarations(rules).flatMap((found) => {
    const bare = found.value.replace(/"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|url\([^)]*\)/g, '');
    return COLOUR.some((re) => re.test(bare)) ? [where(found)] : [];
  });
}

/** Each scroll container without a position of its own. */
function unplaced(rules) {
  return rules.flatMap((rule) => {
    const has = (property, word) => rule.decls.some(([name, value]) => property.test(name) && word.test(value));
    const scrolls = has(/^overflow(-[xy]|-block|-inline)?$/, /\b(auto|scroll)\b/);
    const placed = has(/^position$/, /^(relative|absolute|fixed|sticky)$/);
    return scrolls && !placed ? [`${rule.file}: ${rule.selector}`] : [];
  });
}

/** Each use of `:has()`, of px in a container or media query, and of a font size on the root element. */
function layoutFaults(rules) {
  return rules.flatMap((rule) => {
    const at = `${rule.file}: ${rule.selector}`;
    const faults = [];
    if (rule.selector.includes(':has(')) faults.push(`${at} :has()`);
    if (rule.at.some((query) => /\dpx\b/i.test(query))) faults.push(`${at} px in ${rule.at.join(' ')}`);
    // The last compound of a selector is what it styles.
    const last = selectors(rule.selector).map((one) => one.split(/[\s>+~]+/).at(-1));
    const root = last.some((compound) => /^(html|:root|\*)(?![\w-])/i.test(compound));
    if (root && rule.decls.some(([name]) => name === 'font' || name === 'font-size')) faults.push(`${at} root font`);
    return faults;
  });
}

/** Each way `rules` take away the focus ring or a scrollbar. */
function hidden(rules) {
  const ringed = new Set(
    rules
      .filter((rule) => rule.decls.some(([name, value]) => name === 'outline' && !/^(none|0)\b/.test(value)))
      .flatMap((rule) => selectors(rule.selector)),
  );
  return declarations(rules).flatMap((found) => {
    const { selector, name, value } = found;
    const removes = /^outline(-style|-width)?$/.test(name) && /^(none|0[a-z]*)(\s|$)/.test(value);
    const ringOf = (one) => `${one.replace(/:focus(?![-\w])/, '')}:focus-visible`;
    const answered = selectors(selector).every((one) => ringed.has(ringOf(one)));
    if (removes && !answered) return [where(found)];
    const bar = name === 'scrollbar-width' && value === 'none';
    const webkit = /::-webkit-scrollbar/.test(selector) && /^(none|0[a-z]*)$/.test(value);
    return bar || webkit ? [where(found)] : [];
  });
}

/** The pairs of every rule, in every sheet, whose selector list holds `selector`, in order. */
const declsOf = (rules, selector) =>
  rules.filter((rule) => selectors(rule.selector).includes(selector)).flatMap((rule) => rule.decls);

const RING = '2px solid var(--focus)';
const BAR = 'var(--border-control) transparent';

/** Each focus ring or scrollbar colour that is not the page's. */
function recoloured(rules) {
  return declarations(rules).flatMap((found) => {
    const { selector, name, value } = found;
    const ring = selector.includes(':focus-visible') && /^outline(-color)?$/.test(name) && value !== RING;
    return ring || (name === 'scrollbar-color' && value !== BAR) ? [where(found)] : [];
  });
}

/** Each name of `tokens.css` that another sheet of `rules` defines again. */
function redefined(rules) {
  const all = declarations(rules);
  const tokens = new Set(all.filter(({ file }) => file === 'styles/tokens.css').map(({ name }) => name));
  const others = all.filter(({ file }) => file !== 'styles/tokens.css');
  return others.filter(({ name }) => name.startsWith('--') && tokens.has(name)).map(where);
}

const REDUCED = '@media (prefers-reduced-motion: reduce)';
const STILL = [
  ['animation-duration', '0.01ms !important'],
  ['animation-iteration-count', '1 !important'],
  ['transition-duration', '0.01ms !important'],
];

test('(+) index.css imports every other sheet, by a relative path', () => {
  const index = SHEETS.find(({ file }) => file === 'styles/index.css');
  assert.deepEqual(index.rules, []);
  const imported = index.imports.map((target) => path.posix.join('styles', target));
  assert.ok(index.imports.every((target) => /^\.\.?\//.test(target)));
  assert.deepEqual(
    [...imported].sort(),
    SHEETS.map(({ file }) => file).filter((file) => file !== 'styles/index.css'),
  );
  assert.deepEqual(imported.slice(0, 2), ['styles/fonts.css', 'styles/tokens.css']);
});

test('(+) every var() of every sheet is defined', () => {
  assert.ok(declarations(RULES).some(({ value }) => value.includes('var(')));
  assert.deepEqual(undefinedVars(RULES), []);
});

test('(−) a var() of no token, or of no name, is found', () => {
  const defined = ':root { --a: 1px; } p { margin: var(--a) var(--b); }';
  const css = `${defined} q { margin: var( --a, var(--c)); } s { x: var(a); }`;
  assert.deepEqual(
    undefinedVars(rulesOf(css)).map((found) => found.split(' ')[1]),
    ['p', 'q', 's'],
  );
});

test('(−) no sheet but tokens.css holds a colour', () => {
  assert.deepEqual(coloursIn(RULES.filter(({ file }) => file !== 'styles/tokens.css')), []);
});

test('(−) every way to write a colour is found, and no token or keyword', () => {
  const colours = ['#abc', '#ABCDEF12', 'rgb(0 0 0)', 'rgba(0,0,0,0)', 'hsl(0 0% 0%)', 'color-mix(in srgb, x, y)'];
  colours.push('oklch(0 0 0)', 'lab(0 0 0)', 'color(srgb 0 0 0)', 'white', '1px solid Red', 'Canvas');
  for (const value of colours) assert.equal(coloursIn(rulesOf(`p { color: ${value}; }`)).length, 1, value);
  const fine = ['transparent', 'currentColor', 'inherit', 'var(--status-waiting-bg)', '2px solid var(--focus)'];
  fine.push('"white"', 'url("./red.png")', 'nowrap', 'pre-wrap');
  for (const value of fine) assert.deepEqual(coloursIn(rulesOf(`p { color: ${value}; }`)), [], value);
});

test('(+) reduced motion covers every animation and transition', () => {
  const reduced = RULES.filter((rule) => rule.at.includes(REDUCED));
  assert.equal(reduced.length, 1);
  // A `*` does not reach the backdrop of a dialog, so it is named.
  assert.equal(reduced[0].selector, '*, *::before, *::after, ::backdrop');
  assert.deepEqual(reduced[0].decls, STILL);
  // Nothing else may be important, or it would win over the rule above.
  const important = declarations(RULES).filter((d) => !d.at.includes(REDUCED) && d.value.includes('!important'));
  assert.deepEqual(important.map(where), []);
});

test('(+) every scroll container has a position', () => assert.deepEqual(unplaced(RULES), []));

test('(−) a scroll container without a position is found', () => {
  const css = 'a { overflow: auto; } b { overflow-y: scroll; } c { overflow: hidden auto; }';
  assert.deepEqual(unplaced(rulesOf(css)), ['sample.css: a', 'sample.css: b', 'sample.css: c']);
  const fine = 'a { overflow: auto; position: relative; } b { overflow: hidden; } c { overflow-wrap: anywhere; }';
  assert.deepEqual(unplaced(rulesOf(fine)), []);
});

test('(−) no :has(), no px in a container or media width, no font size on html', () => {
  assert.deepEqual(layoutFaults(RULES), []);
  const bad = [
    'a:has(b) { x: y; }',
    '@media (max-width: 720px) { a { x: y; } }',
    '@container (min-width: 40px) { a { x: y; } }',
    'html { font-size: 10px; }',
    'body, :root[data-theme="dark"] { font: 10px serif; }',
    '* { font-size: 1rem; }',
  ];
  for (const css of bad) assert.equal(layoutFaults(rulesOf(css)).length, 1, css);
  const fine = '@media (max-width: 45rem) { a { width: 2px; font-size: 1rem; } } html a { font-size: 1rem; }';
  assert.deepEqual(layoutFaults(rulesOf(fine)), []);
});

test('(+) focus and scrollbars are never hidden', () => {
  assert.deepEqual(hidden(RULES), []);
  assert.deepEqual(declsOf(RULES, ':focus-visible'), [
    ['outline', RING],
    ['outline-offset', '2px'],
  ]);
  assert.deepEqual(declsOf(RULES, 'html'), [['scrollbar-color', BAR]]);
  assert.deepEqual(recoloured(RULES), []);
});

test('(−) a focus ring or a scrollbar taken away is found', () => {
  const bad = [
    'a { outline: none; }',
    'a:focus { outline: 0; }',
    'a:focus-visible { outline: none; }',
    'a { outline-style: none; }',
    'a { outline-width: 0px; }',
    'a, b { outline: none; } a:focus-visible { outline: 2px solid; }',
    'a { scrollbar-width: none; }',
    'a::-webkit-scrollbar { display: none; }',
    'a::-webkit-scrollbar { width: 0; }',
  ];
  for (const css of bad) assert.equal(hidden(rulesOf(css)).length, 1, css);
  const fine = 'a:focus { outline: none; } a:focus-visible { outline: 2px solid; } b { scrollbar-width: thin; }';
  assert.deepEqual(hidden(rulesOf(fine)), []);
});

test('(+) the text sizes and the hidden text of the base sheet', () => {
  // As the cascade reads them: a later rule of the same selector wins.
  const base = (selector) => Object.fromEntries(declsOf(RULES, selector));
  const body = base('body');
  const text = [body['font-size'], body['line-height'], body['font-family']];
  assert.deepEqual(text, ['0.875rem', '1.45', 'var(--font-ui)']);
  assert.deepEqual(base('h1'), { 'font-size': '1.625rem', 'font-weight': '650' });
  assert.deepEqual(base('h2'), { 'font-size': '1.0625rem', 'font-weight': '650' });
  // The frame's live region and the plan's helper class are one rule.
  assert.equal(base('.sr-only').position, 'absolute');
  assert.equal(base('.visually-hidden').position, 'absolute');
});

test('(−) a deprecated system colour, a -webkit- keyword and an escape are refused', () => {
  const bad = ['Window', 'WindowText', 'Menu', 'ButtonHighlight', 'ThreeDFace', 'InfoBackground', 'ActiveCaption'];
  bad.push('-webkit-link', '-webkit-activelink', '1px solid -webkit-focus-ring-color', 'wh\\69te', '\\23 fff');
  for (const value of bad) assert.equal(coloursIn(rulesOf(`p { color: ${value}; }`)).length, 1, value);
  const fine = ['"a\\b"', '"\\"white"', '-webkit-box', '-webkit-fill-available', 'var(--r-menu)'];
  fine.push('-webkit-image-set("./a.png" 1x)');
  for (const value of fine) assert.deepEqual(coloursIn(rulesOf(`p { x: ${value}; }`)), [], value);
});

test('(+) a @keyframes block is read, its steps as rules under it', () => {
  const [step, after] = rulesOf('@keyframes a-b { 50% { opacity: 0.5; } } p { color: red; }');
  assert.deepEqual([step.at, step.selector], [['@keyframes a-b'], '50%']);
  assert.deepEqual(after.at, []);
  // A colour in a step is found like one anywhere else.
  assert.equal(coloursIn(rulesOf('@keyframes a { to { color: red; } }')).length, 1);
});

test('(+) @font-face is read as declarations, with no block inside', () => {
  assert.deepEqual(parseSheet('@font-face { x: y; }').rules, [{ at: [], selector: '@font-face', decls: [['x', 'y']] }]);
  assert.throws(() => parseSheet('@font-face { a { x: y; } }'), /unreadable block/);
});

test('(−) every other at-rule is refused', () => {
  const others = ['@supports (x: y) { a { x: y; } }', '@keyframesx a { to { x: y; } }'];
  others.push('@font-facex { x: y; }', '@font-face x { x: y; }', '@font-feature-values x { x: y; }');
  for (const css of others) assert.throws(() => parseSheet(css), /unknown at-rule/, css);
});

test('(−) comment marks inside strings hide no rule', () => {
  const css = 'a::before { content: "/*"; } b { color: red; outline: none; } c::after { content: "*/"; }';
  assert.deepEqual(
    rulesOf(css).map((rule) => rule.selector),
    ['a::before', 'b', 'c::after'],
  );
  assert.equal(coloursIn(rulesOf(css)).length, 1);
  assert.equal(hidden(rulesOf(css)).length, 1);
  assert.equal(rulesOf("/* it's */ a { x: '*/'; } /* \"b\" */").length, 1);
  assert.throws(() => parseSheet('a { x: y; } /* open'), /unreadable/);
  assert.throws(() => parseSheet('a { x: "open; }'), /unreadable/);
});

test('(−) no sheet but tokens.css defines a token', () => {
  const own = RULES.filter(({ file }) => file === 'styles/tokens.css');
  const again = rulesOf(':root { --text: var(--surface-0); } a { --mine: 1px; }');
  assert.deepEqual(redefined([...own, ...again]), ['sample.css: :root { --text: var(--surface-0) }']);
  assert.deepEqual(redefined(RULES), []);
});

test('(−) a later rule that changes the ring, the scrollbar or a text size is found', () => {
  const ring = rulesOf('button:focus-visible { outline: 2px solid transparent; }');
  const colour = rulesOf('a:focus-visible { outline-color: transparent; }');
  const bars = rulesOf('html { scrollbar-color: transparent transparent; }');
  for (const bad of [ring, colour, bars]) assert.equal(recoloured([...RULES, ...bad]).length, 1);
  for (const [selector, css] of [
    [':focus-visible', ':focus-visible { outline: 2px solid transparent; }'],
    ['html', 'a, html { scrollbar-color: transparent transparent; }'],
    ['body', 'body { font-size: 0.5rem; }'],
    ['h1', 'h1 { font-weight: 100; }'],
  ]) {
    const all = declsOf([...RULES, ...rulesOf(css)], selector);
    assert.deepEqual(all.at(-1), rulesOf(css)[0].decls[0], selector);
  }
  assert.deepEqual(recoloured(RULES), []);
});
