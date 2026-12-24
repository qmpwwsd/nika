// The colour and size tokens of both themes: their values, and the contrast of every pair the page draws.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { test } from 'node:test';
import { ratio, readTokens } from './contrast.js';

const sheet = () => fs.readFileSync(new URL('../src/styles/tokens.css', import.meta.url), 'utf8');

// Token, dark, light: the table of the plan.
const COLOURS = `
  surface-0              #0B0C0F #F4F5F8
  surface-1              #0E1014 #EBEDF2
  surface-2              #121419 #FFFFFF
  surface-raised         #181B21 #FFFFFF
  surface-input          #0E1014 #FFFFFF
  surface-hover          #161920 #E9ECF1
  surface-active         #1C1F27 #DEE2EA
  surface-selected       #16264A #DCE5FF
  border                 #22252D #D5D9E1
  border-control         #6B7382 #767E8C
  text                   #E8EAEE #16181D
  text-muted             #9BA2AE #4A5260
  text-faint             #8F97A3 #555D6B
  link                   #8FB0FF #2348BF
  accent                 #4F7BFF #3F68EC
  accent-fill            #3F68EC #3559D0
  accent-fill-hover      #3559D0 #2B4AB3
  on-accent              #FFFFFF #FFFFFF
  danger-fill            #C9342B #B3261E
  danger-fill-hover      #B02A22 #8F1D17
  on-danger              #FFFFFF #FFFFFF
  focus                  #7A9CFF #2F55D4
  status-attention       #FF85BE #A51263
  status-attention-bg    #301526 #FBE3EF
  status-waiting         #F4B740 #7A4F00
  status-waiting-bg      #2B2210 #FAEDCF
  status-working         #4ADE80 #0E6232
  status-working-bg      #0F2619 #DAF2E2
  status-ended           #A3AAB5 #4F5765
  status-ended-bg        #1B1E24 #E4E7ED
  status-failed          #FF948B #A8231C
  status-failed-bg       #2C1416 #FBE4E2
  mode-manual            #C9CED6 #4A5260
  mode-accept-edits      #B4A6FF #5640BF
  mode-plan              #6FD3D3 #0A6363
  mode-auto              #E5D64A #655A00
  mode-dont-ask          #E08BEA #852B93
  mode-bypass            #FF948B #A8231C
`;
const TABLE = COLOURS.trim()
  .split('\n')
  .map((line) => line.trim().split(/\s+/));

// The tokens that are the same in both themes.
const SHARED = {
  scrim: 'rgba(5, 6, 8, 0.7)',
  'sp-1': '0.25rem',
  'sp-2': '0.5rem',
  'sp-3': '0.75rem',
  'sp-4': '1rem',
  'sp-5': '1.25rem',
  'sp-6': '1.5rem',
  'sp-7': '1.875rem',
  'sp-8': '2.25rem',
  'r-card': '14px',
  'r-modal': '18px',
  'r-menu': '12px',
  'r-control': '9px',
  'r-seg': '10px',
  'r-tag': '6px',
  'r-pill': '999px',
  'h-button': '36px',
  'h-button-sm': '30px',
  'h-input': '38px',
  'h-chip': '22px',
  'h-topbar': '52px',
  'w-side': '240px',
  'w-rail': '72px',
  'w-page': '1120px',
  't-knob': '150ms',
  't-rise': '180ms',
  't-slide': '200ms',
  'font-ui': 'Inter, system-ui, sans-serif',
  'font-mono': '"JetBrains Mono", ui-monospace, monospace',
};

const SURFACES = ['0', '1', '2', 'raised', 'input', 'hover', 'active', 'selected'].map((name) => `surface-${name}`);
const FILL_SURFACES = SURFACES.slice(0, 4);
const STATUSES = ['attention', 'waiting', 'working', 'ended', 'failed'].map((name) => `status-${name}`);
const MODES = ['manual', 'accept-edits', 'plan', 'auto', 'dont-ask', 'bypass'].map((name) => `mode-${name}`);
const TEXTS = ['text', 'text-muted', 'text-faint', 'link', ...STATUSES, ...MODES];

/** Each of `tokens` on each of `surfaces`, to reach `min`. */
const cross = (tokens, surfaces, min) => tokens.flatMap((token) => surfaces.map((surface) => [token, surface, min]));

const PAIRS = {
  text: cross(TEXTS, SURFACES, 4.5),
  lines: cross(['accent', 'focus', 'border-control'], SURFACES, 3),
  status: STATUSES.flatMap((status) => [
    [status, `${status}-bg`, 4.5],
    ['text', `${status}-bg`, 4.5],
  ]),
  button: [
    ...cross(['on-accent'], ['accent-fill', 'accent-fill-hover'], 4.5),
    ...cross(['accent-fill'], FILL_SURFACES, 3),
  ],
  danger: [
    ...cross(['on-danger'], ['danger-fill', 'danger-fill-hover'], 4.5),
    ...cross(['danger-fill'], FILL_SURFACES, 3),
  ],
  // On: the white knob on the filled track, its icon in the track's colour. Off: a knob in the control border's colour
  // on the input surface, its icon in the surface's colour. Each way, icon on knob and knob on track are one pair.
  knob: [
    ['on-accent', 'accent-fill', 3],
    ['border-control', 'surface-input', 3],
  ],
};

/** The pairs of `theme` that miss their minimum, each with its token, surface and ratio. */
function failures(tokens, theme, pairs) {
  const value = (name) => {
    const found = tokens[theme].get(`--${name}`);
    assert.ok(found, `${theme}: no --${name}`);
    return found;
  };
  return pairs.flatMap(([token, surface, min]) => {
    const found = ratio(value(token), value(surface));
    return found >= min ? [] : [{ theme, token: `--${token}`, surface: `--${surface}`, ratio: found, min }];
  });
}

