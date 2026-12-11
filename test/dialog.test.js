// Tests for src/dialog.js (nika 0.5, W1 T1): Claude's question dialog, review step and plan approval read from the rows of a capture.
// Fixtures are SYNTHETIC rows built from the shapes recorded in spike S3, W1-T0 and W1-T0b/T0c (acme-api, web-shop, demo-api); no real
// capture or path is copied. A fixture is a set of named parts (rowsFrom joins them in order) so that a test can replace or drop one.
import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import * as dialog from '../src/dialog.js';
import {
  REASONS, TABS_MAX, NUMBER_MAX, HEADER_MAX, QUESTION_MAX, LABEL_MAX, DESC_MAX, ANSWER_MAX, TEXT_MAX, STEPS_MAX, MULTI_OTHER, PLAN_PICK,
  PLAIN_TEXT, PLAN_TEXT_LABEL, dialogOnScreen, readDialogScreen, identityOf, sigOf, otherAllowed, dialogCapture, stripOf, viewOf, notesOpen,
} from '../src/dialog.js';
import { promptFromRows, modeFromRows, lastNonBlank, bypassWindow, isDialogEnd } from '../src/mode.js';
import { modelDialogAt, nudgeFooterAt, footerEnd } from '../src/mode.js';
import { readDraft, promptSig } from '../src/session-control.js';
import { parseDraft, width } from '../src/draft.js';
import { parseCapture } from '../src/mirror.js';
import { boxRows, subagentRows, span, taskRows, taskScreen, taskMisfits, ansiOf } from './helpers.js';

const COLS = 120;
const DIM = { fg: 246 };
const ACC = { fg: 153 };
const MARK = { bg: { fg: 16, bg: 153 }, rev: { r: true }, both: { fg: 16, bg: 153, r: true }, none: {} };
const ptr = (on) => (on ? '❯' : ' ');
const lineOf = (s) => (Array.isArray(s) ? s : s === '' ? [] : [span(s)]);

/** The tab strip: tab tokens ` <box> <header> `, an optional Submit token (plain or in brackets), arrows. `current`: an index, 'submit' or a list of them. */
function strip({ tabs, current = 0, answered = [], submit = tabs.length > 1, arrows = submit, mark = 'bg', bracket = false }) {
  const mk = MARK[mark];
  const cur = Array.isArray(current) ? current : [current];
  const out = [];
  if (arrows) out.push(span('←'), span(' '));
  tabs.forEach((h, n) => {
    if (n > 0) out.push(span(' '));
    out.push(span(` ${answered.includes(n) ? '☒' : '☐'} ${h} `, cur.includes(n) ? mk : {}));
  });
  const sub = span(' ✔ Submit ', cur.includes('submit') ? mk : {});
  if (submit) out.push(...(bracket ? [span('['), sub, span(']')] : [span(' '), sub]));
  if (arrows) out.push(span(' '), span('→'));
  return out;
}

const OPTS = [
  { label: 'acme-api', desc: 'Open the acme-api project.' },
  { label: 'web-shop', desc: 'Open the web-shop project.' },
  { label: 'demo-api', desc: 'Open the demo-api project.' },
];
const CHECKS = [
  { label: 'lint', desc: 'Run the linter.' },
  { label: 'test', desc: 'Run the tests.' },
  { label: 'build', desc: 'Build the project.' },
];
const footerText = ({ nav = 'Tab/Arrow keys', insert = false, ctrl = false, esc = !insert } = {}) => `${insert ? '-- INSERT -- · ' : ''}Enter to select · ${nav} to navigate${ctrl ? ' · ctrl+g to edit in Vim' : ''}${esc ? ' · Esc to cancel' : ''}`;

/** A question step (the shapes of S3 A-D, T0 section 4, T0b 3.1-3.4, T0c 8.3) as named parts. */
function askParts(o = {}) {
  const {
    cols = COLS, tabs = ['Project', 'Tools'], current = 0, answered = [], mark = 'bg', bracket = false, multi = false,
    question = 'Which project should I open?', options = OPTS, checks = [], ticks = [], text = null, button = 'Next', focus = 1,
    insert = false, above = ['⏺ I have a question first.', ''],
  } = o;
  const submit = o.submit ?? (tabs.length > 1 || multi);
  const k = options.length;
  const nav = o.nav ?? (tabs.length > 1 ? 'Tab/Arrow keys' : '↑/↓');
  const ctrl = o.ctrl ?? (focus === k + 1 || focus === 'button');
  const dIndent = ' '.repeat(multi ? 9 : 5);
  const opts = [];
  options.forEach((opt, j) => {
    const n = j + 1;
    const box = multi ? (checks.includes(n) ? '[✔] ' : '[ ] ') : '';
    const tick = !multi && ticks.includes(n) ? ' ✔' : '';
    opts.push([span(ptr(focus === n), ACC), span(' '), span(`${n}.`, DIM), span(` ${box}${opt.label}${tick}`, focus === n ? ACC : {})]);
    for (const d of [].concat(opt.desc ?? [])) opts.push([span(`${dIndent}${d}`, DIM)]);
  });
  const rowsOfText = text === null ? [null] : [].concat(text);
  const tBox = multi ? (text === null ? '[ ] ' : '[✔] ') : '';
  rowsOfText.forEach((t, j) => {
    if (j === 0) opts.push([span(ptr(focus === k + 1), ACC), span(' '), span(`${k + 1}.`, DIM), span(` ${tBox}`), span(t ?? (multi ? 'Type something' : 'Type something.'), t === null ? { d: true } : {})]);
    else opts.push([span(`${dIndent}${t}`)]);
  });
  if (multi) opts.push(focus === 'button' ? [span('❯', ACC), span('    '), span(button, { b: true, fg: 153 })] : [span(`     ${button}`, { b: true })]);
  return {
    above,
    top: [[span('─'.repeat(cols), DIM)]],
    strip: [strip({ tabs, current, answered, submit, mark, bracket })],
    gap1: [''],
    question: [].concat(question).map((q) => (Array.isArray(q) ? q : [span(q, { b: true, fg: 231 })])),
    gap2: [''],
    options: opts,
    sep: [[span('─'.repeat(cols), DIM)]],
    chat: [`${ptr(focus === k + 2)} ${k + 2}. Chat about this`],
    gap3: [''],
    footer: [].concat(o.footer ?? footerText({ nav, insert, ctrl })).map((f) => [span(f, DIM)]),
  };
}

const WARN_TEXTS = { old: '\u26a0 You have not answered all questions', new: '\u26a0 Some questions are unanswered' };

/** The review step (S3 E, T0c 8.3). `v328`: the Claude Code 2.1.328 shape, with no `Ready to submit your answers?` row (QP1; synthetic, drawn from the described layout). */
function reviewParts(o = {}) {
  const { cols = COLS, tabs = ['Project', 'Tools'], answered = [0, 1], warn = false, focus = 1, bracket = false, mark = 'bg', current = 'submit', v328 = false, warnText = 'old' } = o;
  const pairs = o.pairs ?? [{ q: 'Which project should I open?', a: 'web-shop' }, { q: 'Which checks should I run?', a: 'lint, my custom check' }];
  return {
    above: ['⏺ Reviewing.', ''],
    top: [[span('─'.repeat(cols), DIM)]],
    strip: [strip({ tabs, current, answered, submit: true, mark, bracket })],
    gap1: [''],
    heading: [[span('Review your answers', { b: true, fg: 231 })]],
    gap2: [''],
    warn: warn ? [[span(WARN_TEXTS[warnText] ?? warnText, { fg: 220 })], ''] : [], // `warnText`: 'old' (2.1.326), 'new' (2.1.329/2.1.330, LC-QPB) or a literal row text
    pairs: pairs.flatMap((p) => [[span(` ● ${p.q}`)], [span(`   → ${p.a}`, { fg: 114 })]]),
    gap3: [''],
    ready: v328 ? [] : [[span('Ready to submit your answers?', DIM)]],
    gap4: v328 ? [] : [''],
    submit: [`${ptr(focus === 1)} 1. Submit answers`],
    cancel: [`${ptr(focus === 2)} 2. Cancel`],
  };
}

/** The plan approval, "Ready to code?" (S3 Q3, T0b 3.8). */
function planParts(o = {}) {
  const { cols = COLS, focus = 1, value = null, hint = true, prose = ['- Reply with the single word done.', '- Stop.'], blanks = 6, labels = ['Yes, and use auto mode', 'Yes, manually approve edits'] } = o;
  const w = cols - 4;
  const n3 = labels.length + 1;
  return {
    above: ['⏺ Here is my plan.', ''],
    band: [[span('▔'.repeat(cols - 20), ACC), span(' ◐ medium · /effort ', {}), span('▔', ACC)]],
    gap0: [''],
    top: [[span(`  ${'─'.repeat(w)}`, { fg: 73 })]],
    title: [[span('   Ready to code?', { b: true, fg: 153 })]],
    gap1: [''],
    intro: ["   Here is Claude's plan:"],
    d1: [[span(`  ${'╌'.repeat(w)}`, { fg: 239 })]],
    prose: prose.map((p) => `   ${p}`),
    d2: [[span(`  ${'╌'.repeat(w)}`, { fg: 239 })]],
    fill: Array(blanks).fill(''),
    rule: [[span(`  ${'─'.repeat(w)}`, { fg: 73 })]],
    prompt: [[span('   Claude has written up a plan and is ready to execute. Would you like to proceed?', DIM)]],
    gap2: [''],
    options: [
      ...labels.map((l, j) => `   ${ptr(focus === j + 1)} ${j + 1}. ${l}`.replace(/^ {3} /, focus === j + 1 ? '   ' : '    ')),
      `   ${ptr(focus === n3)} ${n3}. ${value ?? PLAN_TEXT_LABEL}`,
      ...(hint ? [[span('        shift+tab to approve with this feedback', DIM)]] : []),
    ],
    gap3: [''],
    footer: [[span(o.footer ?? '   ctrl+g to edit in Vim · <plans>/demo-api.md', DIM)]],
  };
}

/** "Exit plan mode?" (T0b 3.9): two options, no footer. */
const exitParts = (focus = 1) => ({
  above: ['⏺ Done planning.', ''],
  top: [`  ${'─'.repeat(116)}`],
  title: ['   Exit plan mode?'],
  gap1: [''],
  text: ['    Claude wants to exit plan mode'],
  gap2: [''],
  one: [`    ${ptr(focus === 1)} 1. Yes, and switch to default (ask each time) for this session`],
  two: [`    ${ptr(focus === 2)} 2. No`],
});

/** "Teach auto mode about your environment?" (T0b 3.10): digit options, the footer is NOT the last row; `box` input-box rows under it. Returns a capture { rows, cursor, cols }. */
function nudgeScreen(cols = COLS, box = 1) {
  const rows = rowsFrom({
    above: ['⏺ All done.', ''],
    top: [[span('─'.repeat(cols), ACC)]],
    title: [[span('  Teach auto mode about your environment?', { b: true, fg: 153 })]],
    gap1: [''],
    text: ['  Auto mode works better when it knows your environment. Takes about a minute.'],
    gap2: [''],
    opts: ['  ❯ 1. Yes', '    2. Not now', "    3. Don't show again"],
    gap3: [''],
    footer: [[span('  Enter to confirm · Esc to cancel', { fg: 246, i: true })]],
    rule1: [[span('─'.repeat(cols), DIM)]],
    box: ['❯', ...Array.from({ length: box - 1 }, (_, i) => `  draft line ${i + 2}`)],
    rule2: [[span('─'.repeat(cols), DIM)]],
    mode: ['  -- INSERT -- ⏵⏵ auto mode on (shift+tab to cycle)'],
  });
  return { rows, cursor: { x: 2, y: rows.findIndex((r) => r.map((s) => s.t).join('') === '❯') }, cols };
}

/** Joins the parts in order into rows; `pad` pads every row with spaces to the pane width (Claude does), `trail` adds blank rows, `tree` a subagent list. */
function rowsFrom(parts, { cols = COLS, pad = false, trail = 0, tree = 0 } = {}) {
  const rows = Object.values(parts).flat(1).map(lineOf);
  const padded = pad ? rows.map((r) => [...r, span(' '.repeat(Math.max(0, cols - r.map((s) => s.t).join('').length)))]) : rows;
  return [...padded, ...Array(trail).fill([]), ...(tree > 0 ? subagentRows({ agents: tree }) : [])];
}
const read = (rows, cols = COLS) => readDialogScreen(rows, cols);
const ask = (o, shape) => rowsFrom(askParts(o), shape);
const reason = (rows, cols = COLS) => read(rows, cols)?.unreadable;
const text = (s) => s.map((sp) => sp.t).join('');
const rowAt = (rows, pred) => rows.findIndex((r) => pred(text(r)));

// ---- 0.5.4, QP: a question step with a preview (Claude Code 2.1.328). The shape follows the live check LC-QP (design-053-qp section 3); every text is invented. ----
// ASCII source: every symbol is an escape.
const PV = { tl: '\u250c', tr: '\u2510', bl: '\u2514', br: '\u2518', v: '\u2502', h: '\u2500', lt: '\u251c', rt: '\u2524', cut: '\u2702' };
const MID = '\u00b7';
const UPDN = '\u2191/\u2193';
const PV_FALLBACK = `(can't show the full preview ${MID} compare the labels and descriptions instead)`;
const pvFooter = (editing = false) => `Enter to select ${MID} ${UPDN} to navigate ${MID} n to add notes ${MID} Tab to switch questions${editing ? ` ${MID} ctrl+g to edit in Vim` : ''} ${MID} Esc to cancel`;
/** Greedy word wrap at `cols` cells (Claude wraps its footer at the pane width). */
function wrapAt(text, cols) {
  const out = [];
  let cur = '';
  for (const word of text.split(' ')) {
    if (cur === '') cur = word;
    else if (width(cur) + 1 + width(word) <= cols) cur += ` ${word}`;
    else { out.push(cur); cur = word; }
  }
  out.push(cur);
  return out;
}
/**
 * The parts of a preview step, top to bottom: the rule, the strip, the question, the options with the box beside them (its top border on option 1's row, at column X,
 * W wide), the divider (one row, or two when `divider` is 2), the bottom border, the Notes row at X, a rule, the Chat row, a blank row, the footer (wrapped at `cols` unless
 * `footer` gives its rows) and, when `named`, the labelled rule row that ends the dialog. `rows` are the preview's lines (the box's inner text); `note` null is Claude's hint,
 * '' the empty field, else the note; `noteRows` gives the Notes row and its wrapped rows whole. `chat` puts the pointer on Chat as well (the option keeps its own).
 */
function previewParts(o = {}) {
  const {
    cols = 119, X = 34, tabs = ['Fruit', 'Shape', 'Size'], current = 1, answered = [], labels = ['Oval', 'Box', 'Star'], ticks = [], focus = 1, chat = false,
    rows = ['( oval )', '', '  long and round'], hidden = 0, divider = 1, fallback = false, note = null, noteRows = null, editing = false, footer = null, named = true,
    question = 'Pick a shape', above = ['\u23fa I have a question first.', ''],
  } = o;
  const W = o.W ?? (fallback ? width(PV_FALLBACK) + 4 : 44); // the fallback line is one row, so its box is as wide as that line needs
  const k = labels.length;
  const box = [PV.tl + PV.h.repeat(W - 2) + PV.tr];
  for (const t of fallback ? [PV_FALLBACK] : rows) {
    if (width(t) > W - 4) throw new Error(`fixture: the preview row "${t}" is wider than the box (${W - 4} cells)`); // Claude wraps inside the box; a fixture must not overflow it
    box.push(`${PV.v} ${t}${' '.repeat(W - 4 - width(t))} ${PV.v}`);
  }
  if (hidden > 0 && !fallback) {
    const head = `${PV.lt}${PV.h.repeat(3)} ${PV.cut} ${PV.h.repeat(3)}`;
    const word = `${hidden} ${hidden === 1 ? 'line' : 'lines'} hidden`;
    if (divider === 2) box.push(`${head} ${word.split(' ').slice(0, 2).join(' ')}`, `hidden ${PV.rt}`);
    else box.push(`${head} ${word} ${PV.h.repeat(Math.max(1, W - 1 - width(`${head} ${word} `)))}${PV.rt}`.replace(/ ?$/, ''));
  }
  box.push(PV.bl + PV.h.repeat(W - 2) + PV.br);
  const body = [];
  for (let i = 0; i < Math.max(k, box.length); i += 1) {
    const left = i < k ? `${ptr(focus === i + 1)} ${i + 1}. ${labels[i]}${ticks.includes(i + 1) ? ' \u2714' : ''}` : '';
    const right = box[i] ?? '';
    if (i >= k) body.push(right === '' ? '' : `${' '.repeat(X)}${right}`);
    else body.push([span(ptr(focus === i + 1), ACC), span(` ${i + 1}.`, DIM), span(` ${labels[i]}${ticks.includes(i + 1) ? ' \u2714' : ''}`), span(' '.repeat(Math.max(0, X - width(left)))), span(right, DIM)]);
  }
  const noteText = note === null ? 'press n to add notes' : note === '' ? 'Add notes on this design\u2026' : note;
  const nrows = noteRows ?? [`Notes: ${noteText}`];
  return {
    above,
    top: [[span('\u2500'.repeat(cols), DIM)]],
    strip: [strip({ tabs, current, answered, submit: tabs.length > 1 })],
    gap1: [''],
    question: [[span(question, { b: true, fg: 231 })]],
    gap2: [''],
    body,
    gap3: [''],
    notes: nrows.map((t, j) => `${' '.repeat(j === 0 ? X : X + 7)}${t}`),
    gap4: [''],
    rule: [[span('\u2500'.repeat(cols), DIM)]],
    chat: [`${chat ? '\u276f' : ' '} Chat about this`],
    gap5: [''],
    footer: (footer ?? wrapAt(pvFooter(editing), cols)).map((f) => [span(f, DIM)]),
    tail: named ? [[span(`${'\u2500'.repeat(Math.max(2, cols - 10))} demo \u2500`, DIM)]] : [],
  };
}
/** The three widths of the live check: 119 columns (one footer row), 80 (two rows, a one-row divider) and 52 (a narrow box, a two-row divider, a wrapped Notes row, two footer rows). */
const PV_WIDE = { cols: 119 };
const PV_80 = { cols: 80, hidden: 4 };
const PV_52 = { cols: 52, X: 29, W: 18, hidden: 10, divider: 2, rows: ['+-------------', '---+', '|'], noteRows: ['Notes: press n to add', 'notes'] };

describe('constants', () => {
  test('(+) hold the design values', () => {
    assert.deepEqual([TABS_MAX, NUMBER_MAX, HEADER_MAX, QUESTION_MAX, LABEL_MAX, DESC_MAX, ANSWER_MAX, TEXT_MAX, STEPS_MAX], [8, 9, 40, 500, 200, 500, 500, 300, 24]);
    assert.deepEqual(REASONS, ['cut', 'clipped', 'wide', 'numbers', 'tab', 'layout', 'survey']);
  });

  test('(+) the switches the live checks decided (T0b run C, T0c run B)', () => {
    assert.equal(PLAN_PICK, 'digit');
    assert.equal(PLAIN_TEXT, true);
    assert.equal(MULTI_OTHER, true);
    assert.equal(PLAN_TEXT_LABEL, 'Tell Claude what to change');
  });

  test('(−) nothing else is exported by accident', () => {
    assert.deepEqual(Object.keys(dialog).sort(), [
      'ANSWER_MAX', 'DESC_MAX', 'HEADER_MAX', 'LABEL_MAX', 'MULTI_OTHER', 'NUMBER_MAX', 'PLAIN_TEXT', 'PLAN_PICK', 'PLAN_TEXT_LABEL', 'QUESTION_MAX', 'REASONS',
      'STEPS_MAX', 'TABS_MAX', 'TEXT_MAX', 'dialogCapture', 'dialogOnScreen', 'identityOf', 'notesOpen', 'otherAllowed', 'readDialogScreen', 'sigOf', 'stripOf', 'viewOf',
    ]);
  });
});

describe('readDialogScreen: a question step', () => {
  test('(+) a 2-tab single-select question with descriptions, focus 1 (T0c 8.3 tab 1)', () => {
    const S = read(ask());
    assert.deepEqual(S, {
      kind: 'ask', at: 'question', tabs: [{ header: 'Project', answered: false }, { header: 'Tools', answered: false }], i: 0, single: false,
      question: 'Which project should I open?', multi: false,
      options: [
        { n: 1, label: 'acme-api', description: 'Open the acme-api project.', ticked: false },
        { n: 2, label: 'web-shop', description: 'Open the web-shop project.', ticked: false },
        { n: 3, label: 'demo-api', description: 'Open the demo-api project.', ticked: false },
      ],
      textRow: { n: 4, value: null, ticked: false }, chat: 5, button: null, focus: 1, insert: false, bypass: false, top: 2,
    });
    assert.match(sigOf(S), /^[0-9a-f]{16}$/);
  });

  test('(+) a one-question single dialog: one tab, no Submit, no arrows, footer with the up/down hint (S3 A)', () => {
    const S = read(ask({ tabs: ['Project'] }));
    assert.equal(S.single, true);
    assert.equal(S.tabs.length, 1);
    assert.equal(S.multi, false);
    assert.equal(S.i, 0);
    assert.equal(dialogCapture(ask({ tabs: ['Project'] }), COLS).final, true);
  });

  test('(+) the current tab is read from the background, from reverse video, or from both, at every position (T0 4-question strip)', () => {
    const tabs = ['Tools', 'Project', 'Name', 'Mode'];
    for (const mark of ['bg', 'rev', 'both']) {
      for (const [i] of tabs.entries()) {
        const S = read(ask({ tabs, current: i, mark, answered: i > 0 ? [0] : [] }));
        assert.equal(S.i, i, `${mark} ${i}`);
        assert.deepEqual(S.tabs.map((t) => t.answered), tabs.map((_, n) => n === 0 && i > 0), `${mark} ${i}`);
      }
    }
  });

  test('(+) a tab with a bg of 0 (black) counts as marked', () => {
    const rows = ask();
    const at = rowAt(rows, (t) => t.includes('Project') && t.includes('Tools'));
    rows[at] = rows[at].map((sp) => (sp.t === ' ☐ Project ' ? span(sp.t, { bg: 0 }) : sp));
    assert.equal(read(rows).i, 0);
  });

  test('(+) a multi-select question: [ ] boxes, descriptions at indent 9, a Next button, [ ] Type something (T0 section 4)', () => {
    const S = read(ask({ tabs: ['Tools', 'Project', 'Name', 'Mode'], multi: true, options: CHECKS, question: 'Which checks should I run?' }));
    assert.equal(S.multi, true);
    assert.deepEqual(S.options.map((o) => [o.n, o.label, o.description, o.checked]), [[1, 'lint', 'Run the linter.', false], [2, 'test', 'Run the tests.', false], [3, 'build', 'Build the project.', false]]);
    assert.deepEqual(S.textRow, { n: 4, value: null, checked: false });
    assert.equal(S.button, 'Next');
    assert.equal(S.chat, 5);
    assert.equal(S.focus, 1);
  });

  test('(+) multi with [✔] marks, an answered tab, and the Next button focused with its footer (T0c 8.3)', () => {
    const S = read(ask({ tabs: ['Project', 'Tools'], current: 1, answered: [1], multi: true, options: CHECKS, checks: [1, 3], focus: 'button', button: 'Submit' }));
    assert.deepEqual(S.options.map((o) => o.checked), [true, false, true]);
    assert.equal(S.tabs[1].answered, true);
    assert.equal(S.button, 'Submit');
    assert.equal(S.focus, 'button');
    assert.equal(S.insert, false);
  });

  test('(+) the last multi tab shows Submit and the first shows Next; a one-question multi shows Submit with the up/down hint', () => {
    assert.equal(read(ask({ tabs: ['Project', 'Tools'], current: 1, multi: true, options: CHECKS, button: 'Submit' })).button, 'Submit');
    assert.equal(read(ask({ tabs: ['Tools'], multi: true, options: CHECKS, button: 'Submit' })).button, 'Submit');
    assert.equal(read(ask({ tabs: ['Tools'], multi: true, options: CHECKS, button: 'Submit', nav: '↑/↓' })).single, true);
  });

  test('(+) the text row focused and empty in vim INSERT: focus k+1, insert, a value of null (T0b 3.2)', () => {
    const S = read(ask({ focus: 4, insert: true }));
    assert.equal(S.focus, 4);
    assert.equal(S.insert, true);
    assert.deepEqual(S.textRow, { n: 4, value: null, ticked: false });
  });

  test('(+) 300 typed characters wrap onto indent-5 rows and read back joined with one space (T0b 3.3, L10b)', () => {
    const typed = `${Array.from({ length: 60 }, (_, i) => `w${String(i + 1).padStart(3, '0')}`).join(' ')}x`; // 299 + 1 characters
    const rows = [typed.slice(0, 114), typed.slice(115, 224), typed.slice(225)];
    assert.equal(typed.length, 300);
    assert.equal(`${rows[0]} ${rows[1]} ${rows[2]}`, typed);
    const S = read(ask({ focus: 4, insert: true, text: rows }));
    assert.equal(S.textRow.value, typed);
    assert.equal(S.focus, 4);
  });

  test('(+) after one Escape (vim NORMAL, dialog open, text kept) the footer has Esc to cancel and no INSERT (T0b 3.4)', () => {
    const S = read(ask({ focus: 4, insert: false, text: 'my custom proj' }));
    assert.equal(S.insert, false);
    assert.equal(S.textRow.value, 'my custom proj');
  });

  test('(+) a multi text row with typed text is ticked by the typing alone (T0c L4): [✔] my custom check', () => {
    const S = read(ask({ tabs: ['Project', 'Tools'], current: 1, multi: true, options: CHECKS, checks: [1], focus: 4, text: 'my custom check', button: 'Submit' }));
    assert.deepEqual(S.textRow, { n: 4, value: 'my custom check', checked: true });
  });

  test('(+) an answered single option carries a tick that is removed from the label; so does an answered text row (S3 C)', () => {
    const S = read(ask({ ticks: [2] }));
    assert.equal(S.options[1].label, 'web-shop');
    assert.deepEqual(S.options.map((o) => o.ticked), [false, true, false]);
    const T = read(ask({ ticks: [4], text: 'gamma-x' }).map((r) => (text(r).startsWith('  4.') ? [span('  4. gamma-x ✔')] : r)));
    assert.deepEqual(T.textRow, { n: 4, value: 'gamma-x', ticked: true });
  });

  test('(+) a description wrapped onto two rows joins with one space, at indent 5 and at indent 9', () => {
    const wrapped = [{ label: 'acme-api', desc: ['Open the acme-api project, including the', 'shared libraries.'] }, { label: 'web-shop', desc: 'x' }];
    assert.equal(read(ask({ options: wrapped })).options[0].description, 'Open the acme-api project, including the shared libraries.');
    const wrappedMulti = [{ label: 'lint', desc: ['Run the linter and', 'fix.'] }, { label: 'test', desc: null }];
    const S = read(ask({ multi: true, options: wrappedMulti }));
    assert.equal(S.options[0].description, 'Run the linter and fix.');
    assert.equal(S.options[1].description, null, 'an option may have no description');
  });

  test('(+) a question that wraps onto two rows joins with one space; a label with a description whose first word would have fitted is not a wrapped label', () => {
    assert.equal(read(ask({ question: ['Which project should I open for the', 'weekly release review today?'] })).question, 'Which project should I open for the weekly release review today?');
    // cols 70: a 64-cell option row leaves room for a 4-letter word (64 + 1 + 4 = 69 = cols - 1), so a 4-letter first word is a description
    const row64 = 'x'.repeat(59);
    const S = read(ask({ cols: 70, options: [{ label: row64, desc: 'Open the project.' }, { label: 'web-shop', desc: 'y' }] }), 70);
    assert.equal(S.options[0].label, row64);
    assert.equal(S.options[0].description, 'Open the project.');
  });

  test('(+) the long label of T0b run A (62 characters) with its two-row description reads as one option', () => {
    const long = [
      { label: 'acme-api', desc: 'Open the acme-api project.' },
      { label: 'web-shop storefront with the long checkout and payments service', desc: ['Open the web-shop project, including the checkout service and the payments gateway, with every shared library it', 'needs.'] },
      { label: 'demo-api', desc: 'Open the demo-api project.' },
    ];
    const S = read(ask({ tabs: ['Project', 'Tools', 'Mode'], options: long, question: 'Which project should I open for the weekly release review today?' }));
    assert.equal(S.options[1].label, 'web-shop storefront with the long checkout and payments service');
    assert.match(S.options[1].description, /^Open the web-shop project, including .* every shared library it needs\.$/);
    assert.equal(S.tabs.length, 3);
  });

  test('(+) rows padded with spaces to the pane width, a no-break space instead of a space, and trailing blank rows read the same', () => {
    const plain = read(ask());
    assert.deepEqual(read(ask({}, { pad: true })), plain);
    assert.deepEqual(read(ask({}, { trail: 3 })), plain);
    const nb = ask().map((r) => r.map((sp) => (sp.t === 'Which project should I open?' ? { ...sp, t: 'Which\u00a0project should I open?' } : sp)));
    assert.deepEqual(read(nb), plain);
  });

  test('(+) a subagent list drawn under the footer is cut: the dialog reads the same (M11, S15)', () => {
    const plain = read(ask());
    for (const tree of [1, 2, 5]) assert.deepEqual(read(ask({}, { tree })), plain, `${tree} agents`);
    assert.equal(dialogOnScreen(ask({}, { tree: 2 })), true);
  });

  test('(+) a question whose text mentions bypass sets bypass; so does a label, a description, or a bypass mention within the last 15 rows', () => {
    assert.equal(read(ask({ options: [{ label: 'Bypass permissions', desc: 'x' }, { label: 'b', desc: 'y' }] })).bypass, true);
    assert.equal(read(ask({ options: [{ label: 'a', desc: 'turn off permission checks (bypass mode)' }, { label: 'b', desc: 'y' }] })).bypass, true);
    assert.equal(read(ask({ question: 'Should I BYPASS the checks?' })).bypass, true);
    assert.equal(read(ask({ above: ['', 'the word bypass', ''] })).bypass, true, 'bypassWindow: a row above the strip within the window');
    assert.equal(read(ask()).bypass, false);
  });

  test('(+) the question step is not a permission prompt, not a draft, and not a mode line (S3 Q4)', () => {
    for (const rows of [ask(), ask({ focus: 4, insert: true }), ask({ tabs: ['Tools'], multi: true, options: CHECKS }), ask({}, { tree: 2 })]) {
      assert.equal(promptFromRows(rows), null);
      assert.equal(modeFromRows(rows), 'unknown');
      assert.equal(readDraft({ rows, cursor: { x: 0, y: 5 }, cols: COLS }), null);
      assert.equal(parseDraft(rows, null, COLS), null);
    }
  });
});