const normal = (value) => value.toLowerCase().replace(/\s+/g, ' ');
const normalised = (entries) => Object.fromEntries(entries.map(([name, value]) => [name, normal(value)]));

test('(+) the ratio of known pairs', () => {
  assert.equal(ratio('#000000', '#ffffff'), 21);
  assert.equal(Math.floor(ratio('#FFFFFF', '#4F7BFF') * 100) / 100, 3.74);
  assert.equal(ratio('#4F7BFF', '#FFFFFF'), ratio('#FFFFFF', '#4F7BFF'));
});

test('(−) a colour that is not six hex digits has no ratio', () => {
  for (const bad of ['#fff', 'white', 'rgba(0, 0, 0, 0.5)', '#1234567', '', undefined]) {
    assert.throws(() => ratio(bad, '#000000'), /not a colour/, String(bad));
  }
});

test('(+) both themes define the same tokens', () => {
  const { dark, light } = readTokens(sheet());
  assert.deepEqual([...dark.keys()].sort(), [...light.keys()].sort());
});

test('(+) every value is the one of the plan', () => {
  const tokens = readTokens(sheet());
  for (const [theme, column] of [
    ['dark', 1],
    ['light', 2],
  ]) {
    const colours = TABLE.map((row) => [`--${row[0]}`, row[column]]);
    const shared = Object.entries(SHARED).map(([name, value]) => [`--${name}`, value]);
    assert.deepEqual(normalised([...tokens[theme]]), normalised([...colours, ...shared]), theme);
  }
});

for (const theme of ['dark', 'light']) {
  const holds = (pairs) => assert.deepEqual(failures(readTokens(sheet()), theme, pairs), []);

  test(`(+) ${theme}: text tokens reach 4.5 on every surface`, () => {
    assert.equal(PAIRS.text.length, 15 * 8);
    holds(PAIRS.text);
  });
  test(`(+) ${theme}: accent, focus and control border reach 3 on every surface`, () => holds(PAIRS.lines));
  test(`(+) ${theme}: status text reaches 4.5 on its own background, and so does --text`, () => holds(PAIRS.status));
  test(`(+) ${theme}: the filled button reaches 4.5 for its text and 3 against its surface`, () => holds(PAIRS.button));
  const danger = 'the filled danger button and its hover reach 4.5 for their text, and the fill 3 against its surface';
  test(`(+) ${theme}: ${danger}`, () => holds(PAIRS.danger));
  test(`(+) ${theme}: the switch knob reaches 3 against its icon and its track, on and off`, () => holds(PAIRS.knob));
}

test('(−) a pair below the limit is reported with its name and ratio', () => {
  const tokens = readTokens(sheet());
  tokens.dark.set('--text-faint', '#555555');
  const found = failures(tokens, 'dark', PAIRS.text);
  assert.deepEqual(
    found,
    SURFACES.map((surface) => ({
      theme: 'dark',
      token: '--text-faint',
      surface: `--${surface}`,
      ratio: ratio('#555555', tokens.dark.get(`--${surface}`)),
      min: 4.5,
    })),
  );
});

/** A small sheet the reader takes: `change` edits one part of it. */
function small(parts = {}) {
  const { shared = '--a: 1px;', light = '--c: #000000;', auto = '--c: #ffffff;', dark = auto, extra = '' } = parts;
  return `
    :root { ${shared} }
    :root { color-scheme: light; ${light} }
    @media (prefers-color-scheme: dark) { :root:not([data-theme="light"]) { color-scheme: dark; ${auto} } }
    :root[data-theme="dark"] { color-scheme: dark; ${dark} }
    ${extra}
  `;
}

test('(+) the reader gives each theme its colours and the shared tokens', () => {
  const { dark, light } = readTokens(small());
  assert.deepEqual(Object.fromEntries(light), { '--a': '1px', '--c': '#000000' });
  assert.deepEqual(Object.fromEntries(dark), { '--a': '1px', '--c': '#ffffff' });
});

test('(−) the two dark blocks never differ', () => {
  readTokens(sheet());
  for (const dark of ['--c: #eeeeee;', '', '--c: #ffffff; --d: #000000;', '--d: #ffffff;']) {
    assert.throws(() => readTokens(small({ dark })), /dark blocks differ/, dark);
  }
});

test('(−) the reader refuses what it does not know', () => {
  const bad = [
    { extra: '.x { --c: #000000; }' },
    { extra: '@media print { :root { --b: 1px; } }' },
    { extra: '@font-face { font-family: x; }' },
    { extra: '@import "./x.css";' },
    { extra: ':root[data-theme="dark"] { color-scheme: dark; }' },
    { extra: ':root {' },
    { extra: 'stray' },
    { extra: '/* open' },
    { shared: '--a: 1px; margin: 0;' },
    { shared: '--a: 1px; nonsense;' },
    { shared: '--a: 1px; --a: 2px;' },
    { shared: '--c: #000000;' },
    { light: '--c: black;' },
    { light: '--c: #000;' },
    { light: '--c: oklch(0.5 0 0);' },
  ];
  for (const change of bad) assert.throws(() => readTokens(small(change)), Error, JSON.stringify(change));
  assert.throws(() => readTokens(small().replace('color-scheme: light', 'color-scheme: dark')), /color-scheme/);
  assert.throws(() => readTokens(':root { --a: 1px; }'), /missing/);
});