describe('readDialogScreen: the review step', () => {
  test('(+) all answered, no warning: the pairs in question order (T0c 8.3)', () => {
    const S = read(rowsFrom(reviewParts()));
    assert.deepEqual(S, {
      kind: 'ask', at: 'review', tabs: [{ header: 'Project', answered: true }, { header: 'Tools', answered: true }], warn: false,
      pairs: [{ question: 'Which project should I open?', answer: 'web-shop' }, { question: 'Which checks should I run?', answer: 'lint, my custom check' }],
      focus: 1, insert: false, bypass: false, top: 2,
    });
  });

  test('(+) the warning row, with no pairs (nothing answered) and with one answered pair (T0c 8.3)', () => {
    const none = read(rowsFrom(reviewParts({ warn: true, answered: [], pairs: [] })));
    assert.equal(none.warn, true);
    assert.deepEqual(none.pairs, []);
    const one = read(rowsFrom(reviewParts({ warn: true, answered: [1], pairs: [{ q: 'Which checks should I run?', a: 'lint, my custom check' }] })));
    assert.equal(one.warn, true);
    assert.equal(one.pairs.length, 1);
    assert.equal(one.tabs[0].answered, false);
  });

  test('(+) the bracketed Submit token of S3 E, and reverse video as the mark', () => {
    assert.equal(read(rowsFrom(reviewParts({ bracket: true }))).at, 'review');
    assert.equal(read(rowsFrom(reviewParts({ mark: 'rev' }))).at, 'review');
  });

  test('(+) focus on Submit answers, on Cancel, or none; the pointer decides', () => {
    assert.equal(read(rowsFrom(reviewParts({ focus: 1 }))).focus, 1);
    assert.equal(read(rowsFrom(reviewParts({ focus: 2 }))).focus, 2);
    assert.equal(read(rowsFrom(reviewParts({ focus: 3 }))).focus, null);
  });

  test('(+) a long question and answer wrap onto continuation rows that join the pair', () => {
    const rows = rowsFrom(reviewParts());
    const at = rowAt(rows, (t) => t.includes('→ web-shop'));
    rows.splice(at + 1, 0, [span('     storefront and payments')]);
    assert.equal(read(rows).pairs[0].answer, 'web-shop storefront and payments');
    const q = rowsFrom(reviewParts());
    q.splice(rowAt(q, (t) => t.includes('● Which project')) + 1, 0, [span('   today?')]);
    assert.equal(read(q).pairs[0].question, 'Which project should I open? today?');
  });

  test('(+) the review has no footer, is a dialog, and a subagent list below its last row is cut', () => {
    const rows = rowsFrom(reviewParts());
    assert.equal(dialogOnScreen(rows), true);
    assert.deepEqual(read(rowsFrom(reviewParts(), { tree: 2 })), read(rows));
    assert.equal(promptFromRows(rows), null);
    assert.equal(readDraft({ rows, cursor: { x: 0, y: 4 }, cols: COLS }), null);
  });

  test('(+) bypass in an answer sets bypass', () => {
    assert.equal(read(rowsFrom(reviewParts({ pairs: [{ q: 'Which mode?', a: 'bypass permissions' }, { q: 'Which checks should I run?', a: 'lint' }] }))).bypass, true);
  });

  // QP1: Claude Code 2.1.328 draws the Review with no `Ready to submit your answers?` row; the options follow the answers.
  test('(+) the 2.1.328 Review (no Ready row) reads like the 2.1.326 one, and both have one sig for the same pairs (QP1)', () => {
    const old = read(rowsFrom(reviewParts()));
    const rows = rowsFrom(reviewParts({ v328: true }));
    assert.equal(rows.some((r) => text(r) === 'Ready to submit your answers?'), false, 'the fixture has no Ready row');
    const S = read(rows);
    assert.equal(S.unreadable, undefined);
    assert.equal(S.at, 'review');
    assert.deepEqual(S.pairs, [{ question: 'Which project should I open?', answer: 'web-shop' }, { question: 'Which checks should I run?', answer: 'lint, my custom check' }]);
    assert.deepEqual(S, old, 'the same reading as the 2.1.326 shape');
    assert.equal(sigOf(S), sigOf(old));
    assert.equal(dialogOnScreen(rows), true);
    assert.deepEqual(dialogCapture(rows, COLS), dialogCapture(rowsFrom(reviewParts()), COLS), 'the capture the page gets is the same too');
    for (const [focus, want] of [[1, 1], [2, 2], [3, null]]) assert.equal(read(rowsFrom(reviewParts({ v328: true, focus }))).focus, want, `focus ${focus}`);
    assert.equal(read(rowsFrom(reviewParts({ v328: true, bracket: true }))).at, 'review');
  });

  test('(+) the 2.1.328 Review with the warning row, and with nothing answered, reads (the warning row there is unverified live, LC-QP-R1)', () => {
    const one = [{ q: 'Which checks should I run?', a: 'lint, my custom check' }];
    const S = read(rowsFrom(reviewParts({ v328: true, warn: true, answered: [1], pairs: one })));
    assert.deepEqual([S.at, S.warn, S.pairs.length, S.tabs[0].answered], ['review', true, 1, false]);
    assert.equal(sigOf(S), sigOf(read(rowsFrom(reviewParts({ warn: true, answered: [1], pairs: one })))), 'the same sig as the 2.1.326 shape');
    const none = read(rowsFrom(reviewParts({ v328: true, warn: true, answered: [], pairs: [] })));
    assert.deepEqual([none.at, none.warn, none.pairs], ['review', true, []]);
  });

  // 0.5.4, QPF F1a: Claude 2.1.329/2.1.330 (LC-QPB) word the Review's warning `Some questions are unanswered` and draw no Ready row.
  const TABS4 = ['Project', 'Tools', 'Mode', 'Name'];
  const PAIRS3 = [{ q: 'Which project should I open?', a: 'web-shop' }, { q: 'Which checks should I run?', a: 'lint' }, { q: 'Which mode should I use?', a: 'fast' }];
  const partial = (o = {}) => reviewParts({ v328: true, warn: true, warnText: 'new', tabs: TABS4, answered: [0, 1, 2], pairs: PAIRS3, ...o });

  test('(+) F1a: the 2.1.329/2.1.330 partial Review (new warning, no Ready row, one question left out) reads, with one sig for either warning text', () => {
    const S = read(rowsFrom(partial()));
    assert.equal(S.unreadable, undefined);
    assert.deepEqual([S.at, S.warn, S.pairs.length, S.tabs.map((t) => t.answered)], ['review', true, 3, [true, true, true, false]]);
    const old = read(rowsFrom(partial({ warnText: 'old' })));
    assert.deepEqual(S, old, 'the same reading as with the 2.1.326 text');
    assert.equal(sigOf(S), sigOf(old));
    assert.deepEqual(dialogCapture(rowsFrom(partial()), COLS), dialogCapture(rowsFrom(partial({ warnText: 'old' })), COLS), 'the capture the page gets is the same');
  });

  test('(+) F1a: the new warning with nothing answered reads: a warning, no pairs', () => {
    const S = read(rowsFrom(partial({ answered: [], pairs: [] })));
    assert.deepEqual([S.at, S.warn, S.pairs], ['review', true, []]);
  });

  test('(\u2212) F1a: the new warning together with a Ready row (the 2.1.326 shape) is `layout`: its shape with that row was never seen', () => {
    assert.equal(reason(rowsFrom(partial({ v328: false }))), 'layout');
    assert.equal(read(rowsFrom(partial({ v328: false, warnText: 'old' }))).at, 'review', 'the old text with the Ready row still reads');
  });

  test('(\u2212) F1a: a near miss of the new warning is `layout` (a trailing dot, a singular, no warning sign, a different case, a trailing word)', () => {
    for (const warnText of ['\u26a0 Some questions are unanswered.', '\u26a0 Some question is unanswered', 'Some questions are unanswered', '\u26a0 some questions are unanswered', '\u26a0 Some questions are unanswered yet']) {
      assert.equal(reason(rowsFrom(partial({ warnText }))), 'layout', warnText);
    }
  });

  test('(\u2212) F1a: the new warning while every question is answered, or with a pair missing, is `layout` (the warning and the pairs must agree with the strip)', () => {
    assert.equal(reason(rowsFrom(partial({ answered: [0, 1, 2, 3], pairs: [...PAIRS3, { q: 'What should the report be called?', a: 'weekly' }] }))), 'layout');
    assert.equal(reason(rowsFrom(partial({ pairs: PAIRS3.slice(0, 2) }))), 'layout');
    assert.equal(reason(rowsFrom(partial({ warn: false }))), 'layout', 'a question left open and no warning');
  });

  test('(+) the 2.1.328 Review: a wrapped question or answer still joins its pair, and a bar before a question row is still taken out', () => {
    const rows = rowsFrom(reviewParts({ v328: true }));
    rows.splice(rowAt(rows, (t) => t.includes('\u2192 web-shop')) + 1, 0, [span('     storefront and payments')]);
    rows.splice(rowAt(rows, (t) => t.includes('\u25cf Which project')) + 1, 0, [span('   today?')]);
    const S = read(rows);
    assert.deepEqual([S.pairs[0].question, S.pairs[0].answer], ['Which project should I open? today?', 'web-shop storefront and payments']);
    const barred = rowsFrom(reviewParts({ v328: true }));
    const at = rowAt(barred, (t) => t.includes('\u25cf Which project'));
    barred[at] = [span(' \u2502 '), ...barred[at].map((s) => ({ ...s, t: s.t.replace(/^ /, '') }))];
    assert.equal(read(barred).unreadable, undefined, 'a barred question row reads');
    assert.deepEqual(read(barred).pairs, read(rowsFrom(reviewParts({ v328: true }))).pairs);
  });
});

describe('readDialogScreen: the plan approval', () => {
  test('(+) focus 1: options indented 3, the text option marked by its hint, the plan rows between the dashed rules (T0b 3.8)', () => {
    const S = read(rowsFrom(planParts()));
    assert.deepEqual(S, {
      kind: 'plan', at: 'plan',
      options: [{ n: 1, label: 'Yes, and use auto mode', text: false }, { n: 2, label: 'Yes, manually approve edits', text: false }, { n: 3, label: 'Tell Claude what to change', text: true }],
      textRow: { n: 3, value: null }, planRows: ['- Reply with the single word done.', '- Stop.'], focus: 1, insert: false, bypass: false, top: 18,
    });
  });

  test('(+) focus 2 and focus 3 (the text option; no INSERT marker even then)', () => {
    assert.equal(read(rowsFrom(planParts({ focus: 2 }))).focus, 2);
    const S = read(rowsFrom(planParts({ focus: 3 })));
    assert.equal(S.focus, 3);
    assert.equal(S.insert, false);
  });

  test('(+) typed text in the text option is the value; the option label stays the constant', () => {
    const S = read(rowsFrom(planParts({ focus: 3, value: 'also add a test' })));
    assert.equal(S.textRow.value, 'also add a test');
    assert.equal(S.options[2].label, PLAN_TEXT_LABEL);
  });

  test('(+) a plan with no text option (no hint row) has none; the filler rows and a long plan are read', () => {
    const S = read(rowsFrom(planParts({ hint: false, labels: ['Yes', 'No'], value: null })));
    assert.equal(S.options.length, 3, 'the third row is a plain option without its hint');
    assert.equal(S.textRow, null);
    assert.equal(S.options[2].text, false);
    const long = Array.from({ length: 30 }, (_, i) => `- step ${i + 1} of the plan`);
    assert.equal(read(rowsFrom(planParts({ prose: long, blanks: 0 }))).planRows.length, 30);
    assert.equal(read(rowsFrom(planParts({ blanks: 19 }))).planRows.length, 2, 'the filler rows are not part of the plan');
  });

  test('(+) a trailing blank row inside the plan rows and the pane height do not change the plan rows', () => {
    const a = read(rowsFrom(planParts({ prose: ['- one', '', '- two'] })));
    assert.deepEqual(a.planRows, ['- one', '', '- two']);
    const plain = read(rowsFrom(planParts())).planRows;
    assert.deepEqual(read(rowsFrom(planParts({ blanks: 19 }))).planRows, plain, 'a taller pane: more filler rows before the rule');
    assert.deepEqual(read(rowsFrom(planParts({ blanks: 1 }))).planRows, plain, 'a shorter pane');
    assert.deepEqual(read(rowsFrom(planParts(), { trail: 3 })).planRows, plain, 'blank rows under the footer');
  });

  test('(+) bypass in the choice area sets bypass', () => {
    assert.equal(read(rowsFrom(planParts({ labels: ['Yes, and use bypass permissions', 'Yes, manually approve edits'] }))).bypass, true);
  });

  // M6 (security review 0.5): the reader wants exactly one `Ready to code?` row above the footer. A plan text, or the conversation above the dialog,
  // that repeats the title would move where the reading starts, so the sig would cover less of the plan: the plan is unreadable instead.
  const forged = (w = COLS - 4) => ['Ready to code?', "Here is Claude's plan:", '╌'.repeat(w), '- forged step'];

  test('(−) M6: a plan text that repeats the title, the intro and a dashed rule is unreadable (layout), not a shorter plan', () => {
    const rows = rowsFrom(planParts({ prose: [...forged(), '- Stop.'] }));
    assert.deepEqual(read(rows), { unreadable: 'layout', kind: 'plan' });
    assert.deepEqual(dialogCapture(rows, COLS), { state: 'unreadable', kind: 'plan', reason: 'layout' });
  });

  test('(−) M6: a second `Ready to code?` row above the footer (in the text above the dialog, or inside the plan) is unreadable', () => {
    assert.deepEqual(read(rowsFrom({ ...planParts(), above: ['⏺ Here is my plan.', 'Ready to code?', ''] })), { unreadable: 'layout', kind: 'plan' }, 'the real title is the last one: only the count refuses it');
    for (const prose of [['- one', 'Ready to code?', '- two'], ['Ready to code?', 'Ready to code?']]) {
      const got = read(rowsFrom(planParts({ prose }))); // the reading would start inside the plan and find no intro: cut. Unreadable either way
      assert.deepEqual([got.kind, typeof got.unreadable], ['plan', 'string'], JSON.stringify(prose));
    }
  });

  test('(+) M6: the repeat is still a dialog for every control that needs a plain box (unreadable is not invisible)', () => {
    const rows = rowsFrom(planParts({ prose: [...forged(), '- Stop.'] }));
    assert.equal(dialogOnScreen(rows), true);
    assert.equal(promptFromRows(rows), null);
    assert.equal(readDraft({ rows, cursor: { x: 0, y: 5 }, cols: COLS }), null);
  });

  test('(+) M6: exactly one title reads as before, with and without text above it', () => {
    assert.equal(read(rowsFrom(planParts())).kind, 'plan');
    assert.equal(read(rowsFrom({ ...planParts(), above: ['⏺ I will plan this.', 'Let me know when you are ready.', ''] })).kind, 'plan');
  });

  test('(+) the plan approval is a dialog, not a prompt, not a draft', () => {
    const rows = rowsFrom(planParts());
    assert.equal(dialogOnScreen(rows), true);
    assert.equal(promptFromRows(rows), null);
    assert.equal(readDraft({ rows, cursor: { x: 0, y: 5 }, cols: COLS }), null);
    assert.equal(modeFromRows(rows), 'unknown');
  });
});

describe('the two dialogs nika recognises but never reads (orchestrator ruling 4)', () => {
  test('(+) "Exit plan mode?" (2 options, no footer) is a dialog on screen and unreadable', () => {
    for (const focus of [1, 2]) {
      const rows = rowsFrom(exitParts(focus));
      assert.equal(dialogOnScreen(rows), true, `focus ${focus}`);
      assert.deepEqual(read(rows), { unreadable: 'layout', kind: null });
      assert.equal(promptFromRows(rows), null);
      assert.equal(modeFromRows(rows), 'unknown');
      assert.equal(dialogCapture(rows, COLS).state, 'unreadable');
    }
  });

  test('(+) the auto-mode nudge is a dialog on screen although its footer is not the last row; no mode, no draft, no prompt, no form', () => {
    const s = nudgeScreen();
    assert.equal(dialogOnScreen(s.rows), true);
    assert.deepEqual(read(s.rows), { unreadable: 'layout', kind: null });
    assert.equal(modeFromRows(s.rows), 'unknown', 'the mode line under the box does not count');
    assert.equal(readDraft(s), null, 'the box under it is not a plain input box');
    assert.equal(parseDraft(s.rows, s.cursor, s.cols), null);
    assert.equal(promptFromRows(s.rows), null);
    assert.deepEqual(dialogCapture(s.rows, COLS), { state: 'unreadable', kind: null, reason: 'layout' });
    assert.equal(bypassWindow(s.rows), false);
  });

  test('(+) the nudge with a subagent list under its mode line is still the nudge', () => {
    const s = nudgeScreen();
    assert.equal(dialogOnScreen([...s.rows, ...subagentRows({ agents: 2 })]), true);
  });

  test('(+) the nudge above a tall input box (1, 6, 10, 12 and 20 rows) is a dialog on screen: no mode, no draft, no form (review I2)', () => {
    for (const box of [1, 6, 10, 12, 20]) {
      const s = nudgeScreen(COLS, box);
      assert.equal(dialogOnScreen(s.rows), true, `box ${box}`);
      assert.deepEqual(read(s.rows), { unreadable: 'layout', kind: null }, `box ${box}`);
      assert.equal(modeFromRows(s.rows), 'unknown', `box ${box}`);
      assert.equal(lastNonBlank(s.rows, 1)[0].trim(), 'Enter to confirm · Esc to cancel', `box ${box}`);
      assert.equal(readDraft(s), null, `box ${box}`);
    }
  });

  test('(−) the two nudge rows quoted above a short question dialog with a bypass option do not hide it: the dialog is read and bypass is set (review I1, probe 2)', () => {
    const quoted = ['⏺ The dialog reads:', '  Teach auto mode about your environment?', '  Enter to confirm · Esc to cancel', ''];
    const rows = ask({ tabs: ['Mode'], options: [{ label: 'bypass permissions', desc: 'Skip every check.' }, { label: 'default', desc: 'Ask each time.' }], above: quoted });
    assert.equal(dialogOnScreen(rows), true);
    assert.equal(bypassWindow(rows), true);
    const S = read(rows);
    assert.equal(S.kind, 'ask');
    assert.equal(S.bypass, true);
    assert.equal(dialogCapture(rows, COLS).bypass, true);
    assert.equal(modeFromRows(rows), 'unknown');
  });

  test('(−) the nudge rows quoted in a message above an idle input box change nothing: the draft, the mode and the prompt read as on any idle screen (review I1)', () => {
    const idle = boxRows({ cols: COLS, lines: ['hello'] });
    const quoted = [[span('⏺ I saw this dialog:')], [span('  Teach auto mode about your environment?')], [span('  Enter to confirm · Esc to cancel')], [span('⏺ Anyway, done.')], []];
    const seen = { ...idle, rows: [...quoted, ...idle.rows], cursor: { ...idle.cursor, y: idle.cursor.y + quoted.length } };
    assert.equal(dialogOnScreen(seen.rows), false);
    assert.equal(modeFromRows(seen.rows), 'auto');
    assert.equal(promptFromRows(seen.rows), null);
    assert.equal(readDraft(seen).text, 'hello');
    assert.equal(bypassWindow(seen.rows), false);
  });

  test('(−) the same box without the nudge rows is an idle screen: a plain box, a mode, no dialog', () => {
    const s = boxRows({ cols: COLS, lines: [''] });
    assert.equal(dialogOnScreen(s.rows), false);
    assert.equal(modeFromRows(s.rows), 'auto');
    assert.notEqual(readDraft(s), null);
  });

  test('(−) a nudge title without its footer, or its footer without the title, is not a dialog', () => {
    const s = nudgeScreen();
    const noFooter = s.rows.filter((r) => !text(r).includes('Enter to confirm'));
    const noTitle = s.rows.filter((r) => !text(r).includes('Teach auto mode'));
    assert.equal(dialogOnScreen(noFooter), false);
    assert.equal(dialogOnScreen(noTitle), false);
    assert.equal(modeFromRows(noTitle), 'auto', 'nothing else changes for such a screen');
  });

  test('(−) Exit plan mode without its title, or with a third row, is not recognised', () => {
    const noTitle = rowsFrom({ ...exitParts(), title: [] });
    assert.equal(dialogOnScreen(noTitle), false);
    const plainTwo = rowsFrom({ above: ['⏺ x', ''], one: ['  ❯ 1. Yes'], two: ['    2. No'] });
    assert.equal(dialogOnScreen(plainTwo), false);
  });
});

describe('dialogOnScreen', () => {
  test('(+) true for every shape: question, multi, review, plan, wrapped footer, vim footers', () => {
    const wrappedFooter = askParts({ cols: 70, footer: ['Enter to select · Tab/Arrow keys to navigate · ctrl+g to', 'edit in Vim · Esc to cancel'] });
    for (const rows of [ask(), ask({ focus: 4, insert: true }), ask({ tabs: ['Tools'], multi: true, options: CHECKS }), rowsFrom(reviewParts()), rowsFrom(planParts()), rowsFrom(wrappedFooter)]) {
      assert.equal(dialogOnScreen(rows), true);
    }
  });

  test('(−) false on idle, busy, permission prompt, trust dialog, slash menu, an empty screen and non-rows', () => {
    const idle = boxRows({ cols: COLS, lines: ['hello'] }).rows;
    const busy = boxRows({ cols: COLS, lines: [''], footer: '⏸ manual mode on · esc to interrupt' }).rows;
    const permission = [...['Do you want to proceed?', '❯ 1. Yes', '  2. Yes, and don\'t ask again', '  3. No', '', 'Esc to cancel'].map(lineOf)];
    const trust = ['Do you trust the files in this folder?', '', '❯ 1. Yes, proceed', '  2. No, exit', '', 'Enter to confirm · Esc to cancel'].map(lineOf);
    const slash = [...boxRows({ cols: COLS, lines: ['/co'] }).rows, lineOf('  /compact    Clear history but keep a summary'), lineOf('  /config     Open config panel')];
    for (const [name, rows] of Object.entries({ idle, busy, permission, trust, slash, empty: [], blank: [[], []] })) assert.equal(dialogOnScreen(rows), false, name);
    for (const bad of [null, undefined, 'x', 5, {}]) assert.equal(dialogOnScreen(bad), false, String(bad));
    assert.equal(read(idle), null);
  });

  test('(−) a lookalike footer ABOVE the real bottom row is not a dialog (the footer is the last row)', () => {
    const rows = [lineOf(footerText()), ...boxRows({ cols: COLS, lines: [''] }).rows];
    assert.equal(dialogOnScreen(rows), false);
    const quoted = [lineOf('ctrl+g to edit in Vim · <plans>/x.md'), lineOf('Ready to code?'), ...boxRows({ cols: COLS, lines: [''] }).rows];
    assert.equal(dialogOnScreen(quoted), false);
  });

  test('(−) the plan footer without Ready to code? above is not a dialog; neither is Review your answers without 2. Cancel last', () => {
    assert.equal(dialogOnScreen([lineOf('hello'), lineOf('   ctrl+g to edit in Vim · <plans>/demo-api.md')]), false);
    const rows = rowsFrom(reviewParts());
    assert.equal(dialogOnScreen(rows.slice(0, -1)), false, 'Cancel row gone');
  });

  test('(−) a lookalike footer, strip or rule in the conversation ABOVE a real dialog does not change what is read', () => {
    const plain = read(ask());
    const fakes = [footerText(), '←  ☐ Fake  ✔ Submit  →', '─'.repeat(COLS), 'ctrl+g to edit in Vim · <plans>/x.md', 'Ready to code?', 'Review your answers'];
    const withoutTop = ({ top, ...rest }) => rest; // the cut (0.5.1 E) moves down with the rows above; nothing else may change
    assert.deepEqual(withoutTop(read(ask({ above: fakes }))), withoutTop(plain));
    // 0.5.4 SF (B1 open question 4): planParts ignores `above`, so the old plan half compared two identical screens. The plan gets its own lookalike list: no `Ready to code?`
    // row (the plan's own title; a second one above it makes the plan refuse as `layout`, by design), and the fakes go in through the parts' `above`.
    const planFakes = fakes.filter((f) => f !== 'Ready to code?');
    assert.notEqual(planFakes.length, fakes.length);
    const planPlain = read(rowsFrom(planParts()));
    const planFaked = read(rowsFrom({ ...planParts(), above: planFakes }));
    assert.notEqual(planPlain, null, 'the plan reads');
    assert.deepEqual(withoutTop(planFaked), withoutTop(planPlain));
    assert.equal(planFaked.top, planPlain.top + planFakes.length - 2, 'moved by the rows added above (the default has two)');
    assert.equal(read(ask({ above: fakes })).top, plain.top + fakes.length - 2, 'moved by the rows added above (the default has two)');
  });

  test('(−) a permission prompt is a prompt: dialogCapture is null while one parses', () => {
    const permission = [lineOf('Do you want to proceed?'), lineOf('❯ 1. Yes'), lineOf('  2. No'), lineOf('Esc to cancel')];
    assert.notEqual(promptFromRows(permission), null);
    assert.equal(dialogCapture(permission, COLS), null);
  });
});

describe('identity and sig (design W1 2.4)', () => {
  const sig = (rows, cols = COLS) => sigOf(read(rows, cols));

  test('(+) stable across focus moves, ticks, answered marks, typed text and INSERT', () => {
    const base = sig(ask({ answered: [], ticks: [] }));
    assert.equal(sig(ask({ focus: 2 })), base);
    assert.equal(sig(ask({ focus: 4, insert: true })), base);
    assert.equal(sig(ask({ focus: 4, text: 'my custom proj' })), base);
    assert.equal(sig(ask({ ticks: [2], answered: [0] })), base);
    assert.equal(sig(ask({ focus: 5 })), base);
    const multi = sig(ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS }));
    assert.equal(sig(ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS, checks: [1, 2] })), multi);
    assert.equal(sig(ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS, focus: 4, text: 'x' })), multi);
    assert.equal(sig(ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS, focus: 'button' })), multi);
    const review = sig(rowsFrom(reviewParts()));
    assert.equal(sig(rowsFrom(reviewParts({ focus: 2 }))), review);
    const plan = sig(rowsFrom(planParts()));
    for (const o of [{ focus: 2 }, { focus: 3 }, { focus: 3, value: 'also add a test' }, { blanks: 19 }]) assert.equal(sig(rowsFrom(planParts(o))), plan);
  });

  test('(+) changes with the tab, the question, a label, a description, a header, multi, a review pair, the warning, a plan row or a plan option', () => {
    const base = sig(ask());
    const changed = [
      ask({ current: 1 }), ask({ question: 'Which project should I close?' }), ask({ options: [{ ...OPTS[0], label: 'acme-api2' }, OPTS[1], OPTS[2]] }),
      ask({ options: [{ ...OPTS[0], desc: 'Open it.' }, OPTS[1], OPTS[2]] }), ask({ tabs: ['Project', 'Other'] }), ask({ options: OPTS.slice(0, 2) }),
      ask({ multi: true }),
    ];
    assert.equal(read(changed.at(-1)).multi, true, 'the last fixture only flips multi');
    const seen = new Set([base]);
    for (const rows of changed) seen.add(sig(rows));
    assert.equal(seen.size, changed.length + 1);
    const rv = [rowsFrom(reviewParts()), rowsFrom(reviewParts({ warn: true, answered: [0], pairs: [{ q: 'Which project should I open?', a: 'web-shop' }] })), rowsFrom(reviewParts({ pairs: [{ q: 'Which project should I open?', a: 'acme-api' }, { q: 'Which checks should I run?', a: 'lint' }] }))];
    assert.equal(new Set(rv.map((r) => sig(r))).size, 3);
    const pl = [rowsFrom(planParts()), rowsFrom(planParts({ prose: ['- Do it.'] })), rowsFrom(planParts({ labels: ['Yes', 'No'] }))];
    assert.equal(new Set(pl.map((r) => sig(r))).size, 3);
  });

  test('(+) the plan sig changes when the last option flips between a plain option and the text option: same label, with and without its hint row (review M2)', () => {
    const withHint = read(rowsFrom(planParts({ hint: true })));
    const without = read(rowsFrom(planParts({ hint: false })));
    assert.deepEqual([withHint.options[2].label, without.options[2].label], [PLAN_TEXT_LABEL, PLAN_TEXT_LABEL]);
    assert.deepEqual([withHint.options[2].text, without.options[2].text], [true, false]);
    assert.notEqual(sigOf(withHint), sigOf(without));
  });

  test('(+) the sig is 16 hex over the kind and the identity; a question, a review and a plan never share one', () => {
    const all = [ask(), rowsFrom(reviewParts()), rowsFrom(planParts())].map((r) => read(r));
    for (const S of all) assert.match(sigOf(S), /^[0-9a-f]{16}$/);
    assert.equal(new Set(all.map(sigOf)).size, 3);
    assert.equal(JSON.parse(identityOf(all[0]))[0], 'ask');
    assert.equal(JSON.parse(identityOf(all[2]))[0], 'plan');
    assert.deepEqual(JSON.parse(identityOf(all[0]))[1].slice(0, 3), ['question', ['Project', 'Tools'], 0]);
  });

  test('(+) the sig of every step without a preview keeps the value it had at 0.5.3 (HEAD of the QP build): the preview marker is on preview steps only', () => {
    const pinned = {
      question: [ask(), '5a9df54a8c7b5ef8'],
      multi: [ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS }), '4bb596a5a352e885'],
      one: [ask({ tabs: ['Project'] }), '08f7eb2dfe99fee2'],
      review: [rowsFrom(reviewParts()), 'fd92069bce804954'],
      plan: [rowsFrom(planParts()), 'e5cec1b227b8a3e7'],
    };
    assert.deepEqual(Object.fromEntries(Object.entries(pinned).map(([name, [rows]]) => [name, sig(rows)])), Object.fromEntries(Object.entries(pinned).map(([name, [, value]]) => [name, value])));
  });

  test('(−) the sig does not depend on the pane height (more rows above), padding, trailing blank rows, a subagent list or a no-break space', () => {
    const base = sig(ask());
    assert.equal(sig(ask({ above: [...Array(30).fill('⏺ older text'), ''] })), base);
    assert.equal(sig(ask({}, { pad: true, trail: 4 })), base);
    assert.equal(sig(ask({}, { tree: 3 })), base);
    const nb = ask().map((r) => r.map((sp) => (sp.t.includes('Which') || sp.t.includes('acme') ? { ...sp, t: sp.t.replace(/ /g, '\u00a0') } : sp)));
    assert.equal(nb.some((r) => r.some((sp) => sp.t.includes('\u00a0'))), true, 'the fixture holds no-break spaces');
    assert.equal(sig(nb), base);
  });
});

describe('otherAllowed', () => {
  test('(+) single-select: always; multi: only on the last tab', () => {
    assert.equal(otherAllowed(read(ask())), true);
    assert.equal(otherAllowed(read(ask({ tabs: ['Project', 'Tools'], current: 1, multi: true, options: CHECKS, button: 'Submit' }))), true);
    assert.equal(otherAllowed(read(ask({ tabs: ['Tools'], multi: true, options: CHECKS, button: 'Submit' }))), true);
  });

  test('(−) a multi question on a tab that is not the last; a review; a plan', () => {
    assert.equal(otherAllowed(read(ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS }))), false);
    assert.equal(otherAllowed(read(rowsFrom(reviewParts()))), false);
    assert.equal(otherAllowed(read(rowsFrom(planParts()))), false);
  });
});

describe('unreadable: every rule of design 2.3 has a fixture', () => {
  test('(−) cut: no top rule above the strip, or no strip at all', () => {
    assert.equal(reason(rowsFrom({ ...askParts(), top: [''] })), 'cut');
    assert.equal(reason(rowsFrom({ ...askParts(), top: [] })), 'cut');
    assert.equal(reason(rowsFrom({ ...askParts(), strip: [] })), 'cut');
    assert.equal(reason(rowsFrom({ ...reviewParts(), top: [''] })), 'cut');
  });

  test('(−) clipped (F16): a header, a label, the question or a review answer ends in an ellipsis (Claude shortened it to the width: more rows never help)', () => {
    assert.equal(reason(ask({ tabs: ['Project', 'To…'] })), 'clipped');
    assert.equal(reason(ask({ options: [{ label: 'acme-ap…', desc: 'x' }, OPTS[1]] })), 'clipped');
    assert.equal(reason(ask({ question: 'Which project should I o…' })), 'clipped');
    assert.equal(reason(rowsFrom(reviewParts({ pairs: [{ q: 'Which?', a: 'a very long answer that was…' }] }))), 'clipped');
    assert.equal(reason(rowsFrom(reviewParts({ pairs: [{ q: 'Which project should…', a: 'x' }] }))), 'clipped');
  });

  test('(−) clipped (F16): a plan option label that ends in an ellipsis is a shortened text too, not a clipped top (plans are never grown, D1)', () => {
    assert.equal(reason(rowsFrom(planParts({ labels: ['Yes, and use auto mo…', 'Yes, manually approve edits'] }))), 'clipped');
    assert.equal(reason(rowsFrom(planParts())), undefined, 'the same plan whole reads');
  });

  test('(−) the top wins over an ellipsis: a clipped strip AND a missing top rule or strip reads cut (rows can show it), never clipped (F16)', () => {
    assert.equal(reason(rowsFrom({ ...askParts({ tabs: ['Project', 'To…'] }), top: [''] })), 'cut');
    assert.equal(reason(rowsFrom({ ...askParts({ question: 'Which project should I o…' }), strip: [] })), 'cut');
    assert.equal(reason(rowsFrom({ ...reviewParts({ pairs: [{ q: 'Which?', a: 'a very long answer that was…' }] }), top: [''] })), 'cut');
  });

  test('(−) cut: a short pane that clipped the strip and the top rule (T0b 3.6, 14 and 10 rows)', () => {
    const rows14 = ['', 'Which project should I open?', '', '❯ 1. acme-api', '     Open the acme-api project.', '  2. web-shop', '     needs.', '↓ 3. demo-api', '     Open the demo-api project.', '─'.repeat(COLS), '  5. Chat about this', '', footerText({ nav: 'Tab/Arrow keys' })].map(lineOf);
    assert.equal(reason(rows14), 'cut');
    const rows10 = [...rowsFrom({ ...askParts({ tabs: ['Project', 'Tools', 'Mode'] }), top: [], options: ['❯ 1. acme-api', '     Open the acme-api project.'] })];
    assert.equal(reason(rows10), 'cut');
  });

  test('(−) cut: a short pane that scrolled the option list (rows start with an up arrow) and lost the top rule', () => {
    const parts = askParts({ tabs: ['Project', 'Tools', 'Mode'], focus: 4 });
    const rows = rowsFrom({ ...parts, top: [], options: ['↑ 2. web-shop', '     Open the web-shop project.', '  3. demo-api', '     Open the demo-api project.', '❯ 4. Type something.'] });
    assert.equal(reason(rows), 'cut');
  });

  test('(−) cut: the plan lacks a dashed rule (more rows can show it); layout: both rules are on screen and the prompt row is missing or unknown (0.5.4, QPF, F3c)', () => {
    assert.equal(reason(rowsFrom({ ...planParts(), d1: [] })), 'cut');
    assert.equal(reason(rowsFrom({ ...planParts(), d2: [] })), 'cut');
    // QPF F3c: with both dashed rules on screen the plan is not cut off at the top, so growing the pane cannot help: a missing prompt row, or one that ends in an ellipsis, is `layout` (it was `cut`)
    assert.equal(reason(rowsFrom({ ...planParts(), prompt: [] })), 'layout');
    assert.equal(reason(rowsFrom({ ...planParts(), prompt: ['   Claude has written up a plan and is ready to execute. Would you like to p…'] })), 'layout', 'a prompt row ending in an ellipsis is "no prompt row": plans are not split (F16)');
  });

  // 0.5.4, QPF F3: at 85 columns Claude wraps the plan's prompt over two rows (LC-QPB m-6/m-7). Such a plan is `wide` (it may have been cut at the edge), never `cut`: growing the pane cannot help.
  const P1 = '   Claude has written up a plan and is ready to execute. Would you like to';
  const WRAP2 = [P1, '   proceed?'];
  const WRAP3 = ['   Claude has written up a plan and is ready', '   to execute. Would you like', '   to proceed?'];
  const wrapped = (prompt, o = {}) => ({ ...planParts({ cols: 85, ...o }), prompt: prompt.map((t) => [span(t, DIM)]) });
  const topOff = (parts) => ({ ...parts, intro: [], d1: [] }); // the plan's opening dashed rule and its intro are above the first row on screen
  const LONG_PATH = `<plans>/${'demo-api-plan-'.repeat(8)}.md`;
  const footer2 = [[span('   ctrl+g to edit in Vim \u00b7', DIM)], [span(`   ${LONG_PATH}`.slice(0, 85), DIM)]];

  test('(+) F3: a plan whose prompt wraps over 2 or 3 rows is `wide`, with both dashed rules on screen and with the top off screen (not `cut`, so no grow)', () => {
    for (const prompt of [WRAP2, WRAP3]) {
      assert.deepEqual(read(rowsFrom(wrapped(prompt)), 85), { unreadable: 'wide', kind: 'plan' }, `${prompt.length} rows`);
      assert.deepEqual(read(rowsFrom(topOff(wrapped(prompt))), 85), { unreadable: 'wide', kind: 'plan' }, `${prompt.length} rows, top off screen`);
      assert.deepEqual(dialogCapture(rowsFrom(topOff(wrapped(prompt))), 85), { state: 'unreadable', kind: 'plan', reason: 'wide' });
    }
    assert.equal(dialogOnScreen(rowsFrom(wrapped(WRAP2))), true);
  });

  test('(\u2212) F3: a wrapped prompt that does not join to the prompt is not proven: `cut` with the top off screen (as before), `layout` with both dashed rules on screen (F3c)', () => {
    const cases = {
      'a word changed': [P1, '   continue?'],
      'a row missing': [P1],
      'a blank row between the rule and the rows': ['', ...WRAP2],
      'a blank row between the two rows': [P1, '', '   proceed?'],
      'the rows at indent 2': ['  Claude has written up a plan and is ready to execute. Would you like to', '  proceed?'],
      'the rows at indent 4': ['    Claude has written up a plan and is ready to execute. Would you like to', '    proceed?'],
      'the second row at indent 5': [P1, '     proceed?'],
      'four rows': ['   Claude has written up a plan', '   and is ready to execute.', '   Would you like', '   to proceed?'],
      'rows that start the prompt twice': [P1, '   proceed? proceed?'],
    };
    for (const [name, prompt] of Object.entries(cases)) {
      assert.equal(reason(rowsFrom(topOff(wrapped(prompt))), 85), 'cut', `${name}, top off screen`);
      assert.equal(reason(rowsFrom(wrapped(prompt)), 85), 'layout', `${name}, both rules on screen`);
    }
  });

  test('(+) F3: a plan that fits (one prompt row) still reads at 120 columns, and its top off screen is still `cut`', () => {
    assert.equal(read(rowsFrom(planParts())).kind, 'plan');
    assert.equal(read(rowsFrom(planParts())).unreadable, undefined);
    assert.equal(reason(rowsFrom(topOff(planParts()))), 'cut');
  });

  // F3b (owner ruling OQ2): a plan whose footer already wraps (the plan file's path is wider than the pane) is `wide` at any height, so it is never `cut` and never grows.
  test('(+) F3b: a plan with a wrapped footer (the path on a second row) and its top off screen is `wide`, not `cut`', () => {
    const base = { ...planParts({ cols: 85 }), footer: footer2 };
    assert.deepEqual(read(rowsFrom(topOff(base)), 85), { unreadable: 'wide', kind: 'plan' });
    assert.deepEqual(read(rowsFrom(base), 85), { unreadable: 'wide', kind: 'plan' }, 'with both rules on screen it was wide already');
  });

  test('(\u2212) F3b: a plan with one footer row and its top off screen is still `cut` (it grows), at 85 and at 106 columns', () => {
    assert.equal(reason(rowsFrom(topOff(planParts({ cols: 85 }))), 85), 'cut', 'no wrapped prompt, one footer row');
    assert.equal(reason(rowsFrom({ ...topOff(planParts({ cols: 106 })), footer: [[span('   ctrl+g to edit in Vim \u00b7 <plans>/demo-api.md', DIM)]] }), 106), 'cut');
  });

  test('(−) wide: a description row, or any region row, as wide as the pane (it may be cut there)', () => {
    const long = [{ label: 'acme-api', desc: `${'d'.repeat(COLS - 5)}` }, OPTS[1]];
    assert.equal(reason(ask({ options: long })), 'wide');
    const fits = [{ label: 'acme-api', desc: `Open ${'d'.repeat(COLS - 11)}` }, OPTS[1]];
    assert.equal(read(ask({ options: fits })).options[0].description.length, COLS - 6, 'one cell less is the widest row Claude draws');
    assert.equal(reason(ask({ question: 'q'.repeat(COLS) })), 'wide');
    assert.equal(reason(rowsFrom({ ...askParts(), strip: [[span(`←  ☐ Project  ${'x'.repeat(COLS)}  ✔ Submit  →`)]] })), 'wide', 'the strip is a region row too');
  });

  test('(−) wide: a label row followed by a row whose first word would not have fitted behind it (a wrapped label)', () => {
    // cols 70: a 64-cell row leaves room for 4 more cells; a 5-letter first word cannot be a description, it may be the rest of the label
    const row64 = 'x'.repeat(59);
    assert.equal(reason(ask({ cols: 70, options: [{ label: row64, desc: 'Opens the project.' }, { label: 'web-shop', desc: 'y' }] }), 70), 'wide');
    const wrapped = [{ label: 'web-shop storefront with the long', desc: ['checkout and payments service', 'Open the web-shop project.'] }, OPTS[1]];
    assert.equal(reason(ask({ cols: 40, options: wrapped, tabs: ['Project'] }), 40), 'wide', 'T0b 3.5: the label continuation at indent 5 looks like a description');
  });

  test('(\u2212) a footer wrapped onto two or three rows is read only when each row but the last was too full to take the next word (0.5.4, QP; was: never read, orchestrator ruling 1)', () => {
    const two = askParts({ cols: 70, footer: ['Enter to select \u00b7 Tab/Arrow keys to navigate \u00b7 ctrl+g to edit in Vim', '\u00b7 Esc to cancel'], focus: 4 });
    const S2 = read(rowsFrom({ ...two, footer: [two.footer[0], two.footer[1]] }), 70);
    assert.equal(S2.unreadable, undefined, 'the first row is 68 cells: the next word (1 cell) does not fit in a 70-column pane, so Claude wrapped it');
    assert.equal(S2.kind, 'ask');
    assert.equal(reason(rowsFrom(two), 90), 'layout', 'the same two rows in a 90-column pane were split by hand: Claude would have kept the first word on the first row');
    const three = askParts({ cols: 40, tabs: ['Project'], footer: ['-- INSERT -- \u00b7 Enter to select \u00b7', '\u2191/\u2193 to navigate \u00b7 ctrl+g to', 'edit in Vim'], focus: 4 });
    assert.equal(reason(rowsFrom(three), 40), 'layout', 'the first row (32 cells) has room for the next word, so the split is no wrap');
    assert.equal(dialogOnScreen(rowsFrom(three)), true, 'still a dialog on screen');
    const t0b = askParts({ cols: 70, focus: 4, footer: ['-- INSERT -- \u00b7 Enter to select \u00b7', 'Tab/Arrow keys to navigate \u00b7 ctrl+g to', 'edit in Vim'] });
    assert.equal(reason(rowsFrom(t0b), 70), 'layout', 'the INSERT footer of T0b 3.5, three rows, in a pane wide enough for the whole footer');
    assert.equal(read(rowsFrom(t0b), 70).kind, 'ask');
  });

  test('(−) wide: a plan whose option label wraps onto a second row, or whose footer wraps', () => {
    const rows = rowsFrom({ ...planParts(), options: ['   ❯ 1. Yes, and use auto mode and a very long', '     continuation of that label', '     2. Yes, manually approve edits'] });
    assert.equal(reason(rows), 'wide');
    assert.equal(reason(rowsFrom({ ...planParts({ cols: 60 }), footer: ['   ctrl+g to edit in Vim ·', '   <plans>/demo-api.md'] }), 60), 'wide');
  });

  test('(−) wide: the pane width is unknown or too small to trust', () => {
    for (const cols of [undefined, null, 'x', 19, 0, NaN, 120.5]) assert.equal(readDialogScreen(ask(), cols).unreadable, 'wide', String(cols));
  });

  test('(−) the T0b 40-column capture: strip headers cut with an ellipsis (clipped, F16), wrapped question, label and footer: unreadable, never a form', () => {
    const w = 40;
    const lines = [
      '─'.repeat(w), '←  ☐ Project  ☐ To…  ☐ Mo…  ✔ Submit  →', '', 'Which project should I open for the', 'weekly release review today?', '',
      '❯ 1. acme-api', '     Open the acme-api project.', '  2. web-shop storefront with the long', '     checkout and payments service', '     Open the web-shop project,',
      '     including the checkout service and', '     the payments gateway, with every', '     shared library it needs.', '  3. demo-api', '     Open the demo-api project.',
      '  4. Type something.', '─'.repeat(w), '  5. Chat about this', '', 'Enter to select · Tab/Arrow keys to', 'navigate · Esc to cancel',
    ];
    const rows = [[], ...lines.map((l, i) => (i === 1 ? strip({ tabs: ['Project', 'To…', 'Mo…'], submit: true }) : lineOf(l)))];
    assert.equal(dialogOnScreen(rows), true);
    assert.equal(read(rows, w).unreadable, 'clipped');
    assert.equal(dialogCapture(rows, w).state, 'unreadable');
  });

  test('(−) numbers: an option number above 9 (8 options + the text row + the chat row = 10)', () => {
    const eight = Array.from({ length: 8 }, (_, i) => ({ label: `opt${i + 1}`, desc: 'd' }));
    assert.equal(reason(ask({ options: eight })), 'numbers');
    const seven = eight.slice(0, 7);
    assert.equal(read(ask({ options: seven })).chat, 9, 'k = 7 is the most: the chat row is 9');
  });

  test('(−) numbers: a gap, a wrong chat row number, a missing chat row, and the text row not being k+1', () => {
    const gap = askParts();
    assert.equal(reason(rowsFrom({ ...gap, options: gap.options.map((r) => (text(r).startsWith('  3.') ? [span('  4. demo-api')] : r)) })), 'numbers');
    assert.equal(reason(rowsFrom({ ...askParts(), chat: ['  7. Chat about this'] })), 'numbers');
    assert.equal(reason(rowsFrom({ ...askParts(), chat: [''] })), 'numbers');
    assert.equal(reason(rowsFrom({ ...askParts(), question: ['Which?'], options: ['❯ 2. acme-api', '  3. web-shop', '  4. Type something.'] })), 'numbers');
  });

  test('(−) numbers: a button row in a single-select question, and a multi question without one', () => {
    const single = askParts();
    assert.equal(reason(rowsFrom({ ...single, options: [...single.options, '     Next'] })), 'numbers');
    const multi = askParts({ multi: true, options: CHECKS });
    assert.equal(reason(rowsFrom({ ...multi, options: multi.options.slice(0, -1) })), 'numbers');
  });

  test('(−) tab: none of the tab tokens is marked, or two are, or a token is marked in part', () => {
    assert.equal(reason(ask({ mark: 'none' })), 'tab');
    assert.equal(reason(ask({ current: [0, 1] })), 'tab');
    assert.equal(reason(ask({ current: [] })), 'tab');
    const rows = ask();
    const at = rowAt(rows, (t) => t.includes('Project') && t.includes('Tools'));
    rows[at] = rows[at].map((sp) => (sp.t === ' ☐ Project ' ? [span(' ☐ Pro', MARK.bg), span('ject ')] : [sp])).flat();
    assert.equal(reason(rows), 'tab');
  });

  test('(−) tab: the Submit token is marked on a question step, or not marked on the review', () => {
    assert.equal(reason(ask({ current: ['submit'] })), 'tab');
    assert.equal(reason(rowsFrom(reviewParts({ current: 0 }))), 'tab');
    assert.equal(reason(rowsFrom(reviewParts({ mark: 'none' }))), 'tab');
  });

  test('(−) layout: duplicate labels, a label that is a placeholder, a glyph in a header or label', () => {
    assert.equal(reason(ask({ options: [OPTS[0], { ...OPTS[1], label: 'acme-api' }] })), 'layout');
    assert.equal(reason(ask({ options: [OPTS[0], { ...OPTS[1], label: 'Chat about this' }] })), 'layout');
    assert.equal(reason(ask({ options: [OPTS[0], { ...OPTS[1], label: 'Type something.' }] })), 'layout');
    assert.equal(reason(ask({ tabs: ['Project', 'A☒B'] })), 'layout');
    assert.equal(reason(ask({ options: [OPTS[0], { ...OPTS[1], label: 'web ☐ shop' }] })), 'layout');
    assert.equal(reason(ask({ tabs: ['Project', 'A ☒ B'] })), 'layout', 'a glyph token one space after another cannot be a second tab');
  });

  test('(−) layout: a status glyph in the question (review M1)', () => {
    for (const q of ['Pick ☐ or ☒ ?', 'Which ✔ project?', 'Which project☒?']) assert.equal(reason(ask({ question: q })), 'layout', q);
    assert.equal(read(ask({ question: 'Which project should I open?' })).question, 'Which project should I open?');
  });

  test('(−) layout: a rule row or a strip-like row among the question rows could be taken for the real ones (review M4)', () => {
    assert.equal(reason(ask({ question: ['Which project should I open?', '─'.repeat(30)] })), 'layout', 'a rule row');
    assert.equal(reason(ask({ question: ['Which project should I open?', '── notes ──'] })), 'layout', 'a labelled rule row');
    assert.equal(reason(ask({ question: ['Which project should I open?', ' ☐ Notes  ☐ More'] })), 'layout', 'a strip-like row');
    assert.equal(reason(ask({ question: ['Which project should I open?', 'It has a dash - in it.'] })), undefined, 'ordinary rows still read');
  });

  test('(−) layout: the footer and the strip disagree, or a multi / several-tab strip has no Submit', () => {
    assert.equal(reason(ask({ nav: '↑/↓' })), 'layout', 'up/down hint with two tabs');
    assert.equal(reason(ask({ tabs: ['Project'], nav: 'Tab/Arrow keys' })), 'layout', 'one tab, no Submit, Tab hint');
    assert.equal(reason(ask({ tabs: ['Tools'], multi: true, options: CHECKS, submit: false })), 'layout', 'multi without Submit');
    assert.equal(reason(ask({ tabs: ['Project', 'Tools'], submit: false })), 'layout', 'two tabs without Submit');
  });

  test('(−) layout: a header, label, question, description or answer over its maximum', () => {
    assert.equal(reason(ask({ tabs: ['Project', 'h'.repeat(HEADER_MAX + 1)] })), 'layout');
    assert.equal(read(ask({ tabs: ['Project', 'h'.repeat(HEADER_MAX)] })).tabs[1].header.length, HEADER_MAX);
    assert.equal(reason(ask({ cols: 400, options: [{ label: 'l'.repeat(LABEL_MAX + 1), desc: 'd' }, OPTS[1]] }), 400), 'layout');
    assert.equal(reason(ask({ cols: 800, question: 'q'.repeat(QUESTION_MAX + 1) }), 800), 'layout');
    assert.equal(reason(ask({ cols: 800, options: [{ label: 'a', desc: 'd'.repeat(DESC_MAX + 1) }, OPTS[1]] }), 800), 'layout');
    assert.equal(reason(rowsFrom(reviewParts({ cols: 800, pairs: [{ q: 'Which?', a: 'a'.repeat(ANSWER_MAX + 1) }] })), 800), 'layout');
    assert.equal(read(ask({ cols: 800, question: 'q'.repeat(QUESTION_MAX) }), 800).question.length, QUESTION_MAX);
  });

  test('(−) layout: a mix of checkbox and plain labels, an unknown row among the options, two pointers, a blank row inside the list', () => {
    const multi = askParts({ multi: true, options: CHECKS });
    assert.equal(reason(rowsFrom({ ...multi, options: multi.options.map((r) => (text(r).includes('[ ] test') ? [span('  2. test')] : r)) })), 'layout');
    const single = askParts();
    assert.equal(reason(rowsFrom({ ...single, options: [...single.options.slice(0, 2), '  stray row at indent two', ...single.options.slice(2)] })), 'layout');
    assert.equal(reason(rowsFrom({ ...single, options: single.options.map((r) => (text(r).startsWith('  2.') ? [span('❯ 2. web-shop')] : r)) })), 'layout');
    assert.equal(reason(rowsFrom({ ...single, options: [...single.options.slice(0, 2), '', ...single.options.slice(2)] })), 'layout');
    assert.equal(reason(rowsFrom({ ...single, options: single.options.map((r) => (text(r).includes('Open the acme-api') ? [span('      Open the acme-api project.')] : r)) })), 'layout', 'a description at the wrong indent');
  });

  test('(−) layout: the button label does not match the tab (Submit belongs to the last tab, Next to any other)', () => {
    assert.equal(reason(ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS, button: 'Submit' })), 'layout');
    assert.equal(reason(ask({ tabs: ['Project', 'Tools'], current: 1, multi: true, options: CHECKS, button: 'Next' })), 'layout');
  });

  test('(−) layout: the review disagrees with its strip: a pair count other than the answered tabs, a warning with every tab answered, none with a tab open (review M4)', () => {
    const one = [{ q: 'Which project should I open?', a: 'web-shop' }];
    assert.equal(reason(rowsFrom(reviewParts({ answered: [0, 1], pairs: one }))), 'layout', 'two answered tabs, one pair');
    assert.equal(reason(rowsFrom(reviewParts({ answered: [0], warn: true }))), 'layout', 'one answered tab, two pairs');
    assert.equal(reason(rowsFrom(reviewParts({ answered: [0, 1], warn: true }))), 'layout', 'a warning with every tab answered');
    assert.equal(reason(rowsFrom(reviewParts({ answered: [0], pairs: one }))), 'layout', 'a tab still open and no warning');
    assert.equal(read(rowsFrom(reviewParts({ answered: [0], warn: true, pairs: one }))).at, 'review', 'consistent: read');
    assert.equal(read(rowsFrom(reviewParts())).at, 'review', 'consistent: read');
  });

  test('(−) layout: the review lacks its heading, the question, or has a pair without an answer, or a stray row', () => {
    assert.equal(dialogOnScreen(rowsFrom({ ...reviewParts(), heading: [] })), false, 'without the heading it is not recognised at all');
    // QP1, changed on purpose. Old: `assert.equal(reason(rowsFrom({ ...reviewParts(), ready: [] })), 'layout')`. This fixture is the 2.1.328 shape (no Ready
    // row, the options after the answers), which now reads; the old intent (no Ready row and no column-0 options) is the next test.
    assert.equal(read(rowsFrom({ ...reviewParts(), ready: [] })).at, 'review', 'no Ready row, options at column 0: the 2.1.328 shape');
    const noAnswer = reviewParts();
    assert.equal(reason(rowsFrom({ ...noAnswer, pairs: [[span(' ● Which project should I open?')]] })), 'layout');
    assert.equal(reason(rowsFrom({ ...noAnswer, pairs: [...noAnswer.pairs, [span('stray')]] })), 'layout');
    assert.equal(reason(rowsFrom({ ...noAnswer, submit: ['❯ 1. Send answers'] })), 'layout');
  });

  test('(\u2212) layout (QP1): a Review with no Ready row ends only at a column-0 `1.` option: the options indented, or no Submit answers option, are refused', () => {
    const v = (o) => ({ ...reviewParts({ v328: true }), ...o });
    assert.equal(read(rowsFrom(v())).at, 'review', 'control: the 2.1.328 shape reads');
    assert.equal(reason(rowsFrom(v({ submit: ['    1. Submit answers'], cancel: ['    2. Cancel'] }))), 'layout', 'both options indented 4');
    assert.equal(reason(rowsFrom(v({ submit: ['   1. Submit answers'] }))), 'layout', 'Submit answers indented 3 (an answer continuation, not an option)');
    assert.equal(reason(rowsFrom(v({ submit: ['    \u276f 1. Submit answers'] }))), 'layout', 'Submit answers indented 4 with the pointer');
    assert.equal(reason(rowsFrom(v({ submit: [] }))), 'layout', 'Cancel only (the 2.1.328 shape)');
    assert.equal(reason(rowsFrom(v({ submit: [], cancel: ['\u276f 2. Cancel'] }))), 'layout', 'Cancel only, with the pointer');
    assert.equal(reason(rowsFrom({ ...reviewParts(), submit: [] })), 'layout', 'Cancel only (the 2.1.326 shape, unchanged)');
    assert.equal(reason(rowsFrom(v({ submit: ['\u276f 1. Send answers'] }))), 'layout', 'another label');
    assert.equal(reason(rowsFrom({ ...reviewParts(), ready: [], submit: ['    1. Submit answers'], cancel: ['    2. Cancel'] })), 'layout', 'the old intent of the test above: no Ready row and the options indented');
  });

  test('(\u2212) layout (QP1): an answer continuation row that reads `1. Submit answers` with 3 leading spaces stays an answer, not the end of the pairs', () => {
    for (const v328 of [true, false]) {
      const rows = rowsFrom(reviewParts({ v328 }));
      rows.splice(rowAt(rows, (t) => t.includes('\u2192 web-shop')) + 1, 0, [span('   1. Submit answers')]);
      const S = read(rows);
      assert.equal(S.at, 'review', `v328 ${v328}`);
      assert.deepEqual(S.pairs[0], { question: 'Which project should I open?', answer: 'web-shop 1. Submit answers' }, `v328 ${v328}: the row is part of the answer`);
      assert.equal(S.pairs.length, 2, `v328 ${v328}: the second pair is still read`);
      assert.equal(S.focus, 1, `v328 ${v328}: the real option rows are the ones read`);
    }
  });

  test('(\u2212) QP1: a column-0 `2.` row among the pairs is a stray row (reading goes on), not the end of the pairs', () => {
    // Reading goes on past the stray row (it adds `layout`), so a clipped answer after it still reports `clipped`, which outranks `layout` in REASONS.
    // A reader that ended the pairs at any column-0 option row would stop there and report `layout`.
    const cut = `web-shop and more${String.fromCharCode(0x2026)}`;
    for (const v328 of [true, false]) {
      const rows = rowsFrom(reviewParts({ v328, pairs: [{ q: 'Which project should I open?', a: cut }, { q: 'Which checks should I run?', a: 'lint' }] }));
      assert.equal(reason(rows), 'clipped', `v328 ${v328}: control, no stray row`);
      rows.splice(rowAt(rows, (t) => t.includes(cut)) + 1, 0, [span('  2. Cancel')]);
      assert.equal(reason(rows), 'clipped', `v328 ${v328}: the stray row is refused, and reading went on to the clipped answer`);
      rows.splice(rowAt(rows, (t) => t.includes(cut)), 1, [span('   \u2192 web-shop')]);
      assert.equal(reason(rows), 'layout', `v328 ${v328}: the stray row alone is a layout`);
    }
  });

  test('(−) layout: a plan without its introduction, with a stray row between the rule and the prompt, or with the text option not last', () => {
    assert.equal(reason(rowsFrom({ ...planParts(), intro: [] })), 'layout');
    assert.equal(reason(rowsFrom({ ...planParts(), fill: ['   something unexpected'] })), 'layout');
    const p = planParts();
    assert.equal(reason(rowsFrom({ ...p, options: [p.options[0], p.options[2], p.options[3], p.options[1]] })), 'numbers');
  });

  test('(−) numbers: a plan with a single option, or numbered with a gap', () => {
    assert.equal(reason(rowsFrom({ ...planParts(), options: ['   ❯ 1. Yes, and use auto mode'] })), 'numbers');
    assert.equal(reason(rowsFrom({ ...planParts(), options: ['   ❯ 1. Yes', '     3. No'] })), 'numbers');
  });

  test('(−) survey: a feedback survey on screen (it takes digits) wins over a readable dialog', () => {
    const rows = ask({ above: ['How is Claude doing this session? (optional)', '  1: Bad    2: Fine    3: Good    0: Dismiss'] });
    assert.equal(reason(rows), 'survey');
    assert.equal(dialogCapture(rows, COLS).reason, 'survey');
    assert.equal(reason(rowsFrom({ ...planParts(), above: ['How is Claude doing this session? (optional)'] })), 'survey');
  });

  test('(−) survey (M1): Claude\'s post-rating row "(Optional) Press [1] to tell us more" (a 1 there opens /feedback) also wins over a readable dialog; the Thanks row alone and a quote do not', () => {
    const AFTER = ['Thanks for the feedback!', '(Optional) Press [1] to tell us more · /feedback'];
    assert.equal(reason(ask({ above: AFTER })), 'survey');
    assert.equal(dialogCapture(ask({ above: AFTER }), COLS).reason, 'survey');
    assert.equal(reason(ask({ above: [AFTER[1]] })), 'survey', 'the row alone');
    assert.equal(reason(rowsFrom({ ...planParts(), above: ['(Optional) Press [1] to tell us more'] })), 'survey', 'a plan too, the words alone');
    assert.equal(reason(ask({ above: [AFTER[0]] })), undefined, 'the Thanks row alone is a model line: the dialog reads');
    assert.equal(reason(ask({ above: ['Claude said: (Optional) Press [1] to tell us more'] })), undefined, 'a quote mid-row');
  });

  test('(−) the first failing rule decides, in the order of REASONS (cut before clipped before wide before numbers before tab before layout before survey)', () => {
    const cutAndWide = ask({ cols: 70, tabs: ['Project', 'To…'], footer: ['Enter to select · Tab/Arrow keys to navigate', '· Esc to cancel'] });
    assert.equal(reason(cutAndWide, 70), 'clipped');
    assert.equal(reason(rowsFrom({ ...askParts({ cols: 70, tabs: ['Project', 'To…'] }), top: [''] }), 70), 'cut');
    // RV16 M1 (round 1): a clipped top beats `wide`: the page grows only on `cut`, so this decides whether a narrow panel grows. 0.5.4 (QP): a footer split by hand is
    // `layout` now (a wrapped one is read), so a pane narrower than the minimum is the `wide` cause here.
    const wrapped = ['Enter to select · Tab/Arrow keys to navigate', '· Esc to cancel'];
    assert.equal(reason(ask({ cols: 70, footer: wrapped }), 70), 'layout', 'the hand-split footer alone (was wide)');
    assert.equal(reason(rowsFrom({ ...askParts({ cols: 70, footer: wrapped }), top: [''] }), 70), 'cut', 'with the top clipped too');
    assert.equal(reason(ask({ cols: 19 }), 19), 'wide', 'a pane narrower than the minimum');
    assert.equal(reason(rowsFrom({ ...askParts({ cols: 19 }), top: [''] }), 19), 'cut', 'a clipped top beats a pane that is too narrow');
    const wideAndTab = ask({ cols: 19, mark: 'none' });
    assert.equal(reason(wideAndTab, 19), 'wide');
    assert.equal(reason(ask({ mark: 'none', options: [OPTS[0], { ...OPTS[1], label: 'acme-api' }] })), 'tab');
  });

  test('(−) the kind of an unreadable dialog says ask or plan; the shapes nika never reads say null', () => {
    assert.equal(read(ask({ mark: 'none' })).kind, 'ask');
    assert.equal(read(rowsFrom({ ...planParts(), d1: [] })).kind, 'plan');
    assert.equal(read(rowsFrom(exitParts())).kind, null);
  });

  test('(−) never throws on junk rows or an odd span', () => {
    for (const rows of [[], [[]], [[{}]], [[{ t: 5 }]], [[{ t: 'Enter to select · ↑/↓ to navigate', s: null }]], [null, undefined]]) {
      assert.doesNotThrow(() => { readDialogScreen(rows, COLS); dialogCapture(rows, COLS); dialogOnScreen(rows); });
    }
    const odd = ask();
    odd[rowAt(odd, (t) => t.includes('Project') && t.includes('Tools'))] = [{ t: '←  ☐ Project  ☐ Tools  ✔ Submit  →' }];
    assert.equal(reason(odd), 'tab', 'a span without a style marks nothing');
  });
});

describe('dialogCapture (design W1 3)', () => {
  test('(+) a question step: the ready shape, with a checked mark on every option', () => {
    const c = dialogCapture(ask(), COLS);
    assert.deepEqual(c, {
      state: 'ready', kind: 'ask', at: 'question', sig: sigOf(read(ask())), bypass: false, top: 2,
      tabs: [{ header: 'Project', answered: false }, { header: 'Tools', answered: false }], current: 0, final: false, question: 'Which project should I open?', multi: false, other: true,
      options: [{ n: 1, label: 'acme-api', description: 'Open the acme-api project.', checked: false }, { n: 2, label: 'web-shop', description: 'Open the web-shop project.', checked: false }, { n: 3, label: 'demo-api', description: 'Open the demo-api project.', checked: false }],
      typed: null,
    });
    const m = dialogCapture(ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS, checks: [2] }), COLS);
    assert.equal(m.multi, true);
    assert.equal(m.other, false, 'a multi question that is not on the last tab');
    assert.deepEqual(m.options.map((o) => o.checked), [false, true, false]);
  });

  test('(+) final: a single tab with a single-select question', () => {
    assert.equal(dialogCapture(ask({ tabs: ['Project'] }), COLS).final, true);
    assert.equal(dialogCapture(ask({ tabs: ['Project', 'Tools'] }), COLS).final, false);
    assert.equal(dialogCapture(ask({ tabs: ['Tools'], multi: true, options: CHECKS, button: 'Submit' }), COLS).final, false);
  });

  test('(+) the review and the plan shapes', () => {
    const r = dialogCapture(rowsFrom(reviewParts({ warn: true, answered: [0], pairs: [{ q: 'Which project should I open?', a: 'web-shop' }] })), COLS);
    assert.deepEqual(Object.keys(r), ['state', 'kind', 'at', 'sig', 'bypass', 'top', 'tabs', 'warn', 'pairs']);
    assert.equal(r.warn, true);
    const p = dialogCapture(rowsFrom(planParts()), COLS);
    assert.deepEqual(p.options[2], { n: 3, label: 'Tell Claude what to change', text: true });
    assert.deepEqual(Object.keys(p), ['state', 'kind', 'at', 'sig', 'bypass', 'top', 'options']);
    assert.equal(p.kind, 'plan');
  });

  test('(+) bypass is carried; the plan prose and the typed text are not', () => {
    assert.equal(dialogCapture(ask({ question: 'Allow bypass?' }), COLS).bypass, true);
    const p = dialogCapture(rowsFrom(planParts({ focus: 3, value: 'typed secret' })), COLS);
    assert.equal(JSON.stringify(p).includes('typed secret'), false);
    assert.equal(JSON.stringify(p).includes('single word'), false);
  });

  test('(−) null with no dialog; unreadable shapes carry the kind and the reason only', () => {
    assert.equal(dialogCapture(boxRows({ cols: COLS }).rows, COLS), null);
    assert.equal(dialogCapture([], COLS), null);
    assert.deepEqual(dialogCapture(ask({ mark: 'none' }), COLS), { state: 'unreadable', kind: 'ask', reason: 'tab' });
    assert.deepEqual(dialogCapture(rowsFrom({ ...planParts(), d1: [] }), COLS), { state: 'unreadable', kind: 'plan', reason: 'cut' });
  });

  test('(−) every string in a ready capture is clean: no control characters, bounded', () => {
    const c = dialogCapture(ask({ question: 'Which\u0007 project\u009b?', options: [{ label: 'acme\u200b-api', desc: 'Open\u001b[31m it.' }, OPTS[1]] }), COLS);
    const all = JSON.stringify(c);
    assert.equal(/[\u0000-\u001f\u007f-\u009f\u200b]/.test(all), false);
    assert.equal(c.options[0].label, 'acme -api');
  });
});

// ---- 0.5.1 E: `top`, the screen row a crop of the terminal view starts at (display only; never part of sig or identity) -------------------------------
describe('dialogCapture: top (0.5.1 E)', () => {
  const isRule = (rows, x) => /^ *─+ *$/.test(text(rows[x]));
  /** The strip row of a question or review fixture: the row with a tab token of the first tab. */
  const stripAt = (rows) => rowAt(rows, (t) => /[☐☒] (?:Project|Tools)/.test(t));
  const planPromptAt = (rows) => rowAt(rows, (t) => t.includes('Claude has written up a plan'));
  // sigOf of the default fixtures as the code computed them before `top` existed: adding the field must not move them.
  const PIN = { question: '5a9df54a8c7b5ef8', review: 'fd92069bce804954', plan: 'e5cec1b227b8a3e7' };

  test('(+) a question step: top is the rule row directly above the tab strip, for every tab shape and any rows around it', () => {
    const shapes = {
      'several tabs': {}, 'one tab': { tabs: ['Project'] }, 'multi, last tab': { tabs: ['Tools', 'Project'], multi: true, options: CHECKS, current: 1, button: 'Submit' },
      'long transcript above': { above: ['⏺ one', '', '⏺ two', '', '⏺ three', ''] }, 'no row above the rule': { above: [] },
    };
    for (const [name, o] of Object.entries(shapes)) {
      for (const shape of [undefined, { pad: true, trail: 3 }, { tree: 2 }]) {
        const rows = ask(o, shape);
        const c = dialogCapture(rows, COLS);
        assert.equal(c.state, 'ready', name);
        assert.equal(c.top, stripAt(rows) - 1, `${name} ${JSON.stringify(shape)}`);
        assert.equal(isRule(rows, c.top), true, `${name}: the row at top is the rule`);
        assert.equal(read(rows).top, c.top, `${name}: the step carries the same row`);
      }
    }
  });

  test('(+) the review step: top is the rule row directly above the strip, with or without the warning and the brackets', () => {
    for (const o of [{}, { warn: true, answered: [0], pairs: [{ q: 'Which project should I open?', a: 'web-shop' }] }, { bracket: true }]) {
      for (const shape of [undefined, { pad: true, trail: 2 }]) {
        const rows = rowsFrom(reviewParts(o), shape);
        const c = dialogCapture(rows, COLS);
        assert.equal(c.at, 'review');
        assert.equal(c.top, stripAt(rows) - 1, JSON.stringify(o));
        assert.equal(isRule(rows, c.top), true);
      }
    }
  });

  test('(+) the plan approval: top is the plain rule row under the closing dashed rule, so the whole plan stays above it', () => {
    for (const o of [{}, { blanks: 0 }, { blanks: 20 }, { prose: ['- one', '- two', '', '- three'] }, { focus: 3, value: 'typed words' }]) {
      for (const shape of [undefined, { pad: true, trail: 4 }, { tree: 1 }]) {
        const rows = rowsFrom(planParts(o), shape);
        const c = dialogCapture(rows, COLS);
        assert.equal(c.at, 'plan', JSON.stringify(o));
        assert.equal(c.top, planPromptAt(rows) - 1, `${JSON.stringify(o)} ${JSON.stringify(shape)}`);
        assert.equal(/^ *─+ *$/.test(text(rows[c.top])), true, 'a plain rule');
        const lastPlanRow = rows.findLastIndex((r, x) => x < c.top && /^ *╌+ *$/.test(text(r)));
        assert.ok(lastPlanRow > 0 && lastPlanRow < c.top, 'the closing dashed rule is above the cut');
        assert.ok(rowAt(rows, (t) => t.includes('Here is Claude')) < c.top, 'the intro is above the cut');
        assert.ok(rowAt(rows, (t) => t.includes('Ready to code?')) < c.top, 'the title is above the cut');
      }
    }
  });

  test('(+) top is an integer from 1 to the last row on every ready fixture (a crop of 0 would draw nothing)', () => {
    for (const rows of [ask(), ask({ tabs: ['Project'] }), rowsFrom(reviewParts()), rowsFrom(planParts())]) {
      const c = dialogCapture(rows, COLS);
      assert.ok(Number.isInteger(c.top) && c.top >= 1 && c.top < rows.length, `${c.at}: ${c.top}`);
    }
  });

  test('(+) top is the second key group of the ready object: after bypass, before the dialog fields', () => {
    assert.deepEqual(Object.keys(dialogCapture(ask(), COLS)).slice(0, 6), ['state', 'kind', 'at', 'sig', 'bypass', 'top']);
    assert.deepEqual(Object.keys(dialogCapture(rowsFrom(reviewParts()), COLS)).slice(0, 6), ['state', 'kind', 'at', 'sig', 'bypass', 'top']);
    assert.deepEqual(Object.keys(dialogCapture(rowsFrom(planParts()), COLS)).slice(0, 6), ['state', 'kind', 'at', 'sig', 'bypass', 'top']);
  });

  test('(−) an unreadable dialog and no dialog carry no top', () => {
    for (const rows of [ask({ mark: 'none' }), rowsFrom({ ...planParts(), d1: [] }), nudgeScreen().rows, ask({ tabs: Array(9).fill('T') })]) {
      const c = dialogCapture(rows, COLS);
      assert.equal(c.state, 'unreadable');
      assert.equal('top' in c, false, c.reason);
      assert.equal('top' in read(rows), false, 'the reader returns no step either');
    }
    assert.equal(dialogCapture(boxRows({ cols: COLS }).rows, COLS), null);
  });

  test('(−) sig and identity do not change: top is in neither, so rows above the dialog never move them', () => {
    assert.equal(sigOf(read(ask())), PIN.question);
    assert.equal(sigOf(read(rowsFrom(reviewParts()))), PIN.review);
    assert.equal(sigOf(read(rowsFrom(planParts()))), PIN.plan);
    const low = ask({ above: ['⏺ I have a question first.', '', '⏺ more', '', '⏺ still more', ''] });
    assert.notEqual(dialogCapture(low, COLS).top, dialogCapture(ask(), COLS).top, 'the cut moved');
    assert.equal(dialogCapture(low, COLS).sig, dialogCapture(ask(), COLS).sig, 'the sig did not');
    assert.equal(identityOf(read(low)), identityOf(read(ask())), 'the identity is the same string');
    for (const rows of [ask(), rowsFrom(reviewParts()), rowsFrom(planParts())]) assert.equal(identityOf(read(rows)).includes('"top"'), false);
  });

  test('(−) a bypass dialog still says so, and top does not stand in for the guard', () => {
    const c = dialogCapture(ask({ question: 'Allow bypass?' }), COLS);
    assert.equal(c.bypass, true);
    assert.ok(Number.isInteger(c.top), 'the page, not the server, decides to withhold a crop from a bypass dialog');
  });
});

// ---- 0.5.4, QP (O1): the question footer of Claude Code 2.1.328 (notes and tab hints) and the rows Claude wraps it over ------------------------------
describe('the question footer of Claude Code 2.1.328 and its wrapped rows (0.5.4, QP, O1)', () => {
  const pv = (o, shape) => rowsFrom(previewParts(o), shape);
  const cases = { 'one footer row at 119 columns': PV_WIDE, 'two footer rows at 80 columns': PV_80, 'two footer rows at 52 columns': PV_52 };
  const strip119 = (rows) => stripOf(rows, 119);
  const swOnly = `Enter to select ${MID} ${UPDN} to navigate ${MID} Tab to switch questions ${MID} Esc to cancel`;
  const notesWithTabNav = `Enter to select ${MID} Tab/Arrow keys to navigate ${MID} n to add notes ${MID} Esc to cancel`;
  const insertWithNotes = `-- INSERT -- ${MID} Enter to select ${MID} ${UPDN} to navigate ${MID} n to add notes ${MID} Tab to switch questions`;

  test('(+) a preview step is a dialog on screen at 119, 80 and 52 columns: its strip reads, and no permission prompt parses', () => {
    for (const [name, o] of Object.entries(cases)) {
      const rows = pv(o);
      assert.equal(dialogOnScreen(rows), true, name);
      assert.equal(promptFromRows(rows), null, name);
      assert.equal(dialogCapture(rows, o.cols)?.kind, 'ask', name);
      const T = stripOf(rows, o.cols);
      assert.deepEqual({ at: T.at, n: T.n, headers: T.headers, answered: T.answered }, { at: 1, n: 3, headers: ['Fruit', 'Shape', 'Size'], answered: [false, false, false] }, name);
    }
  });

  test('(+) the strip follows the current tab and the answered marks on a preview step, and a one-row footer needs no blank row of its own', () => {
    const T = stripOf(pv({ ...PV_80, current: 2, answered: [0, 1] }), 80);
    assert.deepEqual([T.at, T.answered], [2, [true, true, false]]);
    assert.deepEqual(stripOf(pv({ ...PV_WIDE, current: 0, tabs: ['Fruit', 'Shape'] }), 119).headers, ['Fruit', 'Shape']);
  });

  test('(+) the footer of an open notes field wraps at 80 columns: the tail row alone reads like a plan footer, but the dialog is an ask', () => {
    for (const named of [true, false]) {
      const rows = pv({ ...PV_80, editing: true, named });
      assert.equal(read(rows, 80).kind, 'ask', `named ${named}`);
      assert.equal(dialogOnScreen(rows), true);
      assert.equal(stripOf(rows, 80).at, 1);
    }
    assert.match(text(pv({ ...PV_80, editing: true, named: false }).at(-1)), /^ctrl\+g to edit in Vim /, 'the fixture\'s last row is the tail row');
  });

  test('(+) a subagent list, or the labelled rule row that ends the dialog of a named session, hangs under the wrapped footer and is cut', () => {
    for (const [name, o] of Object.entries(cases)) {
      assert.equal(dialogOnScreen(pv({ ...o, named: true })), true, `${name}: the labelled rule row`);
      assert.equal(dialogOnScreen(pv({ ...o, named: false }, { tree: 2 })), true, `${name}: a subagent list`);
      assert.equal(stripOf(pv({ ...o, named: false }, { tree: 2 }), o.cols)?.at, 1, name);
    }
  });

  test('(+) a plain step\'s footer that Claude really wrapped (the first row is full) is a proven wrap: it reads, and nothing else changes', () => {
    const wrapped = askParts({ cols: 70, footer: ['Enter to select \u00b7 Tab/Arrow keys to navigate \u00b7 ctrl+g to edit in Vim', '\u00b7 Esc to cancel'], focus: 4 });
    const S = read(rowsFrom(wrapped), 70);
    assert.equal(S.unreadable, undefined, 'this footer was `wide` before 0.5.4');
    assert.equal(S.focus, 4);
    assert.equal(stripOf(rowsFrom(wrapped), 70).at, 0);
  });

  test('(\u2212) a gap row inside the footer, an indented row of it, or a footer right under the Chat row is no dialog end: no strip, no read, no dialog on screen', () => {
    const [a, b] = wrapAt(pvFooter(), 80);
    const gap = pv({ ...PV_80, footer: [a, '', b] });
    const indented = pv({ ...PV_80, footer: [a, `  ${b}`] });
    const indentedFirst = pv({ ...PV_80, footer: [` ${a}`, b] });
    const touching = rowsFrom({ ...previewParts(PV_80), gap5: [] });
    for (const [name, rows] of Object.entries({ gap, indented, indentedFirst, touching })) {
      assert.equal(stripOf(rows, 80), null, name);
      assert.equal(dialogCapture(rows, 80), null, name);
      assert.equal(dialogOnScreen(rows), false, name);
    }
  });

  test('(\u2212) four footer rows are more than Claude wraps a footer over: not a dialog end', () => {
    const four = ['Enter to select \u00b7', `${UPDN} to navigate \u00b7`, 'n to add notes \u00b7 Tab to switch', 'questions \u00b7 Esc to cancel'];
    assert.equal(dialogOnScreen(pv({ ...PV_80, footer: four })), false);
  });

  test('(\u2212) a 2-row footer that would have fitted on one row was not wrapped by Claude: layout on a plain step, no strip on either', () => {
    const fits = askParts({ footer: ['Enter to select \u00b7 Tab/Arrow keys to navigate', '\u00b7 Esc to cancel'] });
    assert.equal(reason(rowsFrom(fits)), 'layout', 'it was `wide` before 0.5.4');
    assert.equal(stripOf(rowsFrom(fits), COLS), null);
    const pvFits = pv({ ...PV_WIDE, footer: [`Enter to select ${MID} ${UPDN} to navigate ${MID} n to add notes`, `${MID} Tab to switch questions ${MID} Esc to cancel`] });
    assert.equal(dialogOnScreen(pvFits), true, 'still a dialog on screen');
    assert.equal(strip119(pvFits), null);
    const three = askParts({ cols: 40, tabs: ['Project'], footer: ['-- INSERT -- \u00b7 Enter to select \u00b7', '\u2191/\u2193 to navigate \u00b7 ctrl+g to', 'edit in Vim'], focus: 4 });
    assert.equal(reason(rowsFrom(three), 40), 'layout', 'three rows split where one would hold more: not a wrap');
    assert.equal(dialogOnScreen(rowsFrom(three)), true);
  });

  test('(\u2212) the wrap proof is the row plus a space plus the next row\'s first word against the pane width: one cell short of proof is layout, at proof it reads', () => {
    const row1 = 'Enter to select \u00b7 Tab/Arrow keys to navigate \u00b7 ctrl+g to edit in Vim';
    const w1 = width(row1);
    const at = (cols) => reason(rowsFrom(askParts({ cols, footer: [row1, '\u00b7 Esc to cancel'], focus: 4 }), { cols }), cols);
    assert.equal(at(w1 + 1 + 1 + 1), 'layout', 'the first word would have fitted');
    assert.equal(at(w1 + 1 + 1), undefined, 'row + space + word = cols - 1 + 1: the word did not fit');
    assert.equal(at(w1 + 1), undefined);
  });

  test('(\u2212) a footer that disagrees with itself is no strip and not read: n to add notes with the plain-step navigation, Tab to switch questions with no notes, notes under INSERT', () => {
    const one = (text) => pv({ ...PV_WIDE, footer: [text] });
    assert.notEqual(strip119(one(pvFooter())), null, 'control: the consistent footer');
    for (const [name, f] of Object.entries({ notesWithTabNav, swOnly, insertWithNotes })) {
      assert.equal(strip119(one(f)), null, name);
      assert.equal(dialogOnScreen(one(f)), true, `${name}: still a dialog on screen`);
    }
    // a plain step with the hint of a preview step is not read either: the footer's hints are one set
    assert.equal(reason(rowsFrom(askParts({ footer: swOnly }))), 'layout', 'Tab to switch questions without n to add notes');
    assert.equal(reason(rowsFrom(askParts({ footer: notesWithTabNav }))), 'layout', 'n to add notes with the navigation of a plain step');
  });

  test('(+) a row of a wrapped footer as wide as the pane (Claude fills the row up to the pane width) is no `wide`', () => {
    const plain = 'Enter to select \u00b7 Tab/Arrow keys to navigate \u00b7 ctrl+g to edit in Vim \u00b7 Esc to cancel';
    const hits = [];
    for (let cols = 40; cols <= 110; cols += 1) {
      const rows = wrapAt(plain, cols);
      if (rows.length > 1 && rows.length <= 3 && width(rows[0]) === cols) hits.push([cols, rows]);
    }
    assert.ok(hits.length > 0, 'the fixture finds a pane width that the first footer row fills');
    for (const [cols, footer] of hits) {
      const S = read(rowsFrom(askParts({ cols, footer, focus: 4 })), cols);
      assert.equal(S.unreadable, undefined, `cols ${cols}: ${footer[0]}`);
    }
  });

  test('(\u2212) a footer row as wide as the pane is no longer `wide` only when it is a row of a wrapped footer; a one-row footer that fills the pane still is', () => {
    const one = 'Enter to select \u00b7 \u2191/\u2193 to navigate \u00b7 ctrl+g to edit in Vim';
    const cols = width(one);
    const full = askParts({ cols, tabs: ['Project'], footer: [one], focus: 4 });
    assert.equal(width(full.footer[0][0].t), cols, 'the fixture fills the pane');
    assert.equal(reason(rowsFrom(full), cols), 'wide');
  });
});

// ---- 0.5.4, QP: the reader of a question step with a preview, its capture fields and its `view` -------------------------------------------------------
describe('the question step with a preview: reader, capture fields, sig and view (0.5.4, QP)', () => {
  const rowsOf = (o = {}) => rowsFrom(previewParts(o));
  const readPv = (o = {}) => read(rowsOf(o), o.cols ?? 119);
  const edited = (o, pick, change) => rowsOf(o).map((r) => (pick(text(r)) ? lineOf(change(text(r))) : r));
  const shown = (S) => ({ at: S.at, i: S.i, question: S.question, options: S.options.map((x) => x.label), focus: S.focus, preview: S.preview, notes: S.notes });
  const BOX = ['( oval )', '', '  long and round'];

  test('(+) full: the focused option, the box rows as drawn (trailing spaces cut, leading spaces kept), no hint of a note, at 119 columns', () => {
    const S = readPv();
    assert.equal(S.unreadable, undefined);
    assert.deepEqual(shown(S), {
      at: 'question', i: 1, question: 'Pick a shape', options: ['Oval', 'Box', 'Star'], focus: 1,
      preview: { rows: BOX, hidden: 0, fallback: false }, notes: { text: null, editing: false },
    });
    assert.deepEqual([S.single, S.multi, S.textRow, S.chat, S.button, S.insert, S.bypass], [false, false, null, null, null, false, false]);
    assert.equal(S.options.every((o) => o.description === null && o.ticked === false), true);
  });

  test('(+) the same step at 80 and at 52 columns (a wrapped footer, a 2-row divider, a wrapped Notes row, a narrow box)', () => {
    const at80 = readPv(PV_80);
    assert.deepEqual([at80.unreadable, at80.preview.hidden, at80.notes.text], [undefined, 4, null]);
    const at52 = readPv(PV_52);
    assert.equal(at52.unreadable, undefined);
    assert.deepEqual(at52.preview, { rows: ['+-------------', '---+', '|'], hidden: 10, fallback: false });
    assert.equal(at52.notes.text, null, 'the wrapped hint reads as the hint');
  });

  test('(+) hidden: a 1-row divider, a 2-row divider and "1 line hidden"', () => {
    assert.equal(readPv({ hidden: 12 }).preview.hidden, 12);
    assert.equal(readPv({ hidden: 12, divider: 2, cols: 52, X: 29, W: 18, rows: ['( oval )', '', ' long'], noteRows: ['Notes: press n to add', 'notes'] }).preview.hidden, 12);
    assert.equal(readPv({ hidden: 1 }).preview.hidden, 1);
    assert.equal(readPv({ hidden: 99999 }).preview.hidden, 99999);
  });

  // QP round 1 (review N3): a one-row divider has the box's width, as every inner row and the borders already do
  const dividerAt = (rows) => text(rows.find((r) => text(r).includes('\u2702'))).slice(34); // the divider row from the box's column X on

  test('(+) N3: the one-row divider the fixture draws is exactly as wide as the box, and it reads with the same hidden count', () => {
    for (const [name, o] of [['119 columns', { hidden: 3 }], ['80 columns', PV_80], ['1 line', { hidden: 1 }], ['5 digits', { hidden: 99999 }]]) {
      assert.equal(width(dividerAt(rowsOf(o))), o.W ?? 44, `${name}: the fixture's divider is W wide`);
      const S = readPv(o);
      assert.equal(S.unreadable, undefined, name);
      assert.equal(S.preview.hidden, o.hidden, name);
    }
  });

  test('(\u2212) N3: a one-row divider one cell narrower or one cell wider than the box is layout, as are the other divider faults', () => {
    const trail = /\u2500+\u2524$/;
    for (const [name, o] of [['119 columns', { hidden: 3 }], ['80 columns', PV_80]]) {
      const narrower = edited(o, (t) => t.includes('\u2702'), (t) => t.replace(trail, (m) => m.slice(1)));
      const wider = edited(o, (t) => t.includes('\u2702'), (t) => t.replace(trail, (m) => `\u2500${m}`));
      assert.equal(width(dividerAt(narrower)), 43, `${name}: the fixture edit is one cell narrower`);
      assert.equal(width(dividerAt(wider)), 45, `${name}: the fixture edit is one cell wider`);
      assert.equal(read(narrower, o.cols ?? 119).unreadable, 'layout', `${name}: one cell narrower`);
      assert.equal(read(wider, o.cols ?? 119).unreadable, 'layout', `${name}: one cell wider`);
    }
  });

  test('(+) fallback: the box holds only the fixed line: fallback true, no rows, no hidden', () => {
    const S = readPv({ fallback: true });
    assert.deepEqual(S.preview, { rows: [], hidden: 0, fallback: true });
    assert.equal(S.unreadable, undefined);
  });

  test('(+) the note: the hint is null, the placeholder with the editing footer is the empty string, typed text is the text, a wrapped note is joined with a space', () => {
    assert.equal(readPv().notes.text, null);
    assert.deepEqual(readPv({ note: '', editing: true }).notes, { text: '', editing: true });
    assert.deepEqual(readPv({ note: 'make it round', editing: true }).notes, { text: 'make it round', editing: true });
    assert.deepEqual(readPv({ note: 'make it round' }).notes, { text: 'make it round', editing: false }, 'a saved note, the field closed');
    const wrapped = readPv({ noteRows: ['Notes: make it very round and', 'smooth'] });
    assert.equal(wrapped.notes.text, 'make it very round and smooth');
  });

  test('(+) Chat focus: the pointer on Chat wins, and the option keeps its own pointer (the live capture); the box shows the last option', () => {
    const S = readPv({ chat: true, focus: 3, rows: ['* star *'] });
    assert.equal(S.focus, 'chat');
    assert.deepEqual(S.preview.rows, ['* star *']);
    assert.equal(readPv({ chat: true, focus: 1 }).focus, 'chat', 'whichever option held the pointer');
  });

  test('(+) 2 options and 7 options; a tick on an answered option', () => {
    assert.deepEqual(readPv({ labels: ['One', 'Two'] }).options.map((o) => o.label), ['One', 'Two']);
    const seven = readPv({ labels: ['A1', 'B2', 'C3', 'D4', 'E5', 'F6', 'G7'], focus: 7 });
    assert.deepEqual([seven.unreadable, seven.options.length, seven.focus], [undefined, 7, 7]);
    const ticked = readPv({ ticks: [2] });
    assert.deepEqual(ticked.options.map((o) => o.ticked), [false, true, false]);
  });

  test('(+) a 120-row pane: a long preview (100 lines) and the span up to the footer still read', () => {
    const rows = Array.from({ length: 100 }, (_, i) => `line ${i + 1}`);
    const S = readPv({ rows });
    assert.equal(S.unreadable, undefined);
    assert.equal(S.preview.rows.length, 100);
  });

  test('(\u2212) layout: a divider not directly above the bottom border, a box row with no right border, a box that does not open on option 1\'s row, a hint that disagrees with the footer', () => {
    const swap = (rows) => { const d = rows.findIndex((r) => text(r).includes('\u2702')); [rows[d], rows[d + 1]] = [rows[d + 1], rows[d]]; return rows; };
    assert.equal(read(swap(rowsOf({ hidden: 3 })), 119).unreadable, 'layout', 'divider moved off the border');
    const noRight = edited({}, (t) => t.includes('long and round'), (t) => t.replace(/\u2502\s*$/, ' '));
    assert.equal(read(noRight, 119).unreadable, 'layout', 'a box row without its right border');
    const noTop = edited({}, (t) => t.includes('\u250c'), (t) => t.replace(/\u250c\u2500+\u2510/, ''));
    assert.equal(read(noTop, 119).unreadable, 'layout', 'no box on option 1\'s row');
    assert.equal(readPv({ note: '', editing: false }).unreadable, 'layout', 'the placeholder while the field is closed');
    assert.equal(readPv({ editing: true }).unreadable, 'layout', 'the hint while the field is open');
  });

  test('(\u2212) layout: two pointers among the options, a checkbox, a description row, 8 options, an option row below a box-only row', () => {
    const two = edited({}, (t) => /^ {2}2\. Box/.test(t), (t) => t.replace(/^ {2}2\./, '\u276f 2.'));
    assert.equal(read(two, 119).unreadable, 'layout');
    const box = edited({}, (t) => /^\u276f 1\. Oval/.test(t), (t) => t.replace(/1\. Oval {4}/, '1. [ ] Oval')); // the box stays at its column
    assert.equal(read(box, 119).unreadable, 'layout');
    const desc = edited({}, (t) => /^ {2}3\. Star/.test(t), (t) => `${t}`).flatMap((r, j, all) => (j === all.findIndex((q) => /^ {2}3\. Star/.test(text(q))) ? [r, lineOf('     Describes the star.')] : [r]));
    assert.equal(read(desc, 119).unreadable, 'layout', 'a description row');
    assert.equal(readPv({ labels: ['A1', 'B2', 'C3', 'D4', 'E5', 'F6', 'G7', 'H8'] }).unreadable, 'layout', 'eight options');
  });

  test('(\u2212) layout: each border is checked on its own (a right border that is another character, a left one, a row wider than the box), and so is each part of the tail', () => {
    const at = (needle, change, o = {}) => read(edited(o, (t) => t.includes(needle), change), o.cols ?? 119).unreadable;
    assert.equal(at('long and round', (t) => t.replace(/\u2502$/, '|')), 'layout', 'a right border that is another character, at the box width');
    assert.equal(at('long and round', (t) => `${t.slice(0, 34)}|${t.slice(35)}`), 'layout', 'a left border that is another character');
    assert.equal(at('long and round', (t) => t.replace(/\u2502$/, 'ab\u2502')), 'layout', 'both borders and the padding cells are right, but the row is wider than the box (text would be lost)');
    assert.equal(at('Notes:', (t) => t.replace(/^ {34}/, ' '.repeat(32))), 'layout', 'the Notes row is not at the box column');
    assert.equal(at('notes', (t) => t.replace(/^ {36}notes/, ' '.repeat(34) + 'notes'), PV_52), 'layout', 'a wrapped Notes row that is not at X + 7');
    assert.equal(at('long and round', (t) => `   x ${t.slice(5)}`), 'layout', 'something beside the box that is no option');
    assert.equal(at('2. Box', (t) => t.replace('2. Box', '3. Box')), 'numbers', 'option numbers with a gap');
    const rows = rowsOf();
    const rule = rows.findLastIndex((r) => /^\u2500{20,}$/.test(text(r)));
    assert.equal(read(rows.map((r, j) => (j === rule ? lineOf('-'.repeat(119)) : r)), 119).unreadable, 'layout', 'a row that is no rule above Chat');
    assert.equal(read(rowsFrom({ ...previewParts(), gap5: ['stray row'] }), 119).unreadable, 'layout', 'a row between Chat and the footer');
  });

  test('(\u2212) layout: a preview row over 200 characters, more than 120 rows, a note over 300 characters, a gap or another row in the tail', () => {
    assert.equal(readPv({ cols: 300, X: 34, W: 250, rows: ['x'.repeat(201)] }).unreadable, 'layout');
    assert.equal(readPv({ rows: Array.from({ length: 121 }, (_, i) => `l${i}`) }).unreadable, 'layout');
    assert.equal(readPv({ noteRows: ['Notes: ' + 'a'.repeat(60), ...['b', 'c', 'd', 'e', 'f'].map((c) => c.repeat(60))], editing: true }).unreadable, 'layout', 'a note of 301 characters or more');
    const noGap = rowsFrom({ ...previewParts(), gap4: [] });
    assert.equal(read(noGap, 119).unreadable, 'layout', 'no blank row between Notes and the rule');
    const extra = rowsFrom({ ...previewParts(), gap5: ['', ''] });
    assert.equal(read(extra, 119).unreadable, 'layout', 'two blank rows before the footer');
  });

  test('(+) the box may reach the pane\'s right edge, and so may a wrapped Notes row with another row below it; a last Notes row that reaches it is `wide`', () => {
    assert.equal(readPv({ cols: 80, X: 34, W: 46, rows: ['( oval )'] }).unreadable, undefined, 'box rows are as wide as the pane');
    const wrapped = ['Notes: ' + 'a'.repeat(39), 'tail']; // 34 + 7 + 39 = 80 cells
    assert.equal(readPv({ cols: 80, X: 34, W: 40, noteRows: wrapped }).unreadable, undefined, 'the first row is 80 cells wide, the next row continues it');
    assert.equal(readPv({ cols: 80, X: 34, W: 40, noteRows: [wrapped[0]] }).unreadable, 'wide', 'alone, it may have been cut at the pane\'s edge');
  });

  test('(\u2212) a box wider than the pane is layout', () => {
    assert.equal(readPv({ cols: 60, X: 34, W: 44 }).unreadable, 'layout');
  });

  test('(+) bypass in the preview rows or in the note is read as bypass (the route refuses with terminal-only)', () => {
    assert.equal(readPv({ rows: ['bypass permissions'] }).bypass, true);
    assert.equal(readPv({ note: 'no bypass please', editing: true }).bypass, true);
    assert.equal(readPv().bypass, false);
  });

  test('(+) sig: the same on every focus, preview, hidden and note state of one step, and different from the plain step of the same text; a different option list changes it', () => {
    const base = sigOf(readPv());
    for (const o of [{ focus: 2, rows: ['[ box ]'] }, { hidden: 5 }, { fallback: true }, { note: 'hi', editing: true }, { chat: true, focus: 3 }]) assert.equal(sigOf(readPv(o)), base, JSON.stringify(o));
    const S = readPv();
    const plain = { ...S };
    delete plain.preview;
    assert.notEqual(identityOf(S), identityOf(plain), 'a preview step is not a plain step');
    assert.notEqual(sigOf(readPv({ labels: ['Oval', 'Box'] })), base);
  });

  test('(+) view: 16 hex that changes with the rows, hidden, fallback, focus and the note, and not with colours', () => {
    const view = (o) => dialogCapture(rowsOf(o), o.cols ?? 119).preview.view;
    const base = view({});
    assert.match(base, /^[0-9a-f]{16}$/);
    for (const o of [{ rows: ['( oval )', '', '  long and roun'] }, { hidden: 2 }, { fallback: true }, { focus: 2 }, { chat: true, focus: 1 }, { note: 'x', editing: true }, { note: 'x' }]) assert.notEqual(view(o), base, JSON.stringify(o));
    assert.notEqual(view({ labels: ['Oval', 'Box'] }), base, 'another option list is another step: the sig is in the view');
    assert.equal(view({}), base, 'the same screen, the same view');
    const recoloured = rowsOf().map((r) => r.map((sp) => ({ ...sp, s: { ...sp.s, fg: 196, b: true } }))); // the current tab's background and reverse video stay: the strip needs them
    assert.equal(dialogCapture(recoloured, 119).preview.view, base, 'colours are not in the view');
  });

  test('(+) the capture of a preview step: focus, preview with its view, notes; a plain step has none of the three', () => {
    const c = dialogCapture(rowsOf(), 119);
    assert.equal(c.state, 'ready');
    assert.deepEqual([c.at, c.current, c.final, c.multi, c.other, c.typed], ['question', 1, false, false, false, null]);
    assert.deepEqual([c.focus, c.notes, c.preview.rows, c.preview.hidden, c.preview.fallback], [1, { text: null, editing: false }, BOX, 0, false]);
    assert.deepEqual(c.options.map((o) => [o.n, o.label, o.description, o.checked]), [[1, 'Oval', null, false], [2, 'Box', null, false], [3, 'Star', null, false]]);
    const plain = dialogCapture(ask(), COLS);
    for (const k of ['focus', 'preview', 'notes']) assert.equal(k in plain, false, k);
    assert.equal(dialogCapture(readPv({ chat: true, focus: 2 }) && rowsOf({ chat: true, focus: 2 }), 119).focus, 'chat');
  });

  test('(\u2212) a step with a preview and one tab only, or a strip without Submit, is unreadable layout (not captured: the form needs several tabs)', () => {
    assert.equal(readPv({ tabs: ['Shape'], current: 0 }).unreadable, 'layout');
  });

  test('(+) stripOf on a preview step: notes true, editing from the footer, and `input` stays false even with the editor hint; a plain step keeps its fields', () => {
    const T = stripOf(rowsOf(), 119);
    assert.deepEqual([T.input, T.notes, T.editing], [false, true, false]);
    const E = stripOf(rowsOf({ note: '', editing: true }), 119);
    assert.deepEqual([E.input, E.notes, E.editing], [false, true, true]);
    const plain = stripOf(ask({ tabs: ['Project', 'Tools', 'Scope'] }), COLS);
    assert.equal('notes' in plain, false);
    assert.equal('editing' in plain, false);
  });

  test('(+) notesOpen: true only on a step with a preview whose footer has the editor hint, readable or not; false on a closed field, a plain step with its editor hint, no dialog', () => {
    assert.equal(notesOpen(rowsOf({ note: '', editing: true })), true);
    assert.equal(notesOpen(rowsOf({ note: '', editing: true, cols: 80 })), true, 'a wrapped footer');
    assert.equal(notesOpen(rowsOf({ note: '', editing: true, labels: ['Oval\u2026', 'Box'] })), true, 'a step nika cannot read whole');
    assert.equal(notesOpen(rowsOf()), false);
    assert.equal(notesOpen(ask({ tabs: ['Project', 'Tools', 'Scope'], focus: 4 })), false, 'a plain step\'s text row has the editor hint too');
    assert.equal(notesOpen([lineOf('hello')]), false);
    assert.equal(notesOpen(null), false);
  });

  test('(\u2212) the reader never throws on a broken preview step', () => {
    const rows = rowsOf();
    for (let cut = 1; cut < rows.length; cut += 1) {
      assert.doesNotThrow(() => { readDialogScreen(rows.slice(0, cut), 119); dialogCapture(rows.slice(0, cut), 119); stripOf(rows.slice(0, cut), 119); }, `first ${cut} rows`);
    }
  });
});

// ---- 0.5.4, QPF F2: `noteRoom`, whether Claude's open notes field would fit the pane (the closed Notes column plus 32 cells, the width of `Notes: Add notes on this design...`, stays under the width) ----
describe('the question step with a preview: noteRoom (0.5.4, QPF, F2)', () => {
  const readPv = (o = {}) => read(rowsFrom(previewParts(o)), o.cols ?? 119);
  const NARROW = { X: 34, W: 30 }; // a box that fits the narrowest panes below
  const capture = (o) => dialogCapture(rowsFrom(previewParts(o)), o.cols ?? 119);

  test('(+) true when the open field would end at the last column or before: X + 32 === cols - 1 (X 34, 67 columns), and at 80, 106 and 119 columns', () => {
    assert.equal(readPv({ cols: 67, ...NARROW }).noteRoom, true);
    for (const o of [PV_80, { cols: 106 }, PV_WIDE]) assert.equal(readPv(o).noteRoom, true, `${o.cols} columns`);
  });

  test('(\u2212) false when it would reach the width: X + 32 === cols (X 34, 66 columns), and at the 52-column shape (X 29)', () => {
    const edge = readPv({ cols: 66, ...NARROW });
    assert.equal(edge.unreadable, undefined, 'the closed step itself reads');
    assert.equal(edge.noteRoom, false);
    const narrow = readPv(PV_52);
    assert.equal(narrow.unreadable, undefined);
    assert.equal(narrow.noteRoom, false);
    const sixty = readPv({ cols: 62, X: 34, W: 26 });
    assert.deepEqual([sixty.unreadable, sixty.noteRoom], [undefined, false]);
  });

  test('(+) it is the reader\'s own bound: the open, empty field at the width is `wide`; one cell less is read (X 34: 67 columns reads, 66 does not)', () => {
    const open = (cols) => read(rowsFrom(previewParts({ cols, ...NARROW, note: '', editing: true })), cols);
    assert.equal(open(67).unreadable, undefined, '66 cells end at the last column but one: Claude drew the whole placeholder, so it reads');
    assert.equal(open(67).notes.text, '');
    assert.equal(open(66).unreadable, 'wide', 'the row reaches the width: it may have been cut');
  });

  test('(\u2212) the capture of a preview step has no noteRoom key; the sig and the view do not depend on it (two screens that differ only in the width, one with room and one without)', () => {
    const wide = readPv({ cols: 119 });
    const tight = readPv({ cols: 66, ...NARROW });
    assert.deepEqual([wide.noteRoom, tight.noteRoom], [true, false]);
    assert.equal(sigOf(wide), sigOf(tight));
    assert.equal(viewOf(wide), viewOf(tight));
    assert.equal(JSON.stringify(identityOf(wide)), JSON.stringify(identityOf(tight)));
    for (const o of [{ cols: 119 }, { cols: 66, ...NARROW }]) {
      assert.equal(JSON.stringify(capture(o)).includes('noteRoom'), false);
      assert.deepEqual(Object.keys(readPv(o).notes), ['text', 'editing'], 'it is not part of `notes`');
    }
  });

  test('(\u2212) a step without a preview has no noteRoom, and an unreadable preview step has no step to carry it', () => {
    assert.equal('noteRoom' in read(ask()), false);
    assert.equal(readPv({ cols: 119, W: 200 }).unreadable !== undefined, true);
  });
});

describe('source hygiene', () => {
  test('(−) src/dialog.js is pure ASCII, pure (no I/O imports) and holds no home path', () => {
    const src = fs.readFileSync(new URL('../src/dialog.js', import.meta.url), 'utf8');
    assert.equal(/[^\x00-\x7f]/.test(src), false, 'every symbol is an escape');
    const imports = [...src.matchAll(/^import .* from '([^']+)';$/gm)].map((m) => m[1]);
    assert.deepEqual(imports, ['node:crypto', './text.js', './draft.js', './mode.js']);
    assert.equal(/\b(?:fs|child_process|net|http)\b/.test(src.replace(/^\/\/.*$/gm, '')), false);
  });

  test('(−) src/mode.js stays ASCII after the dialog additions', () => {
    assert.equal(/[^\x00-\x7f]/.test(fs.readFileSync(new URL('../src/mode.js', import.meta.url), 'utf8')), false);
  });
});

// ---- 0.5.1 D: stripOf (where Claude's dialog stands in its strip) and the capture's `checked` and `typed` ------------------------------------------

describe('stripOf (0.5.1, D)', () => {
  const T3 = ['Project', 'Tools', 'Scope'];
  const strip3 = (o = {}, shape) => stripOf(ask({ tabs: T3, ...o }, shape), COLS);
  const NONE = { input: false, insert: false, bypass: false };

  test('(+) tab 0, 1 and 2 of a 3-tab form: where it stands, the headers, the answered marks, and nothing else', () => {
    for (const at of [0, 1, 2]) {
      const T = strip3({ current: at, answered: at === 0 ? [] : [0] });
      assert.deepEqual(T, { at, n: 3, headers: T3, answered: [at !== 0, false, false], ...NONE }, `tab ${at}`);
    }
  });

  test('(+) the review step: at is the number of questions, with the Submit token marked', () => {
    const rows = rowsFrom(reviewParts({ tabs: T3, answered: [0, 1, 2], pairs: T3.map((h) => ({ q: `Question ${h}?`, a: 'yes' })) }));
    assert.deepEqual(stripOf(rows, COLS), { at: 3, n: 3, headers: T3, answered: [true, true, true], ...NONE });
    const bracket = rowsFrom(reviewParts({ tabs: T3, answered: [0, 1, 2], bracket: true, pairs: T3.map((h) => ({ q: `Question ${h}?`, a: 'yes' })) }));
    assert.equal(stripOf(bracket, COLS)?.at, 3, 'the bracketed Submit token');
  });

  test('(+) input is true while the focus is on the text row, Chat or a multi question\'s Next button (the ctrl+g footer); false on an option row', () => {
    assert.equal(strip3({ focus: 1 }).input, false);
    assert.equal(strip3({ focus: 3 }).input, false, 'the last option');
    assert.equal(strip3({ focus: 4 }).input, true, 'the text row (option k + 1)');
    assert.equal(strip3({ focus: 5, ctrl: true }).input, true, 'Chat about this');
    const multi = { tabs: ['Tools', 'Scope'], multi: true, options: CHECKS };
    assert.equal(stripOf(ask({ ...multi, focus: 1 }), COLS).input, false);
    assert.equal(stripOf(ask({ ...multi, focus: 'button' }), COLS).input, true, 'Next');
  });

  test('(+) insert is true with the vim INSERT prefix in the footer, and false without it', () => {
    const T = strip3({ focus: 4, insert: true });
    assert.deepEqual([T.insert, T.input], [true, true]);
    assert.equal(strip3({ focus: 4 }).insert, false);
    assert.equal(strip3({ focus: 1 }).insert, false);
  });

  test('(+) the answered marks come from the strip, one per tab', () => {
    assert.deepEqual(strip3({ current: 2, answered: [0, 1] }).answered, [true, true, false]);
    assert.deepEqual(strip3({ current: 1, answered: [2] }).answered, [false, false, true]);
  });

  test('(+) a step whose options are clipped (the step itself is unreadable) still gives the strip', () => {
    const rows = ask({ tabs: T3, current: 1, options: [{ label: 'acme-api…', desc: 'Open it.' }, OPTS[1], OPTS[2]] });
    assert.equal(reason(rows), 'clipped', 'premise: the step is not readable');
    assert.deepEqual(stripOf(rows, COLS), { at: 1, n: 3, headers: T3, answered: [false, false, false], ...NONE });
  });

  test('(+) padded rows, trailing blank rows and a subagent list under the footer do not matter', () => {
    for (const shape of [{ pad: true }, { trail: 3 }, { tree: 2 }, { pad: true, tree: 3 }, { pad: true, trail: 2 }]) assert.equal(strip3({ current: 1 }, shape)?.at, 1, JSON.stringify(shape));
  });

  test('(+) bypass uses the dialog\'s rule: a mention in the question', () => {
    assert.equal(strip3({ question: 'Allow bypass permissions?' }).bypass, true);
    assert.equal(strip3({}).bypass, false);
  });

  test('(−) null for no dialog, a plan, a permission prompt, the exit and nudge shapes, an empty screen and non-rows', () => {
    const permission = [lineOf('Do you want to proceed?'), lineOf('❯ 1. Yes'), lineOf('  2. No'), lineOf('Esc to cancel')];
    for (const rows of [boxRows({ cols: COLS }).rows, rowsFrom(planParts()), permission, rowsFrom(exitParts()), nudgeScreen().rows, [], null, undefined, 'x']) {
      assert.equal(stripOf(rows, COLS), null);
    }
  });

  test('(−) null for a one-question form: the single-select one has no strip, the multi one has only itself and the Submit token', () => {
    assert.equal(stripOf(ask({ tabs: ['Project'] }), COLS), null);
    assert.equal(stripOf(ask({ tabs: ['Tools'], multi: true, options: CHECKS, button: 'Submit' }), COLS), null);
    assert.equal(stripOf(rowsFrom(reviewParts({ tabs: ['Project'], answered: [0], pairs: [{ q: 'Which project should I open?', a: 'web-shop' }] })), COLS), null);
  });

  test('(−) null for two marked tokens, none marked, a half-marked token, and a review whose Submit token is not the marked one', () => {
    assert.equal(strip3({ current: [0, 1] }), null, 'two marked');
    assert.equal(strip3({ mark: 'none' }), null, 'none marked');
    assert.equal(strip3({ current: [1, 'submit'] }), null, 'a tab and the Submit token');
    const review = (o) => stripOf(rowsFrom(reviewParts({ tabs: T3, answered: [0, 1, 2], pairs: T3.map((h) => ({ q: `Question ${h}?`, a: 'yes' })), ...o })), COLS);
    assert.equal(review({ current: 0 }), null, 'the review with a question tab marked');
    assert.equal(review({ current: [0, 'submit'] }), null, 'both');
    assert.equal(review({ mark: 'none' }), null, 'none');
  });

  test('(−) null for an unknown footer, a wrapped footer, a footer that disagrees with the strip, and a pane too narrow to read', () => {
    assert.equal(strip3({ footer: 'Enter to select' }), null, 'an unknown footer');
    assert.equal(strip3({ footer: ['Enter to select · Tab/Arrow keys to', 'navigate · Esc to cancel'] }), null, 'wrapped over two rows');
    assert.equal(strip3({ nav: '↑/↓' }), null, 'up/down arrows in the footer mean one question');
    assert.equal(stripOf(ask({ tabs: T3 }), 10), null, 'narrower than the reader reads');
    for (const cols of [undefined, null, '120', NaN]) assert.equal(stripOf(ask({ tabs: T3 }), cols), null, String(cols));
  });

  test('(−) null for a header that is empty, too long, or holds a checkbox glyph; nine tabs', () => {
    assert.equal(stripOf(ask({ tabs: ['Project', 'x'.repeat(HEADER_MAX + 1)] }), COLS), null);
    assert.equal(stripOf(ask({ tabs: ['Project', 'To☐ls'] }), COLS), null);
    const names = (n) => Array.from({ length: n }, (_, i) => `T${i}`);
    assert.equal(stripOf(ask({ tabs: names(TABS_MAX + 1), submit: false }), COLS), null, 'nine tabs');
    assert.equal(stripOf(ask({ tabs: names(TABS_MAX), submit: false }), COLS)?.n, TABS_MAX, 'eight tabs');
  });

  test('(−) null when the rule above the strip is off the screen (the strip is its first row)', () => {
    const rows = ask({ tabs: T3 });
    const x = rows.findIndex((r) => r.some((sp) => sp.t.includes(' \u2610 Project ')));
    assert.equal(stripOf(rows.slice(x - 1), COLS)?.at, 0, 'control: the rule row is kept');
    assert.equal(stripOf(rows.slice(x), COLS), null);
  });

  test('(−) null for a plan or a permission prompt that carries a strip-like row: the strip is read from a question dialog only', () => {
    const withStrip = {};
    for (const [k, v] of Object.entries(planParts())) {
      if (k === 'footer') Object.assign(withStrip, { rule3: [[span('\u2500'.repeat(COLS), DIM)]], strip: [strip({ tabs: T3, current: 0 })] });
      withStrip[k] = v;
    }
    const planRows = rowsFrom(withStrip);
    assert.equal(dialogOnScreen(planRows), true, 'premise: the plan is still a dialog');
    assert.equal(stripOf(planRows, COLS), null, 'a plan');
    const permission = [lineOf('Do you want to proceed?'), lineOf('❯ 1. Yes'), lineOf('  2. No'), lineOf('Esc to cancel')];
    assert.notEqual(promptFromRows([...ask({ tabs: T3 }), ...permission]), null, 'premise: the prompt parses under the dialog');
    assert.equal(stripOf([...ask({ tabs: T3 }), ...permission], COLS), null, 'a permission prompt under the dialog');
  });

  test('(−) null for a tab token that is only partly marked, and a review with no Submit token', () => {
    const half = ask({ tabs: T3, current: 0 }).map((r) => (r.some((sp) => sp.t === ' \u2610 Tools ') ? r.flatMap((sp) => (sp.t === ' \u2610 Tools ' ? [span(' \u2610 ', MARK.bg), span('Tools ')] : [sp])) : r));
    assert.equal(half.some((r) => r.some((sp) => sp.t === 'Tools ')), true, 'premise: the token is split');
    assert.equal(stripOf(half, COLS), null);
    const noSubmit = { ...reviewParts({ tabs: T3, answered: [0, 1, 2], pairs: T3.map((h) => ({ q: `Question ${h}?`, a: 'yes' })) }), strip: [strip({ tabs: T3, current: 'submit', answered: [0, 1, 2], submit: false, mark: 'none' })] };
    assert.equal(stripOf(rowsFrom(noSubmit), COLS), null);
  });

  test('(+) bypass: a mention far above the last 15 rows still counts (the strip-to-footer window), and so does one in a list under the footer (the last-15 window)', () => {
    const many = Array.from({ length: 12 }, (_, i) => ({ label: `option-${i + 1}`, desc: `Pick option-${i + 1}.` }));
    const tall = ask({ tabs: T3, question: 'Allow bypass permissions?', options: many });
    assert.equal(bypassWindow(tall), false, 'premise: the last 15 rows do not show it');
    assert.equal(stripOf(tall, COLS).bypass, true, 'the question');
    const tree = rowsFrom(askParts({ tabs: T3 }), { tree: 0 }).concat(subagentRows({ agents: [{ label: 'bypass permissions check' }] }));
    assert.equal(bypassWindow(tree), true, 'premise: the last 15 rows show it');
    assert.equal(stripOf(tree, COLS).bypass, true, 'the list under the footer');
  });

  test('(−) the result holds exactly the seven fields and shares nothing with the screen', () => {
    const T = strip3({});
    assert.deepEqual(Object.keys(T), ['at', 'n', 'headers', 'answered', 'input', 'insert', 'bypass']);
    T.headers.push('x');
    assert.deepEqual(strip3({}).headers, T3);
  });
});

describe('dialogCapture: checked on every option and typed (0.5.1, D)', () => {
  const tickedRow = (rows, from, to) => rows.map((r) => r.map((sp) => ({ ...sp, t: sp.t.replace(from, to) })));

  test('(+) single-select options carry checked, true on the ticked one', () => {
    assert.deepEqual(dialogCapture(ask({ ticks: [2] }), COLS).options.map((o) => o.checked), [false, true, false]);
    assert.deepEqual(dialogCapture(ask({ ticks: [] }), COLS).options.map((o) => o.checked), [false, false, false]);
    assert.deepEqual(Object.keys(dialogCapture(ask(), COLS).options[0]), ['n', 'label', 'description', 'checked']);
  });

  test('(+) multi-select options keep Claude\'s checkbox marks', () => {
    assert.deepEqual(dialogCapture(ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS, checks: [1, 3] }), COLS).options.map((o) => o.checked), [true, false, true]);
  });

  test('(+) typed on a single-select tab: the text, answered when Claude ticked it', () => {
    assert.deepEqual(dialogCapture(ask({ text: 'kiwi ✔' }), COLS).typed, { text: 'kiwi', answered: true });
    assert.deepEqual(dialogCapture(ask({ text: 'kiwi' }), COLS).typed, { text: 'kiwi', answered: false });
    assert.deepEqual(dialogCapture(ask({ text: ['a long typed answer', 'that wraps onto a second row'] }), COLS).typed, { text: 'a long typed answer that wraps onto a second row', answered: false });
  });

  test('(+) typed on a multi tab: answered when its checkbox is ticked', () => {
    const multi = { tabs: ['Tools', 'Project'], multi: true, options: CHECKS, current: 1, button: 'Submit', text: 'kiwi' };
    assert.deepEqual(dialogCapture(ask(multi), COLS).typed, { text: 'kiwi', answered: true });
    assert.deepEqual(dialogCapture(tickedRow(ask(multi), '[\u2714]', '[ ]'), COLS).typed, { text: 'kiwi', answered: false });
  });

  test('(−) typed is null with an empty text row, on a single and a multi tab', () => {
    assert.equal(dialogCapture(ask(), COLS).typed, null);
    assert.equal(dialogCapture(ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS }), COLS).typed, null);
  });

  test('(−) neither checked nor typed is part of the sig: it does not move with ticks or typed text', () => {
    const base = sigOf(read(ask()));
    assert.equal(sigOf(read(ask({ ticks: [2] }))), base);
    assert.equal(sigOf(read(ask({ text: 'kiwi' }))), base);
    assert.equal(sigOf(read(ask({ text: 'kiwi ✔', ticks: [] }))), base);
    assert.equal(dialogCapture(ask({ text: 'kiwi', ticks: [1] }), COLS).sig, base);
  });

  test('(−) a typed text of 500 characters is kept whole; one over it makes the step unreadable (layout), so there is nothing to send', () => {
    assert.equal(dialogCapture(ask({ text: 'x'.repeat(500) }), COLS).typed.text.length, 500);
    assert.deepEqual(dialogCapture(ask({ text: 'x'.repeat(501) }), COLS), { state: 'unreadable', kind: 'ask', reason: 'layout' });
  });

  test('(−) the review and the plan have no typed and no checked', () => {
    assert.equal('typed' in dialogCapture(rowsFrom(reviewParts()), COLS), false);
    assert.equal('typed' in dialogCapture(rowsFrom(planParts()), COLS), false);
    assert.equal(dialogCapture(rowsFrom(planParts()), COLS).options.some((o) => 'checked' in o), false);
  });
});

// ---- 0.5, F13-A v2: Claude's task list (and a lone rule row) under a dialog's or a permission prompt's last row (design F13 v2) ----------
describe('a task list under the dialog or the prompt (F13-A v2)', () => {
  const block = (o = {}) => taskRows({ cols: COLS, ...o });
  const loneRule = (cols = COLS) => taskRows({ cols, doing: 0, open: 0, shownDone: 0, hiddenDone: 0 }).slice(0, 1);
  const PLAN_325 = '   ctrl+g to edit in Vim · ~/.claude/plans/two-line-plan-calm-river.md';
  const PROMPT = ['Bash command', '', '  make a made-up file', '', 'Do you want to proceed?', '❯ 1. Yes', '  2. Yes, and always allow access to <dir> from this project', '  3. No', '', ' Esc to cancel · Tab to amend'].map(lineOf);
  const screens = {
    'question (several tabs)': () => ask(),
    'question (one tab)': () => ask({ tabs: ['Project'] }),
    'question (vim insert)': () => ask({ focus: 4, insert: true }),
    'multi-select question': () => ask({ tabs: ['Tools', 'Project'], multi: true, options: CHECKS, question: 'Which checks should I run?' }),
    'question with the editor hint': () => ask({ focus: 4, ctrl: true }),
    'review': () => rowsFrom(reviewParts()),
    'plan approval': () => rowsFrom(planParts()),
    'plan approval (2.1.325 footer)': () => rowsFrom(planParts({ footer: PLAN_325 })),
  };
  const tails = {
    'named, the rule directly under the footer': () => block(),
    'named, 11 blank rows above the rule': () => block({ blank: 11 }),
    'unnamed': () => block({ named: false }),
    'unnamed, 10 blank rows': () => block({ named: false, blank: 10 }),
    'unnamed, 1 tasks, no in-progress part': () => block({ named: false, doing: 0, open: 0, shownDone: 1, hiddenDone: 0 }),
    'named, all done and an overflow row': () => block({ doing: 0, open: 0, shownDone: 5, hiddenDone: 3 }),
    'overflow with pending and in progress': () => block({ hiddenDoing: 1, hiddenOpen: 2, hiddenDone: 0 }),
    'a lone rule row': () => loneRule(),
    'a lone rule row after blank rows': () => [[], [], [], ...loneRule()],
  };
  const withTail = (rows, tail) => [...rows, ...tails[tail]()];

  test('(+) every dialog with the block or the lone rule under it reads as the same step without it, and has the same sig', () => {
    for (const [name, make] of Object.entries(screens)) {
      const plain = read(make());
      assert.equal(plain.unreadable, undefined, name);
      for (const tail of Object.keys(tails)) {
        const S = read(withTail(make(), tail));
        assert.deepEqual(S, plain, `${name} / ${tail}`);
        assert.equal(sigOf(S), sigOf(plain), `${name} / ${tail}`);
        assert.equal(dialogCapture(withTail(make(), tail), COLS).state, 'ready', `${name} / ${tail}`);
      }
    }
  });

  test('(+) padded rows and trailing blank rows read the same', () => {
    const plain = read(ask());
    const pad = (rows) => rows.map((r) => [...r, span(' '.repeat(Math.max(0, COLS - text(r).length)))]);
    assert.deepEqual(read([...rowsFrom(askParts(), { pad: true }), ...pad(block())]), plain);
    assert.deepEqual(read([...rowsFrom(askParts(), { pad: true }), ...pad(block({ named: false }))]), plain);
    assert.deepEqual(read([...ask(), ...block(), [], []]), plain);
    assert.deepEqual(read([...ask(), ...loneRule(), []]), plain);
  });

  test('(+) the plan footer as 2.1.325 draws it (the editor hint and the plan path, no Esc to cancel) is a dialog end today, and the plan reads', () => {
    assert.equal(isDialogEnd(PLAN_325), true);
    const rows = rowsFrom(planParts({ footer: PLAN_325 }));
    const S = read(rows);
    assert.equal(S.kind, 'plan');
    assert.equal(S.unreadable, undefined);
    assert.equal(dialogOnScreen(rows), true);
    assert.equal(dialogCapture(rows, COLS).state, 'ready');
  });

  test('(+) the dialog is on screen and nothing else is: no prompt, no mode, no draft, no plain input box', () => {
    for (const [name, make] of Object.entries(screens)) {
      for (const tail of ['named, the rule directly under the footer', 'unnamed', 'a lone rule row']) {
        const rows = withTail(make(), tail);
        assert.equal(dialogOnScreen(rows), true, name);
        assert.equal(promptFromRows(rows), null, name);
        assert.equal(modeFromRows(rows), 'unknown', name);
        assert.equal(readDraft({ rows, cursor: { x: 0, y: 5 }, cols: COLS }), null, name);
        assert.equal(parseDraft(rows, null, COLS), null, name);
      }
    }
  });

  test('(+) a permission prompt with the block under it is read as the same prompt: the same options, question and sig, and it is no dialog', () => {
    const plain = promptFromRows(PROMPT);
    assert.deepEqual(plain.options.map((o) => o.n), [1, 2, 3]);
    for (const tail of Object.keys(tails)) {
      const rows = withTail(PROMPT, tail);
      assert.deepEqual(promptFromRows(rows), plain, tail);
      assert.equal(promptSig(rows), promptSig(PROMPT), tail);
      assert.equal(dialogOnScreen(rows), false, tail);
      assert.equal(dialogCapture(rows, COLS), null, tail);
      assert.equal(bypassWindow(rows), false, tail);
    }
  });

  test('(+) a task label that mentions bypass sets bypass on the ready dialog (the guard reads the literal bottom), and only then; on a prompt it flags the bypass window', () => {
    const labels = ['Check the bypass settings'];
    for (const [name, make] of Object.entries(screens)) {
      const rows = [...make(), ...block({ labels })];
      assert.equal(read(rows).bypass, true, name);
      assert.equal(dialogCapture(rows, COLS).bypass, true, name);
      assert.equal(dialogCapture(rows, COLS).state, 'ready', name);
      assert.equal(read([...make(), ...block()]).bypass, false, name);
      assert.equal(read(make()).bypass, false, name);
    }
    assert.equal(bypassWindow([...PROMPT, ...block({ labels })]), true);
    assert.notEqual(promptFromRows([...PROMPT, ...block({ labels })]), null);
  });

  test('(+) the full capture path on synthetic 64-column screens shaped like the spike\'s (named and unnamed, 45 and 60 rows) gives a ready dialog with the sig of the screen without the block', () => {
    const cols = 64;
    for (const tabs of [['Project'], ['Project', 'Tools']]) {
      const dialog = rowsFrom(askParts({ cols, tabs }), { cols });
      for (const [rows, named] of [[45, true], [45, false], [60, true], [60, false]]) {
        const screen = taskScreen(dialog, { rows, named, cols, doing: 1, open: 0, shownDone: 4, hiddenDone: 12 });
        assert.equal(screen.length, rows);
        const got = dialogCapture(parseCapture(ansiOf(screen, cols), cols), cols);
        const want = dialogCapture(parseCapture(ansiOf(dialog, cols), cols), cols);
        assert.equal(got.state, 'ready', `${tabs.join()} / ${rows} / ${named}`);
        assert.match(got.sig, /^[0-9a-f]{16}$/);
        assert.equal(got.sig, want.sig);
        const { top: gotTop, ...gotRest } = got;
        const { top: wantTop, ...wantRest } = want;
        assert.deepEqual(gotRest, wantRest);
        assert.equal(gotTop, wantTop + 12, 'taskScreen puts the dialog 12 rows down: the cut moves with it, and the block below does not change it');
        assert.equal(got.bypass, false);
      }
    }
    const head = taskRows({ cols, doing: 1, open: 0, shownDone: 4, hiddenDone: 12 }).map(text);
    assert.deepEqual(head.slice(1, 3), ['', '  17 tasks (16 done, 1 in progress, 0 open)'], 'the header of the shape: 17 tasks');
    assert.equal(head.at(-1), '   … +12 completed');
    assert.equal(head[0].length, cols, 'a labelled rule, as wide as the pane');
  });

  test('(+) a dialog that is unreadable for another reason stays unreadable, with the same reason, when the block sits under it (the cut only shows it to the exact reader)', () => {
    const wide = { options: [{ label: 'a'.repeat(COLS - 4), desc: 'x' }, { label: 'b', desc: 'y' }] };
    const noStrip = () => { const rows = ask(); rows.splice(rowAt(rows, (t) => t.includes('Project') && t.includes('Tools')), 1); return rows; };
    const survey = () => { const rows = ask(); rows.unshift(lineOf('● How is Claude doing this session? (optional)'), lineOf('  1: Bad    2: Fine    3: Good    0: Dismiss')); return rows; };
    for (const [name, make] of Object.entries({ wide: () => ask(wide), noStrip, survey })) {
      const before = reason(make());
      assert.notEqual(before, undefined, name);
      for (const tail of Object.keys(tails)) {
        assert.equal(reason(withTail(make(), tail)), before, `${name} / ${tail}`);
        assert.deepEqual(dialogCapture(withTail(make(), tail), COLS), dialogCapture(make(), COLS), `${name} / ${tail}`);
      }
    }
  });

  test('(−) a block or a rule row in any shape but the captured ones is cut by nobody: no form, and no dialog on screen (the banner stays)', () => {
    for (const [name, make] of Object.entries(screens)) {
      for (const [bad, rows] of Object.entries(taskMisfits(make()))) {
        const cap = dialogCapture(rows, COLS);
        assert.notEqual(cap?.state, 'ready', `${name}: ${bad}`);
        assert.equal(cap === null, !dialogOnScreen(rows), `${name}: ${bad}`);
        // An old quirk (not touched by F13-A): an ask footer that ends in the editor hint without `· Esc to cancel`, and a plan footer, take the next
        // two rows for a wrapped footer (the [^·]+ and .+ of ASK_FOOTER and PLAN_FOOTER). Such a screen is a dialog on screen that is unreadable
        // ('wide'), never a form; every other footer sees no dialog at all.
        if (!['question (vim insert)', 'plan approval', 'plan approval (2.1.325 footer)'].includes(name)) assert.equal(dialogOnScreen(rows), false, `${name}: ${bad}`);
      }
    }
    for (const [bad, rows] of Object.entries(taskMisfits(PROMPT))) assert.equal(dialogCapture(rows, COLS), null, bad);
  });

  test('(−) the block does not make a prompt or hide one: a screen that ends in the block without a prompt above it is no prompt', () => {
    const noPrompt = [lineOf('transcript line'), lineOf('Esc to cancel · Tab to amend')];
    assert.equal(promptFromRows([...noPrompt, ...block()]), null);
    assert.equal(dialogOnScreen([...noPrompt, ...block()]), false);
    assert.equal(promptFromRows([...PROMPT, ...block({ gap: 2 })]), null, 'a misshapen block under a real prompt cuts nothing, so the prompt reads as it did before: not at all');
  });

  test('(−) malformed input never throws', () => {
    for (const bad of [null, undefined, [], [[]], [[{}]], [[{ t: 5 }]], [null], [[null]], 'x', 5, {}]) {
      assert.doesNotThrow(() => { dialogOnScreen(bad); readDialogScreen(bad, COLS); dialogCapture(bad, COLS); dialogCapture(bad, NaN); }, JSON.stringify(bad));
    }
    const rows = [...ask(), ...block()];
    for (const cols of [undefined, null, NaN, 0, -3, 5, 64]) assert.doesNotThrow(() => dialogCapture(rows, cols), String(cols));
  });
});

// ---- 0.5, F13-B: the question's bar and the rows as wide as the pane (design F13 1.4; spike S-F13 (c): Claude 2.1.325 draws both) ----------
describe('the bar and the pane-wide rows of a long question (F13-B)', () => {
  const C = 64;
  // A made-up text of exactly n characters that ends in a letter.
  const words = (n) => { const t = 'amber river quiet maple stone cedar hazel '.repeat(8).slice(0, n); return t.endsWith(' ') ? `${t.slice(0, -1)}x` : t; };
  const bar = (t) => [span('│', { d: true }), span(' '), span(t, { b: true, fg: 231 })];
  const barred = (texts) => texts.map(bar);
  const plainQ = (texts) => texts.map((t) => [span(t, { b: true, fg: 231 })]);
  const QUESTION = [words(62), words(60), words(31)];
  const OPTS_WRAPPED = [{ label: 'Night start', desc: [words(59), words(53)] }, { label: 'Day start', desc: [words(55)] }];
  const make = (o = {}) => rowsFrom(askParts({ cols: C, tabs: ['Plan'], question: barred(QUESTION), options: OPTS_WRAPPED, ...o }), { cols: C });
  const readC = (rows) => readDialogScreen(rows, C);
  const wideOf = (rows) => Math.max(...rows.map((r) => text(r).length));

  test('(+) the fixture has what the spike saw: a bar on every question row, a question row and a description row as wide as the pane', () => {
    const rows = make();
    assert.equal(rowAt(rows, (t) => t.length === C && t.startsWith('│ ')) >= 0, true);
    assert.equal(rowAt(rows, (t) => t.length === C && t.startsWith('     ')) >= 0, true);
    assert.equal(wideOf(rows), C);
  });

  test('(+) a bar on every question row is left out: the question reads as the same text without the bars, with the same sig', () => {
    const S = readC(make());
    assert.equal(S.unreadable, undefined);
    assert.equal(S.question, QUESTION.join(' '));
    const without = readC(make({ question: plainQ([words(40), words(31)]) }));
    const withBars = readC(make({ question: barred([words(40), words(31)]) }));
    assert.equal(sigOf(withBars), sigOf(without));
    assert.deepEqual(withBars, without);
  });

  test('(+) one barred row, as wide as the pane or not (a 90-character question at 120 columns), reads', () => {
    const one = rowsFrom(askParts({ tabs: ['Plan'], question: barred([words(89)]) }));
    assert.equal(read(one).question, words(89));
    const wideOne = rowsFrom(askParts({ cols: 91, tabs: ['Plan'], question: barred([words(89)]) }), { cols: 91 });
    assert.equal(readDialogScreen(wideOne, 91).unreadable, 'wide', 'a single row as wide as the pane has nothing below it');
  });

  test('(+) a question row as wide as the pane is read when the next row continues the question; so is a description row with another description row below it', () => {
    const S = readC(make());
    assert.equal(S.unreadable, undefined);
    assert.equal(S.options[0].description, `${words(59)} ${words(53)}`);
    const plain = readC(make({ question: plainQ(QUESTION) }));
    assert.equal(plain.unreadable, undefined, 'the same without bars: a plain row as wide as the pane with a continuation below');
    assert.equal(plain.question, QUESTION.join(' '));
  });

  test('(+) the full capture path at 64 columns: the barred question, the wide rows and an unnamed block under the footer give a ready dialog with the sig of the screen without the block', () => {
    const dialog = make();
    const tasks = taskRows({ cols: C, named: false, doing: 1, open: 0, shownDone: 0, hiddenDone: 0, labels: ['bake one loaf'] });
    assert.deepEqual(tasks.map(text), ['', '  1 tasks (0 done, 1 in progress, 0 open)', '  ◼ bake one loaf']);
    const got = dialogCapture(parseCapture(ansiOf([...dialog, ...tasks], C), C), C);
    const want = dialogCapture(parseCapture(ansiOf(dialog, C), C), C);
    assert.equal(want.state, 'ready');
    assert.equal(got.state, 'ready');
    assert.equal(got.sig, want.sig);
    assert.deepEqual(got, want);
    assert.equal(got.question, QUESTION.join(' '));
  });

  test('(−) a bar on some question rows only is a layout the reader refuses (first row, last row, the middle one)', () => {
    const rowsFor = (flags) => QUESTION.map((t, n) => (flags[n] ? bar(t) : [span(t, { b: true, fg: 231 })]));
    for (const flags of [[true, false, false], [false, false, true], [false, true, false], [true, true, false], [false, true, true]]) {
      assert.equal(readC(make({ question: rowsFor(flags) })).unreadable, 'layout', flags.join());
    }
    assert.equal(readC(make({ question: rowsFor([true, true, true]) })).unreadable, undefined);
    assert.equal(readC(make({ question: rowsFor([false, false, false]) })).unreadable, undefined);
    const lone = make({ question: [bar(words(40)), [span('│', { d: true })], bar(words(30))] });
    assert.equal(readC(lone).unreadable, 'layout', 'a bar row with no text is not a barred row');
  });

  test('(−) a question row as wide as the pane stays refused when nothing continues it: the last row of the question, a blank row below it, an option row below it', () => {
    assert.equal(readC(make({ question: barred([words(40), words(62)]) })).unreadable, 'wide', 'the last row of the question');
    assert.equal(readC(make({ question: plainQ([words(40), words(64)]) })).unreadable, 'wide', 'plain: the last row of the question');
    assert.equal(readC(make({ question: barred([words(62), '', words(31)].filter((t) => t !== '')) })).unreadable, undefined, 'control: the continuation case reads');
    const withBlank = make({ question: [...barred([words(62)]), [], ...barred([words(31)])] });
    assert.equal(readC(withBlank).unreadable, 'wide', 'a blank row between the wide row and the next question row');
    assert.equal(readC(make({ question: barred([words(62)]) })).unreadable, 'wide', 'a wide row with the first option row below it');
  });

  test('(−) a description row as wide as the pane stays refused when it is the last row of its description (the next row is an option or the separator)', () => {
    assert.equal(readC(make({ options: [{ label: 'Night start', desc: [words(53), words(59)] }, { label: 'Day start', desc: [words(55)] }] })).unreadable, 'wide', 'the last row of the first description');
    assert.equal(readC(make({ options: [{ label: 'Night start', desc: [words(53)] }, { label: 'Day start', desc: [words(55), words(59)] }] })).unreadable, 'wide', 'the last row of the last description');
    assert.equal(readC(make({ options: [{ label: 'Night start', desc: [words(59)] }, { label: 'Day start', desc: [words(55)] }] })).unreadable, 'wide', 'a single wide description row');
  });

  test('(−) an option row as wide as the pane stays refused, with or without a continuation below it; so do the strip, the footer and a review or plan row', () => {
    const optionRow = words(C - 5);
    assert.equal(readC(make({ options: [{ label: optionRow, desc: [words(40)] }, { label: 'Day start', desc: [words(55)] }] })).unreadable, 'wide');
    assert.equal(readC(make({ options: [{ label: optionRow, desc: [] }, { label: 'Day start', desc: [] }] })).unreadable, 'wide');
    assert.equal(readC(rowsFrom(reviewParts({ cols: C, pairs: [{ q: words(C - 3), a: 'x' }, { q: 'Which checks should I run?', a: 'lint' }] }), { cols: C })).unreadable, 'wide');
    assert.equal(readC(rowsFrom(planParts({ cols: C, prose: ['x'], labels: [words(C - 8), 'Yes, manually approve edits'] }), { cols: C })).unreadable, 'wide');
  });

  test('(−) the bar changes nothing outside a question step: a barred line in a review pair or above the strip is just text, and the sig of a question depends on the text, not on the bar', () => {
    const base = readC(make({ question: plainQ(['Which step comes next?']) }));
    const barredOne = readC(make({ question: barred(['Which step comes next?']) }));
    assert.equal(sigOf(base), sigOf(barredOne));
    assert.notEqual(sigOf(readC(make({ question: barred(['Which step comes first?']) }))), sigOf(barredOne));
  });
});

// ---- 0.5, FX2 (live check LC17 K1b, Claude 2.1.326): the review step draws the bar in front of its question rows -----------------------------
// The shape recorded in K1b: a space, a dim bar and a space in front of the `●` row (` │ ● <question>`) and of its wrapped rest (` │   <rest>`), the
// answer row `   → <answer>` without it. The text below is made up; no captured text is copied.
describe('the bar in front of the review step\'s question rows (FX2)', () => {
  const C = 100;
  const bar = (t) => [span(' '), span('│', { d: true }), span(' '), span(t)];
  const Q1 = ['Which colour should the lighthouse lamp use during the first week of the festival,', 'given that the guide mentions amber twice?'];
  const Q2 = ['How many keepers should stand watch on each night shift?'];
  const Q3 = ['Which flag goes up first when the fog clears over the harbour, and who raises it,', 'given that the crew rota changes every week and the old signal book is out of date,', 'so the keepers must agree beforehand?'];
  /** The rows of the pairs: each question's rows barred or not (`flags`, per question), then its answer row and the rest of the answer (indent 5). */
  const pairRows = (items, flags = items.map(() => true)) => items.flatMap(({ q, a }, n) => [
    ...q.map((t, j) => (flags[n] ? bar(j === 0 ? `● ${t}` : `  ${t}`) : [span(j === 0 ? ` ● ${t}` : `   ${t}`)])),
    ...[].concat(a).map((t, j) => [span(j === 0 ? `   → ${t}` : `     ${t}`, { fg: 114 })]),
  ]);
  const ITEMS = [{ q: Q1, a: 'amber' }, { q: Q2, a: 'two' }];
  const review = (pairs, o = {}) => rowsFrom({ ...reviewParts({ cols: C, pairs: [], ...o }), pairs }, { cols: C });
  const readC = (rows) => readDialogScreen(rows, C);
  const widest = (rows) => Math.max(...rows.map(text).filter((t) => !/^─+$/.test(t)).map((t) => t.length)); // the rules are exactly as wide as the pane
  /** The rows with the row `at` replaced by `make(row)`. */
  const swap = (rows, at, make) => rows.map((r, n) => (n === at ? make(r) : r));

  test('(+) the captured shape: barred question rows (a wrapped one and a one-row one), unbarred answer rows, read as the pairs the text says', () => {
    const rows = review(pairRows(ITEMS));
    assert.equal(rowAt(rows, (t) => t.startsWith(' │ ● Which colour')) >= 0, true, 'the fixture has the bar in front of the pair rows');
    assert.equal(rowAt(rows, (t) => t.startsWith(' │   given that the guide')) >= 0, true, 'and in front of the wrapped rest');
    assert.equal(rowAt(rows, (t) => t.startsWith('   → amber')) >= 0, true, 'but not in front of an answer');
    assert.equal(widest(rows) < C, true, 'no row reaches the pane width');
    const S = readC(rows);
    assert.equal(S.unreadable, undefined);
    assert.deepEqual(S.pairs, [{ question: `${Q1[0]} ${Q1[1]}`, answer: 'amber' }, { question: Q2[0], answer: 'two' }]);
    assert.deepEqual(S.tabs.map((t) => t.answered), [true, true]);
    assert.equal(S.focus, 1);
  });

  test('(+) the same text without the bars reads as the same step with the same sig (as in the question step); other text has another sig', () => {
    const barred = readC(review(pairRows(ITEMS)));
    const plain = readC(review(pairRows(ITEMS, [false, false])));
    assert.equal(plain.unreadable, undefined);
    assert.deepEqual(barred, plain);
    assert.equal(sigOf(barred), sigOf(plain));
    assert.notEqual(sigOf(barred), sigOf(readC(review(pairRows([{ q: Q1, a: 'green' }, { q: Q2, a: 'two' }])))), 'the sig still depends on the text');
  });

  test('(+) a question wrapped onto three barred rows, and a wrapped answer under a barred question, join with one space', () => {
    const S = readC(review(pairRows([{ q: Q3, a: ['the signal book', 'on the quay'] }, { q: Q2, a: 'two' }])));
    assert.equal(S.unreadable, undefined);
    assert.equal(S.pairs[0].question, Q3.join(' '));
    assert.equal(S.pairs[0].answer, 'the signal book on the quay');
  });

  test('(+) the full capture path: barred review rows give a ready review with the pairs, and the sig of the unbarred drawing', () => {
    const rows = review(pairRows(ITEMS));
    const got = dialogCapture(parseCapture(ansiOf(rows, C), C), C);
    assert.equal(got.state, 'ready');
    assert.equal(got.at, 'review');
    assert.deepEqual(got.pairs.map((p) => p.answer), ['amber', 'two']);
    assert.equal(got.pairs[0].question, `${Q1[0]} ${Q1[1]}`);
    assert.equal(got.sig, dialogCapture(parseCapture(ansiOf(review(pairRows(ITEMS, [false, false])), C), C), C).sig);
    assert.equal(dialogOnScreen(rows), true);
  });

  test('(+) the warning row with a tab still open and a barred pair read together', () => {
    const S = readC(review(pairRows([{ q: Q1, a: 'amber' }]), { warn: true, answered: [0] }));
    assert.equal(S.unreadable, undefined);
    assert.equal(S.warn, true);
    assert.equal(S.pairs.length, 1);
  });

  // Round 1 (a rule change from new evidence, spike S-T326 item 9, not a weakened test): Claude bars the long question of a review and not the short one, so the bar is
  // all-or-none per question. The two assertions of the old test that mixed ACROSS questions ([true, false], [false, true]) described a refusal that is now accepted
  // behaviour; they became the (+) test below. What mixes inside ONE question stays refused.
  test('(+) a short unbarred question and a long barred one in the same review (either order) read both pairs, with the texts of the rows, as without any bar', () => {
    const SHORT = { q: Q2, a: 'two' };
    const LONG = { q: Q1, a: 'amber' };
    for (const [items, flags] of [[[SHORT, LONG], [false, true]], [[LONG, SHORT], [true, false]]]) {
      const rows = review(pairRows(items, flags));
      assert.equal(rowAt(rows, (x) => x.startsWith(' ● How many keepers')) >= 0 || rowAt(rows, (x) => x.startsWith(' │ ● How many keepers')) >= 0, true);
      const S = readC(rows);
      assert.equal(S.unreadable, undefined, JSON.stringify(flags));
      assert.deepEqual(S.pairs, items.map(({ q, a }) => ({ question: q.join(' '), answer: a })));
      assert.equal(sigOf(S), sigOf(readC(review(pairRows(items, [false, false])))), 'the sig does not depend on which question has the bar');
      assert.equal(sigOf(S), sigOf(readC(review(pairRows(items, [true, true])))));
      const got = dialogCapture(parseCapture(ansiOf(rows, C), C), C);
      assert.equal(got.state, 'ready');
      assert.deepEqual(got.pairs.map((p) => p.answer), items.map((i) => i.a));
    }
    const three = readC(review(pairRows([{ q: Q3, a: 'x' }, SHORT, LONG], [true, false, true]), { tabs: ['A', 'B', 'C'], answered: [0, 1, 2] }));
    assert.equal(three.unreadable, undefined, 'three questions: barred, unbarred, barred');
    assert.deepEqual(three.pairs.map((p) => p.answer), ['x', 'two', 'amber']);
  });

  test('(−) a mix of barred and unbarred rows inside ONE question is a layout: the rest of a question, the first row of one, the middle of three, also in a mixed review', () => {
    const rows = review(pairRows(ITEMS));
    const rest = rowAt(rows, (t) => t.startsWith(' │   given that the guide'));
    assert.equal(readC(swap(rows, rest, (r) => [span(`   ${text(r).slice(5)}`)])).unreadable, 'layout', 'a barred first row with an unbarred rest');
    assert.equal(readC(swap(rows, rest - 1, (r) => [span(` ● ${text(r).slice(5)}`)])).unreadable, 'layout', 'an unbarred first row with a barred rest');
    const three = review(pairRows([{ q: Q3, a: 'x' }, { q: Q2, a: 'two' }]));
    const mid = rowAt(three, (t) => t.startsWith(' │   given that the crew rota'));
    assert.equal(readC(swap(three, mid, (r) => [span(`   ${text(r).slice(5)}`)])).unreadable, 'layout', 'the middle row of three');
    const mixed = review(pairRows([{ q: Q2, a: 'two' }, { q: Q1, a: 'amber' }], [false, true]));
    assert.equal(readC(mixed).unreadable, undefined, 'control: a short unbarred and a long barred question read');
    const mrest = rowAt(mixed, (t) => t.startsWith(' │   given that the guide'));
    assert.equal(readC(swap(mixed, mrest, (r) => [span(`   ${text(r).slice(5)}`)])).unreadable, 'layout', 'the long question: barred first row, unbarred rest');
    assert.equal(readC(swap(mixed, mrest - 1, (r) => [span(` ● ${text(r).slice(5)}`)])).unreadable, 'layout', 'the long question: unbarred first row, barred rest');
    const short = rowAt(mixed, (t) => t.startsWith(' ● How many keepers'));
    assert.equal(readC(swap(mixed, short, (r) => bar(`● ${text(r).slice(3)}`))).unreadable, undefined, 'a one-row question may carry the bar (every one of its rows)');
    const wrappedShort = review(pairRows([{ q: Q3, a: 'x' }, { q: Q1, a: 'amber' }], [false, true]));
    const wrest = rowAt(wrappedShort, (t) => t.startsWith('   given that the crew rota'));
    assert.equal(readC(swap(wrappedShort, wrest, (r) => bar(`  ${text(r).slice(3)}`))).unreadable, 'layout', 'an unbarred question of three rows with one barred row, next to a barred question');
  });

  test('(−) a bar in front of an answer row or the rest of an answer is a layout; so is a bar row with no text', () => {
    const rows = review(pairRows(ITEMS));
    const at = rowAt(rows, (t) => t.startsWith('   → amber'));
    assert.equal(readC(swap(rows, at, () => bar('  → amber'))).unreadable, 'layout', 'a barred answer row (the bar after the indent, as for a question row)');
    assert.equal(readC(swap(rows, at, () => bar('→ amber'))).unreadable, 'layout', 'a barred answer row with the bar in the place of its indent');
    const wrapped = review(pairRows([{ q: Q1, a: ['the signal book', 'on the quay'] }, { q: Q2, a: 'two' }]));
    assert.equal(readC(wrapped).unreadable, undefined, 'control: the wrapped answer without a bar reads');
    const rest = rowAt(wrapped, (t) => t.startsWith('     on the quay'));
    assert.equal(readC(swap(wrapped, rest, () => bar('  on the quay'))).unreadable, 'layout', 'a barred answer continuation');
    assert.equal(readC(swap(rows, at + 1, () => [span(' │')])).unreadable, 'layout', 'a bar with no text is not a barred row');
  });

  test('(−) a bar in front of the Submit answers row is not read as a pair; nor is one in front of the question line or the Cancel row', () => {
    const rows = review(pairRows(ITEMS));
    const barredAt = (find) => swap(rows, rowAt(rows, find), (r) => [span(' │ '), ...r]);
    assert.equal(readC(rows).focus, 1, 'control');
    assert.equal(readC(barredAt((t) => t.includes('1. Submit answers'))).unreadable, 'layout', 'the Submit answers row');
    assert.equal(readC(barredAt((t) => t.includes('Ready to submit'))).unreadable, 'layout', 'the question line');
    assert.equal(readC(barredAt((t) => t.includes('2. Cancel'))), null, 'the Cancel row: no review is on screen any more');
    const plain = review(pairRows(ITEMS, [false, false]));
    const submit = rowAt(plain, (t) => t.includes('1. Submit answers'));
    assert.equal(readC(swap(plain, submit, (r) => [span(' │ '), ...r])).unreadable, 'layout', 'the same without any bar on the pairs');
  });

  test('(−) a barred review row as wide as the pane with no rest row under it stays refused (the exemption needs a wrapped rest row, LC19 F2)', () => {
    const rows = review(pairRows([{ q: ['Which colour?'], a: 'amber' }]), { warn: true, answered: [0] });
    const at = rowAt(rows, (t) => t.startsWith(' │ ● Which colour?'));
    const filled = swap(rows, at, () => bar(`● ${'a'.repeat(C - 5)}`));
    assert.equal(widest(filled), C);
    assert.equal(readC(filled).unreadable, 'wide');
    assert.equal(readC(swap(rows, at, () => bar(`● ${'a'.repeat(C - 6)}`))).unreadable, undefined, 'control: one cell narrower reads');
  });

  // ---- LC19 F2 (live check LC19, 147 columns): a long question wrapped at the pane width draws its `●` row, and the rows after it, exactly as wide as the pane, -----
  // each followed by its wrapped rest. That is a wrap, not a cut: like the question step, the review exempts a question row that has a rest row of the SAME
  // question (same bar state) directly below it. Nothing else is exempt. The words below are made up; no captured text is copied.
  describe('a review question wrapped at the pane width (LC19 F2)', () => {
    const WORDS = ['lantern', 'harbour', 'keepers', 'rota', 'signal', 'quay', 'beacon', 'tide', 'ferry', 'mast', 'cargo', 'dock'];
    /** A made-up sentence of exactly `n` characters: whole words from `from` on, then a filler word that closes the gap. */
    const sentence = (n, from = 0) => {
      let s = '';
      for (let i = from; ; i += 1) {
        const next = s === '' ? WORDS[i % WORDS.length] : `${s} ${WORDS[i % WORDS.length]}`;
        if (next.length > n) break;
        s = next;
      }
      const gap = n - s.length;
      return gap === 0 ? s : gap === 1 ? `${s}z` : `${s} ${'z'.repeat(gap - 1)}`;
    };
    const BARRED = C - 5; // the text after ` │ ● ` or ` │   ` that makes a barred row exactly C columns
    const PLAIN = C - 3; // the text after ` ● ` or `   ` that makes an unbarred row exactly C columns
    const REST = 'so that the keepers can agree beforehand?';
    const isFull = (t) => t.length === C && !/^─+$/.test(t);
    const fullRows = (rows) => rows.map(text).filter(isFull).length;
    const unbar = (r) => [span(`   ${text(r).slice(5)}`)]; // a barred rest row without its bar
    const rebar = (r) => bar(`  ${text(r).slice(3)}`); // an unbarred rest row with its bar

    test('(+) a barred `●` row exactly as wide as the pane with its wrapped rest reads: the pairs, the texts joined without the bar, and the sig of the same text wrapped elsewhere', () => {
      const A = sentence(BARRED);
      const rows = review(pairRows([{ q: [A, REST], a: 'amber' }, { q: Q2, a: 'two' }]));
      assert.equal(rowAt(rows, (t) => t.startsWith(' │ ● ') && isFull(t)) >= 0, true, 'the fixture has a barred ● row as wide as the pane');
      assert.equal(rowAt(rows, (t) => t === ` │   ${REST}`) >= 0, true, 'with its barred rest right below');
      const S = readC(rows);
      assert.equal(S.unreadable, undefined);
      assert.deepEqual(S.pairs, [{ question: `${A} ${REST}`, answer: 'amber' }, { question: Q2[0], answer: 'two' }]);
      assert.deepEqual(S.tabs.map((t) => t.answered), [true, true]);
      assert.equal(S.focus, 1);
      const at = A.lastIndexOf(' '); // the same text, wrapped one word earlier: no row reaches the pane
      const narrow = review(pairRows([{ q: [A.slice(0, at), `${A.slice(at + 1)} ${REST}`], a: 'amber' }, { q: Q2, a: 'two' }]));
      assert.equal(fullRows(narrow), 0);
      assert.deepEqual(readC(narrow), S);
      assert.equal(sigOf(S), sigOf(readC(narrow)), 'the sig is over the text, not the wrapping');
      const got = dialogCapture(parseCapture(ansiOf(rows, C), C), C);
      assert.equal(got.state, 'ready');
      assert.equal(got.at, 'review');
      assert.equal(got.sig, sigOf(S));
      assert.deepEqual(got.pairs, S.pairs);
    });

    test('(+) the same shape without the bar (an unbarred long question), and next to a barred one', () => {
      const A = sentence(PLAIN, 3);
      const items = [{ q: [A, REST], a: 'amber' }, { q: Q2, a: 'two' }];
      const rows = review(pairRows(items, [false, false]));
      assert.equal(rowAt(rows, (t) => t.startsWith(' ● ') && isFull(t)) >= 0, true, 'the fixture has an unbarred ● row as wide as the pane');
      const S = readC(rows);
      assert.equal(S.unreadable, undefined);
      assert.deepEqual(S.pairs, items.map(({ q, a }) => ({ question: q.join(' '), answer: a })));
      const mixed = [{ q: [A, REST], a: 'amber' }, { q: [sentence(BARRED, 6), 'is the second rest?'], a: 'two' }];
      const both = review(pairRows(mixed, [false, true]));
      assert.equal(fullRows(both), 2, 'an unbarred and a barred question, each with a row as wide as the pane');
      const T = readC(both);
      assert.equal(T.unreadable, undefined);
      assert.deepEqual(T.pairs, mixed.map(({ q, a }) => ({ question: q.join(' '), answer: a })));
      assert.equal(sigOf(T), sigOf(readC(review(pairRows(mixed, [false, false])))), 'the sig does not depend on which question has the bar');
    });

    test('(+) both questions as wide as the pane and wrapped, one of them over three rows with two rows as wide as the pane', () => {
      const long = [sentence(BARRED, 0), sentence(BARRED, 4), 'and who confirms it?'];
      const short = [sentence(BARRED, 7), 'is the rest of the second one?'];
      const rows = review(pairRows([{ q: long, a: 'amber' }, { q: short, a: ['two', 'on the quay'] }]));
      assert.equal(fullRows(rows), 3, 'three rows as wide as the pane');
      const S = readC(rows);
      assert.equal(S.unreadable, undefined);
      assert.deepEqual(S.pairs, [{ question: long.join(' '), answer: 'amber' }, { question: short.join(' '), answer: 'two on the quay' }]);
      const got = dialogCapture(parseCapture(ansiOf(rows, C), C), C);
      assert.equal(got.state, 'ready');
      assert.deepEqual(got.pairs, S.pairs);
    });

    test('(−) a row as wide as the pane with no rest row under it is wide: a one-row question, in a review whose other question is exempt; barred or not', () => {
      for (const flags of [[true, true], [false, false], [true, false], [false, true]]) {
        const fit = (n, delta = 0) => sentence((flags[n] ? BARRED : PLAIN) + delta, n * 2); // question n's only or first row, `delta` cells off the pane width
        const build = (delta) => review(pairRows([{ q: [fit(0), REST], a: 'amber' }, { q: [fit(1, delta)], a: 'two' }], flags));
        assert.equal(fullRows(build(0)), 2, `${flags}: the fixture has two rows as wide as the pane`);
        assert.equal(readC(build(0)).unreadable, 'wide', `${flags}: the second question's only row`);
        assert.equal(readC(build(-1)).unreadable, undefined, `${flags}: control: one cell narrower reads`);
      }
      const single = review(pairRows([{ q: [sentence(BARRED)], a: 'amber' }, { q: Q2, a: 'two' }]));
      assert.equal(readC(single).unreadable, 'wide', 'a full row directly followed by its answer row is not exempt');
    });

    test('(−) a row as wide as the pane that is the last row of its question is wide, though the row above it is exempt', () => {
      const rows = review(pairRows([{ q: [sentence(BARRED), sentence(BARRED, 5)], a: 'amber' }, { q: Q2, a: 'two' }]));
      assert.equal(fullRows(rows), 2);
      assert.equal(readC(rows).unreadable, 'wide', 'the second of two full rows is the last row of the question');
      const control = review(pairRows([{ q: [sentence(BARRED), sentence(BARRED - 1, 5)], a: 'amber' }, { q: Q2, a: 'two' }]));
      assert.equal(readC(control).unreadable, undefined, 'control: the last row one cell narrower reads');
      const plain = review(pairRows([{ q: [sentence(PLAIN), sentence(PLAIN, 5)], a: 'amber' }, { q: Q2, a: 'two' }], [false, false]));
      assert.equal(readC(plain).unreadable, 'wide', 'unbarred');
      const three = review(pairRows([{ q: ['Which flag goes up first?', sentence(BARRED, 8)], a: 'amber' }, { q: Q2, a: 'two' }]));
      assert.equal(readC(three).unreadable, 'wide', 'a short first row and a full last row');
    });

    test('(\u2212) a full-width answer row with nothing of its answer below it, and a full-width heading or question line stay wide, though the question above is exempt; a full answer row with its wrapped rest below reads (0.6.0, FU-4, I1)', () => {
      const exempt = [{ q: [sentence(BARRED), REST], a: 'amber' }, { q: Q2, a: 'two' }];
      assert.equal(readC(review(pairRows(exempt))).unreadable, undefined, 'control: the exempt question alone reads');
      assert.equal(readC(review(pairRows([{ q: exempt[0].q, a: sentence(BARRED, 1) }, exempt[1]]))).unreadable, 'wide', 'an answer row as wide as the pane');
      assert.equal(readC(review(pairRows([{ q: exempt[0].q, a: sentence(BARRED - 1, 1) }, exempt[1]]))).unreadable, undefined, 'control: one cell narrower reads');
      // 0.6.0 (FU-4, I1): changed on purpose. Was `wide` for both; Claude wraps a long answer at the pane width (LC-FU F2), so the full row with its rest right below is a wrap and reads.
      assert.equal(readC(review(pairRows([{ q: exempt[0].q, a: [sentence(BARRED, 1), 'on the quay'] }, exempt[1]]))).pairs[0].answer, `${sentence(BARRED, 1)} on the quay`, 'a full answer row with its wrapped rest below reads');
      assert.equal(readC(review(pairRows([exempt[0], { q: Q2, a: [sentence(BARRED, 1), 'on the quay'] }]))).pairs[1].answer, `${sentence(BARRED, 1)} on the quay`, 'the same in the second pair');
      const rows = review(pairRows(exempt));
      const pad = (find, t) => swap(rows, rowAt(rows, find), () => [span(`${' '.repeat(C - t.length)}${t}`)]);
      assert.equal(readC(pad((t) => t === 'Ready to submit your answers?', 'Ready to submit your answers?')).unreadable, 'wide', 'the question line, indented to the pane width');
      assert.equal(readC(pad((t) => t === 'Review your answers', 'Review your answers')).unreadable, 'wide', 'the heading, indented to the pane width');
      assert.equal(readC(swap(rows, rowAt(rows, (t) => t === 'Ready to submit your answers?'), () => [span(`${' '.repeat(C - 30)}Ready to submit your answers?`)])).unreadable, undefined, 'control: one cell narrower reads');
    });

    test('(−) a row as wide as the pane followed by a rest row with the other bar state is not read (wide: the exemption needs the same bar state)', () => {
      const barred = review(pairRows([{ q: [sentence(BARRED), REST], a: 'amber' }, { q: Q2, a: 'two' }]));
      assert.equal(readC(barred).unreadable, undefined, 'control: both rows barred');
      assert.equal(readC(swap(barred, rowAt(barred, (t) => t === ` │   ${REST}`), unbar)).unreadable, 'wide', 'a barred full row, an unbarred rest');
      const plain = review(pairRows([{ q: [sentence(PLAIN), REST], a: 'amber' }, { q: Q2, a: 'two' }], [false, false]));
      assert.equal(readC(plain).unreadable, undefined, 'control: both rows unbarred');
      assert.equal(readC(swap(plain, rowAt(plain, (t) => t === `   ${REST}`), rebar)).unreadable, 'wide', 'an unbarred full row, a barred rest');
      const three = review(pairRows([{ q: [sentence(BARRED), sentence(BARRED, 5), REST], a: 'amber' }, { q: Q2, a: 'two' }]));
      assert.equal(readC(three).unreadable, undefined, 'control: three barred rows, two of them as wide as the pane');
      assert.equal(readC(swap(three, rowAt(three, (t) => t === ` │   ${REST}`), unbar)).unreadable, 'wide', 'the second full row has an unbarred rest');
      assert.equal(readC(swap(three, rowAt(three, (t) => isFull(t) && t.startsWith(' │   ')), unbar)).unreadable, 'wide', 'an unbarred second row: the first full row has a rest of the other bar state');
    });

    test('(−) a blank row between a row as wide as the pane and its rest means the rest is not directly below it: wide', () => {
      const rows = review(pairRows([{ q: [sentence(BARRED), REST], a: 'amber' }, { q: Q2, a: 'two' }]));
      assert.equal(readC(rows).unreadable, undefined, 'control');
      const at = rowAt(rows, (t) => t.startsWith(' │ ● ') && isFull(t));
      const gap = [...rows.slice(0, at + 1), [], ...rows.slice(at + 1)];
      assert.equal(readC(gap).unreadable, 'wide');
    });
  });
});

// ---- 0.6.0, FU-4 (M1): a question row that is not the question's last row and ends in an ellipsis. Claude shortened that row, so the question is `clipped`, though the row
// is exempt from `wide` (the row below continues the question). Only the end of the joined text was checked before. ASCII source: every symbol is an escape. Made-up words.
describe('FU-4 (0.6.0, M1): an ellipsis at the end of a question row that is not the last one is clipped, in a plain step, a step with a preview and the review', () => {
  const ELL = '\u2026';
  const ROW1 = 'Which of the pewter kettles on the north shelf';
  const ROW2 = 'should go to the tea room first?';
  const ROW3 = 'and which one stays behind?';
  const barQ = (t) => [span('\u2502', { d: true }), span(' '), span(t, { b: true, fg: 231 })];
  const plainQ = (t) => [span(t, { b: true, fg: 231 })];
  const pvRows = (qrows) => rowsFrom({ ...previewParts(), question: qrows.map(plainQ) }, { cols: 119 });
  const reviewRows = (qrows) => rowsFrom({
    ...reviewParts(),
    pairs: [...qrows.map((t, j) => [span(j === 0 ? ` \u25cf ${t}` : `   ${t}`)]), [span('   \u2192 amber', { fg: 114 })], [span(' \u25cf Which second?')], [span('   \u2192 two', { fg: 114 })]],
  });

  test('(\u2212) a plain question step: the first of two rows, or the middle of three, ends in an ellipsis; barred or not', () => {
    assert.equal(reason(ask({ question: [`${ROW1}${ELL}`, ROW2] })), 'clipped');
    assert.equal(reason(ask({ question: [ROW1, `${ROW2}${ELL}`, ROW3] })), 'clipped', 'the middle row of three');
    assert.equal(reason(ask({ question: [barQ(`${ROW1}${ELL}`), barQ(ROW2)] })), 'clipped', 'barred rows');
  });

  test('(+) control: the same plain step with no ellipsis reads, the rows joined with one space', () => {
    assert.equal(read(ask({ question: [ROW1, ROW2] })).question, `${ROW1} ${ROW2}`);
    assert.equal(read(ask({ question: [ROW1, ROW2, ROW3] })).question, `${ROW1} ${ROW2} ${ROW3}`);
    assert.equal(read(ask({ question: [barQ(ROW1), barQ(ROW2)] })).question, `${ROW1} ${ROW2}`);
  });

  test('(\u2212) a step with a preview: the first of two question rows ends in an ellipsis', () => {
    assert.equal(reason(pvRows([`${ROW1}${ELL}`, ROW2]), 119), 'clipped');
    assert.equal(reason(pvRows([ROW1, `${ROW2}${ELL}`, ROW3]), 119), 'clipped', 'the middle row of three');
  });

  test('(+) control: the same step with a preview and no ellipsis reads', () => {
    const S = read(pvRows([ROW1, ROW2]), 119);
    assert.equal(S.unreadable, undefined);
    assert.equal(S.question, `${ROW1} ${ROW2}`);
    assert.equal(read(pvRows([ROW1, ROW2, ROW3]), 119).question, `${ROW1} ${ROW2} ${ROW3}`);
  });

  test('(\u2212) the review: the first row of a wrapped question ends in an ellipsis', () => {
    assert.equal(reason(reviewRows([`${ROW1}${ELL}`, ROW2])), 'clipped');
    assert.equal(reason(reviewRows([ROW1, `${ROW2}${ELL}`, ROW3])), 'clipped', 'the middle row of three');
  });

  test('(+) control: the same review with no ellipsis reads the pairs', () => {
    const S = read(reviewRows([ROW1, ROW2]));
    assert.equal(S.unreadable, undefined);
    assert.deepEqual(S.pairs, [{ question: `${ROW1} ${ROW2}`, answer: 'amber' }, { question: 'Which second?', answer: 'two' }]);
  });

  test('(+) an ellipsis inside a row, not at its end, is text: it reads in all three shapes', () => {
    const mid = `Which of the pewter${ELL} kettles on the north shelf`;
    assert.equal(read(ask({ question: [mid, ROW2] })).question, `${mid} ${ROW2}`);
    assert.equal(read(pvRows([mid, ROW2]), 119).question, `${mid} ${ROW2}`);
    assert.equal(read(reviewRows([mid, ROW2])).pairs[0].question, `${mid} ${ROW2}`);
  });
});

// ---- 0.6.0, FU-4 (I1; live check LC-FU F2): Claude wraps a long review answer at the pane width. At 105 columns the answer row reached the last column with the
// rest of the answer on the row right below it (indented 3), and nika read `wide`. Like a question row, an answer row is exempt from `wide` when the next row of the
// SAME answer is directly below it; the answer's last row still reads `wide` at the pane width. The words are made up; no captured text is copied.
describe('FU-4 (0.6.0, I1): a review answer wrapped at the pane width', () => {
  const ELL = '\u2026';
  const WORDS = ['pewter', 'thistle', 'marigold', 'saddle', 'kettle', 'bramble', 'juniper', 'lichen', 'basalt', 'heron', 'quill', 'tundra', 'walnut', 'sorrel'];
  /** Made-up words, exactly `n` characters: whole words from `from` on, then a filler word that closes the gap. */
  const fill = (n, from = 0) => {
    let s = '';
    for (let i = from; ; i += 1) {
      const next = s === '' ? WORDS[i % WORDS.length] : `${s} ${WORDS[i % WORDS.length]}`;
      if (next.length > n) break;
      s = next;
    }
    const gap = n - s.length;
    return gap === 0 ? s : gap === 1 ? `${s}k` : `${s} ${'k'.repeat(gap - 1)}`;
  };
  const Q = ['Which kettle goes first?', 'Which shelf keeps the rest?'];
  const REST1 = 'thistle bramble quill';
  const REST2 = 'heron walnut';
  const A1 = fill(96); // `   \u2192 ` + 96 = 101 columns
  const A2 = fill(100, 5); // `   \u2192 ` + 100 = 105 columns
  /** The pairs' rows: each answer is its rows, the first after `   \u2192 `, every other one at indent 3 (as Claude draws the rest of a wrapped answer). */
  const pairs = (items) => items.flatMap(({ q, a }) => [[span(` \u25cf ${q}`)], ...[].concat(a).map((t, j) => [span(j === 0 ? `   \u2192 ${t}` : `   ${t}`, { fg: 114 })])]);
  const review = (cols, items) => rowsFrom({ ...reviewParts({ cols }), pairs: pairs(items) }, { cols });
  const LIVE = [{ q: Q[0], a: [A1, REST1] }, { q: Q[1], a: [A2, REST2] }]; // the shape of the live capture at 106 and 105 columns
  const ONE = [{ q: Q[0], a: `${A1} ${REST1}` }, { q: Q[1], a: `${A2} ${REST2}` }]; // the same answers on one row each (147 columns)
  const JOINED = [{ question: Q[0], answer: `${A1} ${REST1}` }, { question: Q[1], answer: `${A2} ${REST2}` }];
  const widest = (rows) => Math.max(...rows.map(text).filter((t) => !/^\u2500+$/.test(t)).map((t) => t.length));

  test('(+) 105 columns: an answer row exactly as wide as the pane with the rest of the same answer right below it reads, with the rows joined', () => {
    const rows = review(105, LIVE);
    assert.equal(widest(rows), 105, 'the fixture has an answer row as wide as the pane');
    assert.equal(rowAt(rows, (t) => t === `   \u2192 ${A2}`) + 1, rowAt(rows, (t) => t === `   ${REST2}`), 'with its rest right below it');
    const S = read(rows, 105);
    assert.equal(S.unreadable, undefined);
    assert.deepEqual(S.pairs, JOINED);
    const got = dialogCapture(parseCapture(ansiOf(rows, 105), 105), 105);
    assert.equal(got.state, 'ready');
    assert.deepEqual(got.pairs, JOINED);
    assert.equal(got.sig, sigOf(S));
  });

  test('(+) 106 and 147 columns: the same answers (wrapped one cell short of the pane, or on one row) read as the same pairs with the same sig', () => {
    const at105 = read(review(105, LIVE), 105);
    const at106 = read(review(106, LIVE), 106);
    const at147 = read(review(147, ONE), 147);
    assert.equal(at105.unreadable, undefined, '105 reads (the sig below is compared with it)');
    assert.equal(widest(review(106, LIVE)), 105, '106: no row reaches the pane');
    for (const [name, S] of Object.entries({ at106, at147 })) {
      assert.equal(S.unreadable, undefined, name);
      assert.deepEqual(S.pairs, JOINED, name);
      assert.equal(sigOf(S), sigOf(at105), `${name}: the sig is over the text, not the wrapping`);
    }
  });

  test('(\u2212) an answer\'s last row as wide as the pane stays wide: a one-row answer, and the second row of a wrapped answer', () => {
    assert.equal(reason(review(105, [{ q: Q[0], a: A1 }, { q: Q[1], a: A2 }]), 105), 'wide', 'a one-row answer as wide as the pane');
    assert.equal(reason(review(105, [{ q: Q[0], a: A1 }, { q: Q[1], a: fill(99, 5) }]), 105), undefined, 'control: one cell narrower reads');
    assert.equal(reason(review(105, [{ q: Q[0], a: [A1, REST1] }, { q: Q[1], a: [fill(60), fill(102, 3)] }]), 105), 'wide', 'the last row of a wrapped answer, as wide as the pane');
    assert.equal(reason(review(105, [{ q: Q[0], a: [A1, REST1] }, { q: Q[1], a: [fill(60), fill(101, 3)] }]), 105), undefined, 'control: one cell narrower reads');
  });

  test('(\u2212) a full answer row followed by a row that is not the rest of the same answer stays wide: the next pair\'s question row, a blank row before the rest', () => {
    assert.equal(reason(review(105, [{ q: Q[0], a: A2 }, { q: Q[1], a: 'two' }]), 105), 'wide', 'the next pair\'s question row right below');
    const rows = review(105, LIVE);
    const at = rowAt(rows, (t) => t === `   \u2192 ${A2}`);
    const gap = [...rows.slice(0, at + 1), [], ...rows.slice(at + 1)];
    assert.equal(reason(gap, 105), 'wide', 'a blank row between the full row and its rest');
    assert.equal(reason(rows, 105), undefined, 'control: no blank row');
  });

  test('(\u2212) a wrapped answer row that is not the answer\'s last row and ends in an ellipsis is clipped (the 4a rule); an ellipsis inside the row is text', () => {
    assert.equal(reason(review(106, [{ q: Q[0], a: [`${fill(60)}${ELL}`, REST1] }, { q: Q[1], a: 'two' }]), 106), 'clipped');
    assert.equal(reason(review(105, [{ q: Q[0], a: [A1, REST1] }, { q: Q[1], a: [`${fill(99, 5)}${ELL}`, REST2] }]), 105), 'clipped', 'a full answer row with its rest below');
    assert.equal(reason(review(106, [{ q: Q[0], a: [fill(60), REST1] }, { q: Q[1], a: 'two' }]), 106), undefined, 'control: no ellipsis');
    assert.equal(read(review(106, [{ q: Q[0], a: [`pewter${ELL} ${fill(50)}`, REST1] }, { q: Q[1], a: 'two' }]), 106).pairs[0].answer, `pewter${ELL} ${fill(50)} ${REST1}`);
  });
});

// ---- R8 (0.6.0): Claude's "Switch model?" confirmation, read as a variant of the plan dialog ---------------------------------------------------
// Synthetic words only (model-alpha, model-beta). The shape is the one the owner described: an orange rule, the title row, one explanation row, a blank
// row, the sentence (it wraps), a blank row, two numbered options, a blank row and the nudge's footer, with the input box and its mode line drawn under it.
const SWITCH_TITLE = 'Switch model?';
const SWITCH_FOOT = 'Enter to confirm \u00b7 Esc to cancel';
const SWITCH_LEAD = 'Your next response will be slower and use more tokens';
const switchSentence = (name = 'model-alpha') => `This conversation is cached for the current model. Switching to ${name} means the full history gets re-read.`;

/** The parts of the screen from the rule above the title down to the footer; every part can be replaced or dropped by a test. */
function switchParts(o = {}) {
  const { cols = COLS, focus = 1, model = 'model-alpha', wrapW = cols - 4, above = ['\u23fa All done.', ''] } = o;
  return {
    above,
    top: [[span('\u2500'.repeat(cols), ACC)]],
    title: [[span(`  ${SWITCH_TITLE}`, { b: true, fg: 153 })]],
    lead: wrapAt(SWITCH_LEAD, wrapW).map((t) => `  ${t}`),
    gap1: [''],
    sentence: wrapAt(switchSentence(model), wrapW).map((t) => `  ${t}`),
    gap2: [''],
    opts: [`  ${ptr(focus === 1)} 1. Yes, switch to ${model}`, `  ${ptr(focus === 2)} 2. No, go back`],
    gap3: [''],
    footer: [[span(`  ${SWITCH_FOOT}`, { fg: 246, i: true })]],
  };
}
/** A capture { rows, cursor, cols }: the parts, then Claude's input box (`box` rows) and its mode line under them. */
function switchScreen(o = {}, box = 1, parts = switchParts(o)) {
  const cols = o.cols ?? COLS;
  const rows = rowsFrom({
    ...parts,
    rule1: [[span('\u2500'.repeat(cols), DIM)]],
    box: ['\u276f', ...Array.from({ length: box - 1 }, (_, i) => `  draft line ${i + 2}`)],
    rule2: [[span('\u2500'.repeat(cols), DIM)]],
    status: (o.status ?? []).map((t) => `  ${t}`), // a user status line between the box and the mode line
    mode: [o.mode ?? '  \u23f5\u23f5 auto mode on (shift+tab to cycle)'],
  });
  return { rows, cursor: { x: 2, y: rows.findIndex((r) => text(r) === '\u276f') }, cols };
}
const without =(key, o = {}) => { const p = switchParts(o); delete p[key]; return p; };

describe('R8: "Switch model?" is read as a variant of the plan dialog', () => {
  test('(+) the exact shape reads as a plan with the title and two options, and the screen is a dialog for every other reader (the nudge\'s set)', () => {
    const s = switchScreen();
    const S = read(s.rows);
    assert.equal(S.unreadable, undefined);
    assert.equal(S.kind, 'plan');
    assert.equal(S.at, 'plan');
    assert.equal(S.title, SWITCH_TITLE);
    assert.deepEqual(S.options, [{ n: 1, label: 'Yes, switch to model-alpha', text: false }, { n: 2, label: 'No, go back', text: false }]);
    assert.equal(S.textRow, null);
    assert.equal(S.focus, 1);
    assert.equal(S.insert, false);
    assert.equal(S.bypass, false);
    assert.deepEqual(S.planRows, [SWITCH_LEAD, switchSentence()], 'one string per paragraph');
    assert.equal(S.top, rowAt(s.rows, (t) => t === '\u2500'.repeat(COLS)), 'the rule above the title');
    assert.equal(dialogOnScreen(s.rows), true);
    assert.equal(modeFromRows(s.rows), 'unknown', 'the mode line under the box does not count');
    assert.equal(readDraft(s), null, 'the box under it is not a plain input box');
    assert.equal(parseDraft(s.rows, s.cursor, s.cols), null);
    assert.equal(promptFromRows(s.rows), null, 'no permission prompt: the prompt road never answers it');
    assert.equal(bypassWindow(s.rows), false);
    assert.equal(lastNonBlank(s.rows, 1)[0].trim(), SWITCH_FOOT, 'the footer is the last row for every reader of "the footer"');
  });

  test('(+) the capture field: ready, kind plan, the title, the paragraphs, the options, a sig over them, the rule row as top', () => {
    const s = switchScreen();
    const cap = dialogCapture(s.rows, COLS);
    assert.deepEqual(Object.keys(cap).sort(), ['at', 'bypass', 'kind', 'options', 'paragraphs', 'sig', 'state', 'title', 'top']);
    assert.equal(cap.state, 'ready');
    assert.equal(cap.kind, 'plan');
    assert.equal(cap.at, 'plan');
    assert.equal(cap.title, SWITCH_TITLE);
    assert.deepEqual(cap.paragraphs, [SWITCH_LEAD, switchSentence()]);
    assert.deepEqual(cap.options.map((o) => [o.n, o.label, o.text]), [[1, 'Yes, switch to model-alpha', false], [2, 'No, go back', false]]);
    assert.equal(cap.sig, sigOf(read(s.rows)));
    assert.match(cap.sig, /^[0-9a-f]{16}$/);
    assert.equal(cap.bypass, false);
    assert.equal(cap.top, rowAt(s.rows, (t) => t === '\u2500'.repeat(COLS)));
  });

  test('(+) the highlighted option on 1 and on 2 both read; the sig does not move with the focus', () => {
    const one = read(switchScreen({ focus: 1 }).rows);
    const two = read(switchScreen({ focus: 2 }).rows);
    assert.equal(one.focus, 1);
    assert.equal(two.focus, 2);
    assert.equal(sigOf(one), sigOf(two));
    assert.equal(read(switchScreen({ model: 'model-beta' }).rows).options[0].label, 'Yes, switch to model-beta');
    assert.notEqual(sigOf(read(switchScreen({ model: 'model-beta' }).rows)), sigOf(one), 'another model is another question');
  });

  test('(+) a sentence wrapped over 1, 2 and 3 rows still reads, and the sig is over the text, not the wrapping', () => {
    const counts = [];
    const sigs = new Set();
    for (const [cols, wrapW] of [[120, 116], [70, 66], [45, 41]]) {
      const parts = switchParts({ cols, wrapW });
      counts.push(parts.sentence.length);
      const s = switchScreen({ cols }, 1, parts);
      const S = read(s.rows, cols);
      assert.equal(S.unreadable, undefined, `${cols} columns`);
      assert.deepEqual(S.planRows, [SWITCH_LEAD, switchSentence()], `${cols} columns`);
      sigs.add(sigOf(S));
    }
    assert.deepEqual(counts, [1, 2, 3], 'the three widths wrap the sentence over 1, 2 and 3 rows');
    assert.equal(sigs.size, 1);
  });

  test('(+) above an input box of 1, 6, 10 and 12 rows, and with a subagent list under the mode line, it is still the dialog', () => {
    for (const box of [1, 6, 10, 12]) {
      const s = switchScreen({}, box);
      assert.equal(read(s.rows).options?.length, 2, `box ${box}`);
      assert.equal(modeFromRows(s.rows), 'unknown', `box ${box}`);
      assert.equal(readDraft(s), null, `box ${box}`);
    }
    const s = switchScreen();
    assert.equal(read([...s.rows, ...subagentRows({ agents: 2 })]).options?.length, 2);
  });

  test('(+) a plan and this dialog never share a sig, and the plan, the question and the nudge read exactly as before', () => {
    assert.notEqual(sigOf(read(switchScreen().rows)), sigOf(read(rowsFrom(planParts()))));
    const plan = read(rowsFrom(planParts()));
    assert.equal(plan.title, undefined, 'a plan has no title field');
    assert.equal(dialogCapture(rowsFrom(planParts()), COLS).title, undefined);
    assert.deepEqual(read(nudgeScreen().rows), { unreadable: 'layout', kind: null });
    assert.equal(read(rowsFrom(askParts())).kind, 'ask');
  });

  test('(−) a missing option 2, a third option or options that do not count 1, 2 are `numbers`; nothing is read', () => {
    const one = switchParts();
    one.opts = [one.opts[0]];
    assert.deepEqual(read(switchScreen({}, 1, one).rows), { unreadable: 'numbers', kind: null });
    const three = switchParts();
    three.opts = [...three.opts, "  \u2002 3. Don't ask again".replace('\u2002', ' ')];
    assert.deepEqual(read(switchScreen({}, 1, three).rows), { unreadable: 'numbers', kind: null });
    const gap = switchParts();
    gap.opts = [gap.opts[0].replace('1.', '2.'), gap.opts[1].replace('2.', '3.')];
    assert.deepEqual(read(switchScreen({}, 1, gap).rows), { unreadable: 'numbers', kind: null });
    const swapped = switchParts();
    swapped.opts = [swapped.opts[1], swapped.opts[0]];
    assert.deepEqual(read(switchScreen({}, 1, swapped).rows), { unreadable: 'numbers', kind: null });
    const none = switchParts();
    none.opts = [];
    assert.deepEqual(read(switchScreen({}, 1, none).rows), { unreadable: 'numbers', kind: null });
  });

  test('(−) the title twice, quoted above the dialog or far above it, or inside it: `layout`, nothing is read (the dialog is still a dialog on screen)', () => {
    for (const above of [['\u23fa I saw this:', `  ${SWITCH_TITLE}`, ''], [`  ${SWITCH_TITLE}`, ...Array(20).fill('\u23fa filler'), '']]) {
      const s = switchScreen({ above });
      assert.equal(dialogOnScreen(s.rows), true);
      assert.deepEqual(read(s.rows), { unreadable: 'layout', kind: null });
    }
    const inside = switchParts();
    inside.lead = [`  ${SWITCH_TITLE}`];
    assert.deepEqual(read(switchScreen({}, 1, inside).rows), { unreadable: 'layout', kind: null });
    const status = switchScreen({ status: [SWITCH_TITLE] });
    assert.equal(dialogOnScreen(status.rows), true);
    assert.deepEqual(read(status.rows), { unreadable: 'layout', kind: null }, 'the title in the status line under the box counts: it is anywhere on screen');
  });

  test('(−) the title quoted above an idle box is no dialog: the box, the mode and the draft read as on any idle screen', () => {
    const idle = boxRows({ cols: COLS, lines: ['hello'] });
    const quoted = [[span('\u23fa I saw this dialog:')], [span(`  ${SWITCH_TITLE}`)], [span('\u23fa Anyway, done.')], []];
    const seen = { ...idle, rows: [...quoted, ...idle.rows], cursor: { ...idle.cursor, y: idle.cursor.y + quoted.length } };
    assert.equal(dialogOnScreen(seen.rows), false);
    assert.equal(read(seen.rows), null);
    assert.equal(modeFromRows(seen.rows), 'auto');
    assert.equal(readDraft(seen).text, 'hello');
    assert.equal(dialogCapture(seen.rows, COLS), null);
  });

  test('(−) the whole dialog quoted as the last rows of a message above an idle box, with no rule row over the title, is a dialog on screen that is not read (layout): every other reader fails closed', () => {
    const idle = boxRows({ cols: COLS, lines: [''] });
    const s = switchParts();
    delete s.top;
    delete s.above;
    const quoted = [[span('\u23fa The dialog reads:')], [], ...rowsFrom(s)];
    const seen = { ...idle, rows: [...quoted, ...idle.rows], cursor: { ...idle.cursor, y: idle.cursor.y + quoted.length } };
    assert.equal(dialogOnScreen(seen.rows), true, 'a Send Enter must not go out because a rule row is missing');
    assert.deepEqual(read(seen.rows), { unreadable: 'layout', kind: null });
    assert.equal(modeFromRows(seen.rows), 'unknown');
    assert.equal(readDraft(seen), null);
  });

  test('(−) a missing title or footer, or another footer, is no dialog to nika: nothing is read, as before', () => {
    for (const key of ['title', 'footer']) {
      const s = switchScreen({}, 1, without(key));
      assert.equal(dialogOnScreen(s.rows), false, `no ${key}`);
      assert.equal(read(s.rows), null, `no ${key}`);
      assert.equal(dialogCapture(s.rows, COLS), null, `no ${key}`);
    }
    for (const footer of ['Enter to confirm \u00b7 Esc to go back', 'Enter to select \u00b7 Esc to cancel', 'Enter to confirm', 'Esc to cancel']) {
      const parts = switchParts();
      parts.footer = [`  ${footer}`];
      const s = switchScreen({}, 1, parts);
      assert.equal(dialogOnScreen(s.rows), false, footer);
      assert.equal(read(s.rows), null, footer);
    }
  });

  test('(−) no plain rule row directly over the title (none, a dashed row, a text row, a rule with a label): the dialog is on screen and not read (layout), never missed', () => {
    const dashed = switchParts();
    dashed.top = [[span('\u254c'.repeat(COLS))]];
    const text = switchParts();
    text.top = [['  Claude says hello']];
    const labelled = switchParts();
    labelled.top = [[span(`\u2500\u2500 name ${'\u2500'.repeat(COLS - 8)}`)]];
    for (const [name, parts] of [['none', without('top')], ['dashed', dashed], ['text', text], ['labelled', labelled]]) {
      const s = switchScreen({}, 1, parts);
      assert.equal(dialogOnScreen(s.rows), true, name);
      assert.deepEqual(read(s.rows), { unreadable: 'layout', kind: null }, name);
      assert.deepEqual(dialogCapture(s.rows, COLS), { state: 'unreadable', kind: null, reason: 'layout' }, name);
      assert.equal(modeFromRows(s.rows), 'unknown', name);
      assert.equal(readDraft(s), null, name);
    }
  });

  test('(−) a bidi override, a C1 control and a zero-width character in a paragraph or a label are removed by clean() (rule 9), in the step and in the capture', () => {
    const parts = switchParts();
    parts.lead = ['  Your next response will be slow\u202eer and\u0085use more\u200btokens'];
    parts.sentence = ['  Switching to model-alpha means the hist\u202eory is re\u200b-read\u0085again.'];
    parts.opts = [`  ${ptr(true)} 1. Yes, switch to mod\u202eel\u200b-alpha`, `    2. No, go\u0085back`];
    const s = switchScreen({}, 1, parts);
    const S = read(s.rows);
    assert.deepEqual(S.planRows, ['Your next response will be slow er and use more tokens', 'Switching to model-alpha means the hist ory is re -read again.'], 'each of the three becomes one space');
    assert.deepEqual(S.options.map((o) => o.label), ['Yes, switch to mod el -alpha', 'No, go back']);
    const cap = dialogCapture(s.rows, COLS);
    assert.deepEqual(cap.paragraphs, S.planRows);
    assert.deepEqual(cap.options.map((o) => o.label), S.options.map((o) => o.label));
    for (const t of [...cap.paragraphs, ...cap.options.map((o) => o.label)]) assert.doesNotMatch(t, /[\u202e\u0085\u200b]/);
  });

  test('(+) the title is part of the sig (SF3): the same screen gives the same sig twice, and the step without its title gives another', () => {
    const S = read(switchScreen().rows);
    assert.equal(S.title, SWITCH_TITLE);
    assert.equal(sigOf(read(switchScreen().rows)), sigOf(S), 'two reads of the same screen');
    assert.notEqual(sigOf({ ...S, title: undefined }), sigOf(S), 'the title is in the identity');
    assert.notEqual(sigOf({ ...S, title: 'Switch models?' }), sigOf(S), 'another title is another step');
  });

  test('(+) the title may sit up to 24 non-blank rows above the footer (a narrow pane, a long model name); one more and it is not recognised (the stated limit)', () => {
    const lead = (n) => { const p = switchParts(); p.lead = Array(n).fill('  filler row'); return p; };
    const edge = switchScreen({}, 1, lead(20));
    assert.equal(dialogOnScreen(edge.rows), true);
    assert.equal(read(edge.rows).title, SWITCH_TITLE);
    const past = switchScreen({}, 1, lead(21));
    assert.equal(dialogOnScreen(past.rows), false, 'beyond the span: not recognised');
    const narrow = switchScreen({ cols: 24, model: 'model-alpha-with-a-long-name' });
    const nonBlank = narrow.rows.map((r) => text(r)).filter((t) => t.trim() !== '');
    const title = nonBlank.findIndex((t) => t.trim() === SWITCH_TITLE);
    const foot = nonBlank.findIndex((t) => t.trim() === SWITCH_FOOT);
    assert.ok(foot - title > 12, `the control needs more than 12 rows (it has ${foot - title})`);
    assert.equal(dialogOnScreen(narrow.rows), true);
    assert.equal(read(narrow.rows).title, SWITCH_TITLE);
  });

  test('(−) the stated limits of recognition: up to three status rows under the box are fine, four or more are not (the nudge\'s own anchor); such a screen reads as an idle box', () => {
    for (const [n, shown] of [[0, true], [1, true], [2, true], [3, true], [4, false], [5, false]]) {
      const s = switchScreen({ status: Array.from({ length: n }, (_, i) => `status ${i}`) });
      assert.equal(dialogOnScreen(s.rows), shown, `${n} status rows`);
      assert.equal(modeFromRows(s.rows) === 'unknown', shown, `${n} status rows: the mode reads unknown only when the dialog is seen`);
    }
  });

  test('(−) a mode line that says bypass permissions on: the step reads and carries bypass, so the route answers only Decline (the buttons are never live in such a session)', () => {
    const s = switchScreen({ mode: '  \u23f5\u23f5 bypass permissions on (shift+tab to cycle)' });
    const d = read(s.rows);
    assert.equal(d.title, SWITCH_TITLE);
    assert.equal(d.bypass, true);
    assert.equal(dialogCapture(s.rows, COLS).bypass, true);
    assert.equal(read(switchScreen().rows).bypass, false, 'control: the auto mode line');
  });

  test('(−) a bypass mention in the option, the sentence or the rows above is a ready step with bypass set (the route refuses to answer it)', () => {
    const inOption = switchScreen({ model: 'bypass-model' });
    assert.equal(read(inOption.rows).bypass, true);
    assert.equal(dialogCapture(inOption.rows, COLS).bypass, true);
    const inLead = switchParts();
    inLead.lead = ['  Your next response will bypass the usual checks'];
    assert.equal(read(switchScreen({}, 1, inLead).rows).bypass, true);
    assert.equal(read(switchScreen({ above: ['\u23fa Mode: bypass permissions on', ''] }).rows).bypass, true, 'the window of rows above counts as everywhere else');
    assert.equal(read(switchScreen().rows).bypass, false, 'control');
  });

  test('(−) a cut or too wide row is `wide`, an ellipsis is `clipped`, a pane under 20 columns is `wide`', () => {
    const wide = switchParts();
    wide.opts = [`  \u276f 1. Yes, switch to ${'m'.repeat(COLS)}`.slice(0, COLS), wide.opts[1]];
    assert.equal(width(text(lineOf(wide.opts[0]))), COLS);
    assert.deepEqual(read(switchScreen({}, 1, wide).rows), { unreadable: 'wide', kind: null });
    const clipped = switchParts();
    clipped.opts = ['  \u276f 1. Yes, switch to model-al\u2026', clipped.opts[1]];
    assert.deepEqual(read(switchScreen({}, 1, clipped).rows), { unreadable: 'clipped', kind: null });
    assert.deepEqual(read(switchScreen().rows, 19), { unreadable: 'wide', kind: null });
    const lastRow = switchParts();
    lastRow.sentence = [`  ${'w'.repeat(COLS - 2)}`];
    assert.deepEqual(read(switchScreen({}, 1, lastRow).rows), { unreadable: 'wide', kind: null }, 'the last row of a paragraph as wide as the pane may be cut');
    const wrapped = switchParts();
    wrapped.sentence = [`  ${'w'.repeat(COLS - 2)}`, '  rest of it'];
    assert.equal(read(switchScreen({}, 1, wrapped).rows).unreadable, undefined, 'a full row that the next row continues was wrapped, not cut');
  });

  test('(−) a row under an option (a wrapped label, a description) is `wide`; any other row between the options and the footer, a blank row between the options: `layout`', () => {
    const under = switchParts();
    under.opts = [...under.opts, '      because the reasons'];
    assert.deepEqual(read(switchScreen({}, 1, under).rows), { unreadable: 'wide', kind: null });
    const apart = switchParts();
    apart.gap3 = ['', '  Some other row', ''];
    assert.deepEqual(read(switchScreen({}, 1, apart).rows), { unreadable: 'layout', kind: null });
    const between = switchParts();
    between.opts = [between.opts[0], '', between.opts[1]];
    assert.deepEqual(read(switchScreen({}, 1, between).rows), { unreadable: 'layout', kind: null });
    const ragged = switchParts();
    ragged.opts = [ragged.opts[0], ragged.opts[1].replace(/^ {2}/, '    ')];
    assert.deepEqual(read(switchScreen({}, 1, ragged).rows), { unreadable: 'layout', kind: null }, 'the two option rows start at one column');
  });

  test('(−) not two paragraphs, equal labels or two pointers: `layout`; a pointer on neither option still reads, with no focus', () => {
    const one = switchParts();
    one.gap1 = [];
    assert.deepEqual(read(switchScreen({}, 1, one).rows), { unreadable: 'layout', kind: null }, 'one paragraph');
    const three = switchParts();
    three.gap2 = ['', '  And a third paragraph', ''];
    assert.deepEqual(read(switchScreen({}, 1, three).rows), { unreadable: 'layout', kind: null }, 'three paragraphs');
    const noGap = switchParts();
    noGap.gap2 = [];
    assert.deepEqual(read(switchScreen({}, 1, noGap).rows), { unreadable: 'layout', kind: null }, 'no blank row above the options');
    const same = switchParts();
    same.opts = ['  \u276f 1. Yes', '    2. Yes'];
    assert.deepEqual(read(switchScreen({}, 1, same).rows), { unreadable: 'layout', kind: null });
    const both = switchParts();
    both.opts = ['  \u276f 1. Yes, switch to model-alpha', '  \u276f 2. No, go back'];
    assert.deepEqual(read(switchScreen({}, 1, both).rows), { unreadable: 'layout', kind: null });
    const none = switchParts();
    none.opts = ['    1. Yes, switch to model-alpha', '    2. No, go back'];
    assert.equal(read(switchScreen({}, 1, none).rows).focus, null);
  });

  test('(−) the footer of the nudge with the nudge\'s title is still the nudge: the model variant does not take it', () => {
    const s = switchParts();
    s.title = [[span('  Teach auto mode about your environment?', { b: true })]];
    const rows = switchScreen({}, 1, s).rows;
    assert.deepEqual(read(rows), { unreadable: 'layout', kind: null });
    assert.equal(dialogCapture(rows, COLS).state, 'unreadable');
  });

  test('(−) src/mode.js and src/dialog.js stay ASCII after the R8 additions', () => {
    for (const f of ['../src/mode.js', '../src/dialog.js']) assert.equal(/[^\x00-\x7f]/.test(fs.readFileSync(new URL(f, import.meta.url), 'utf8')), false, f);
  });
});

// ---- R8B (0.6.0): "Switch model?" as Claude 2.1.337 draws it on the picker path: IN PLACE of the input box ------------------------------------------
// The footer is the screen's last row (no input box, no mode line under it) and the rule row over the title is made of U+2594 (upper one eighth block).
// At 16 rows option 2 is not drawn. Synthetic words only (the same fixtures as R8, minus everything under the footer).
const EIGHTH = '\u2594';
const texts = (rows) => rows.map(text);
function inPlaceParts(o = {}) {
  const { cols = COLS, glyph = EIGHTH, opt2 = true } = o;
  const parts = switchParts(o);
  parts.top = [[span(glyph.repeat(cols), ACC)]];
  if (!opt2) parts.opts = [parts.opts[0]]; // a 16-row pane: option 2 is not drawn, the blank row under option 1 stays
  return parts;
}
/** A capture { rows, cursor, cols }: the parts and nothing under the footer (`shape.trail` adds blank rows). */
function inPlaceScreen(o = {}, parts = inPlaceParts(o), shape = {}) {
  const rows = rowsFrom(parts, shape);
  return { rows, cursor: { x: 0, y: rows.length - 1 }, cols: o.cols ?? COLS };
}
const rowOf = (rows, wanted) => rowAt(rows, (t) => t.trim() === wanted);

describe('R8B: "Switch model?" drawn in place of the input box (the footer is the last row)', () => {
  test('(+) the 24-row shape reads as the plan variant with the title and two options, and every other reader fails closed on it', () => {
    const s = inPlaceScreen();
    const S = read(s.rows);
    assert.equal(S.unreadable, undefined);
    assert.equal(S.kind, 'plan');
    assert.equal(S.at, 'plan');
    assert.equal(S.title, SWITCH_TITLE);
    assert.deepEqual(S.options, [{ n: 1, label: 'Yes, switch to model-alpha', text: false }, { n: 2, label: 'No, go back', text: false }]);
    assert.equal(S.textRow, null);
    assert.equal(S.focus, 1);
    assert.equal(S.bypass, false);
    assert.deepEqual(S.planRows, [SWITCH_LEAD, switchSentence()], 'one string per paragraph');
    assert.equal(S.top, rowAt(s.rows, (t) => t === EIGHTH.repeat(COLS)), 'the U+2594 rule over the title');
    const title = rowOf(s.rows, SWITCH_TITLE);
    const foot = rowOf(s.rows, SWITCH_FOOT);
    assert.equal(foot, s.rows.length - 1, 'the footer is the last row of the screen');
    assert.deepEqual(modelDialogAt(texts(s.rows)), { foot, title, rule: title - 1 });
    assert.equal(footerEnd(texts(s.rows)), foot);
    assert.equal(nudgeFooterAt(texts(s.rows)), -1, 'it is no nudge');
    assert.equal(dialogOnScreen(s.rows), true);
    assert.equal(modeFromRows(s.rows), 'unknown');
    assert.equal(readDraft(s), null, 'no input box');
    assert.equal(parseDraft(s.rows, s.cursor, s.cols), null);
    assert.equal(promptFromRows(s.rows), null, 'no permission prompt: the prompt road never answers it');
    assert.equal(lastNonBlank(s.rows, 1)[0].trim(), SWITCH_FOOT);
    const cap = dialogCapture(s.rows, COLS);
    assert.equal(cap.state, 'ready');
    assert.equal(cap.kind, 'plan');
    assert.equal(cap.title, SWITCH_TITLE);
    assert.deepEqual(cap.options.map((o) => [o.n, o.label]), [[1, 'Yes, switch to model-alpha'], [2, 'No, go back']]);
    assert.equal(cap.sig, sigOf(S));
  });

  test('(+) the highlighted option 1 and the highlighted option 2 both read, and the sig does not move with the focus', () => {
    const one = read(inPlaceScreen({ focus: 1 }).rows);
    const two = read(inPlaceScreen({ focus: 2 }).rows);
    assert.equal(one.focus, 1);
    assert.equal(two.focus, 2);
    assert.equal(sigOf(one), sigOf(two));
    assert.equal(one.options.length, 2);
    assert.equal(two.options.length, 2);
  });

  test('(+) a rule row of U+2500 over the title reads as well, and a taller pane (blank rows under the footer) changes nothing', () => {
    const plain = inPlaceScreen({ glyph: '\u2500' });
    const S = read(plain.rows);
    assert.equal(S.unreadable, undefined);
    assert.equal(S.title, SWITCH_TITLE);
    assert.equal(S.options.length, 2);
    assert.equal(S.top, rowAt(plain.rows, (t) => t === '\u2500'.repeat(COLS)));
    const tall = inPlaceScreen({}, undefined, { trail: 4 });
    assert.equal(read(tall.rows).unreadable, undefined);
    assert.equal(modelDialogAt(texts(tall.rows)).foot, rowOf(tall.rows, SWITCH_FOOT), 'the footer is the last NON-BLANK row');
    assert.equal(footerEnd(texts(tall.rows)), rowOf(tall.rows, SWITCH_FOOT));
  });

  test('(+) a rule row of U+2594 over the old shape (the box and the mode line under the footer) reads as well', () => {
    const parts = switchParts();
    parts.top = [[span(EIGHTH.repeat(COLS), ACC)]];
    const s = switchScreen({}, 1, parts);
    const S = read(s.rows);
    assert.equal(S.unreadable, undefined);
    assert.equal(S.title, SWITCH_TITLE);
    assert.equal(S.options.length, 2);
    assert.equal(S.top, rowAt(s.rows, (t) => t === EIGHTH.repeat(COLS)));
    assert.ok(modelDialogAt(texts(s.rows)).foot < s.rows.length - 1, 'anchored by the box, not by the last row');
  });

  test('(+) at the live pane width (111 columns, the sentence on two rows) and at 70 and 45 columns it reads, with the same sig', () => {
    const sigs = new Set();
    for (const cols of [111, 70, 45]) {
      const s = inPlaceScreen({ cols });
      const S = read(s.rows, cols);
      assert.equal(S.unreadable, undefined, `${cols} columns`);
      assert.deepEqual(S.planRows, [SWITCH_LEAD, switchSentence()], `${cols} columns`);
      assert.equal(S.options.length, 2, `${cols} columns`);
      sigs.add(sigOf(S));
    }
    assert.equal(sigs.size, 1, 'the sig is over the text, not the wrapping');
    assert.ok(inPlaceParts({ cols: 111 }).sentence.length >= 2, 'the live width wraps the sentence');
  });

  test('(+) at 16 rows option 2 is not drawn: the dialog is on screen (modelDialogAt is not null) and unreadable (`numbers`); the card keeps its Terminal-only note', () => {
    const s = inPlaceScreen({ opt2: false });
    const m = modelDialogAt(texts(s.rows));
    assert.notEqual(m, null, 'a dialog on screen, never invisible');
    assert.equal(m.foot, s.rows.length - 1);
    assert.equal(dialogOnScreen(s.rows), true);
    assert.deepEqual(read(s.rows), { unreadable: 'numbers', kind: null });
    assert.deepEqual(dialogCapture(s.rows, COLS), { state: 'unreadable', kind: null, reason: 'numbers' });
    assert.equal(modeFromRows(s.rows), 'unknown');
    assert.equal(readDraft(s), null);
    assert.equal(lastNonBlank(s.rows, 1)[0].trim(), SWITCH_FOOT);
  });

  test('(+) the old shape (the box and the mode line under the footer) is anchored as before: the footer is the row above the box, not the last row', () => {
    const s = switchScreen();
    const m = modelDialogAt(texts(s.rows));
    assert.equal(m.foot, rowOf(s.rows, SWITCH_FOOT));
    assert.ok(m.foot < s.rows.length - 1);
    assert.equal(read(s.rows).options.length, 2);
  });

  test('(−) no title, or another footer, or none: not a dialog to nika (null), as before', () => {
    const noTitle = inPlaceParts();
    delete noTitle.title;
    const noFooter = inPlaceParts();
    delete noFooter.footer;
    const cases = [['no title', noTitle], ['no footer', noFooter]];
    for (const footer of ['Enter to confirm \u00b7 Esc to go back', 'Enter to select \u00b7 Esc to cancel', 'Enter to confirm', 'Esc to cancel', `${SWITCH_FOOT} now`, `x ${SWITCH_FOOT}`]) {
      const parts = inPlaceParts();
      parts.footer = [`  ${footer}`];
      cases.push([footer, parts]);
    }
    for (const [name, parts] of cases) {
      const s = inPlaceScreen({}, parts);
      assert.equal(modelDialogAt(texts(s.rows)), null, name);
      assert.equal(dialogOnScreen(s.rows), false, name);
      assert.equal(read(s.rows), null, name);
      assert.equal(dialogCapture(s.rows, COLS), null, name);
    }
  });

  test('(−) the title twice (quoted above, far above, or inside the dialog) is a dialog on screen that is not read (`layout`)', () => {
    for (const above of [['\u23fa I saw this:', `  ${SWITCH_TITLE}`, ''], [`  ${SWITCH_TITLE}`, ...Array(20).fill('\u23fa filler'), '']]) {
      const s = inPlaceScreen({ above });
      assert.equal(dialogOnScreen(s.rows), true);
      assert.deepEqual(read(s.rows), { unreadable: 'layout', kind: null });
    }
    const inside = inPlaceParts();
    inside.lead = [`  ${SWITCH_TITLE}`];
    assert.deepEqual(read(inPlaceScreen({}, inside).rows), { unreadable: 'layout', kind: null });
  });

  test('(−) ANY row under the footer (text, a mode line, a rule row, a box with no mode line, a subagent list) makes it no dialog: the footer must be the last non-blank row', () => {
    const under = {
      text: ['  some text under it'],
      'mode line': ['  \u23f5\u23f5 auto mode on (shift+tab to cycle)'],
      'rule row': [[span('\u2500'.repeat(COLS), DIM)]],
      'box without a mode line': [[span('\u2500'.repeat(COLS), DIM)], '\u276f', [span('\u2500'.repeat(COLS), DIM)]],
      'blank rows, then text': ['', '', '  later text'],
    };
    for (const [name, rows] of Object.entries(under)) {
      const s = inPlaceScreen({}, { ...inPlaceParts(), under: rows });
      assert.equal(modelDialogAt(texts(s.rows)), null, name);
      assert.equal(dialogOnScreen(s.rows), false, name);
      assert.equal(read(s.rows), null, name);
    }
    const list = [...inPlaceScreen().rows, ...subagentRows({ agents: 2 })];
    assert.equal(modelDialogAt(texts(list)), null, 'subagent list');
    assert.equal(dialogOnScreen(list), false, 'subagent list');
  });

  test('(−) the title more than 24 non-blank rows above the footer is not recognised (MODEL_SPAN), 24 is', () => {
    const lead = (n) => { const p = inPlaceParts(); p.lead = Array(n).fill('  filler row'); return p; };
    const edge = inPlaceScreen({}, lead(20));
    assert.equal(dialogOnScreen(edge.rows), true);
    assert.equal(read(edge.rows).title, SWITCH_TITLE);
    const past = inPlaceScreen({}, lead(21));
    assert.equal(modelDialogAt(texts(past.rows)), null);
    assert.equal(dialogOnScreen(past.rows), false);
  });

  test('(−) a rule row that is neither all U+2500 nor all U+2594 (mixed, one glyph, another glyph, a label, none) is a dialog on screen that is not read (`layout`)', () => {
    const rules = {
      mixed: EIGHTH.repeat(10) + '\u2500'.repeat(COLS - 10),
      'one eighth glyph': EIGHTH,
      'one line glyph': '\u2500',
      'another block': '\u2581'.repeat(COLS),
      dashed: '\u254c'.repeat(COLS),
      labelled: `\u2500\u2500 name ${'\u2500'.repeat(COLS - 8)}`,
    };
    for (const [name, row] of Object.entries(rules)) {
      const parts = inPlaceParts();
      parts.top = [[span(row)]];
      const s = inPlaceScreen({}, parts);
      const m = modelDialogAt(texts(s.rows));
      assert.notEqual(m, null, name);
      assert.equal(m.rule, -1, name);
      assert.equal(dialogOnScreen(s.rows), true, name);
      assert.deepEqual(read(s.rows), { unreadable: 'layout', kind: null }, name);
      assert.deepEqual(dialogCapture(s.rows, COLS), { state: 'unreadable', kind: null, reason: 'layout' }, name);
    }
    const none = inPlaceParts();
    delete none.top;
    assert.deepEqual(read(inPlaceScreen({}, none).rows), { unreadable: 'layout', kind: null }, 'none');
  });

  test('(−) a bypass mention in the dialog rows is a ready step with bypass set (the route answers only Decline), as for the old shape', () => {
    const s = inPlaceScreen({ model: 'bypass-model' });
    assert.equal(read(s.rows).bypass, true);
    assert.equal(dialogCapture(s.rows, COLS).bypass, true);
    assert.equal(read(inPlaceScreen().rows).bypass, false, 'control');
  });

  test('(−) the nudge\'s title with the footer as the last row is still not the nudge, and is no "Switch model?"', () => {
    const parts = inPlaceParts();
    parts.title = [[span('  Teach auto mode about your environment?', { b: true })]];
    const s = inPlaceScreen({}, parts);
    assert.equal(nudgeFooterAt(texts(s.rows)), -1, 'nudgeFooterAt keeps its box-above anchor');
    assert.equal(modelDialogAt(texts(s.rows)), null);
    assert.equal(read(s.rows)?.title, undefined);
    const nudge = nudgeScreen();
    assert.ok(nudgeFooterAt(texts(nudge.rows)) >= 0, 'control: the real nudge, with its box under it, is still the nudge');
    assert.equal(modelDialogAt(texts(nudge.rows)), null);
  });
});
