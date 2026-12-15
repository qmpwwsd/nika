// Copy from the live terminal view (0.6.0, REQ7): the pure text builder and the selection mapping of public/mirror-render.js,
// the selection hold, and the parts of public/session.js that wire them. The browser itself (a real mouse, a real clipboard)
// is exercised by hand. Fixtures are synthetic.
import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
import * as MR from '../public/mirror-render.js';
import { noteView, heldSay, scrolledSay } from '../public/scroll.js';
import { cutAt } from '../public/draft-sync.js';
import { cropOf, INPUT_TEXT, CROP_TEXT } from '../public/crop.js';
import { composerKey } from '../public/quick-actions.js';

const PUBLIC = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public');
const read = (f) => fs.readFileSync(path.join(PUBLIC, f), 'utf8');
const SRC = read('session.js');
const CSS = read('session.css').replace(/\/\*[\s\S]*?\*\//g, '');
const fnOf = (head) => {
  const at = SRC.indexOf(head);
  assert.ok(at >= 0, head);
  return SRC.slice(at, SRC.indexOf('\n}\n', at) + 2);
};
const run = (heads, name, ctx) => vm.runInNewContext(`${heads.map(fnOf).join('\n')}; ${name}`, ctx);

// ---- the text builder ----------------------------------------------------------------------------------------------

const COLS = 60;
const pad = (t) => t.padEnd(COLS);
const all = (rows, cols = COLS) => MR.copyText(rows, { row: 0, col: 0 }, { row: rows.length - 1, col: rows.at(-1).length }, cols);

/** Rows as a transcript wraps them in this model: words broken at `width`, every later row under `hang` spaces. */
function wrapped(head, text, hang, width = COLS - 1) {
  const out = [];
  let cur = head;
  let first = true;
  for (const word of text.split(' ')) {
    const add = first ? word : ` ${word}`;
    if (!first && cur.length + add.length > width) {
      out.push(cur);
      cur = `${' '.repeat(hang)}${word}`;
    } else cur += add;
    first = false;
  }
  out.push(cur);
  return out;
}
const SENTENCE = 'the view draws one block for every row of the pane and rebuilds only the rows that changed since the last poll of the server behind it';

describe('copyText: clean rows', () => {
  test('(+) pad spaces are dropped; indentation and blank rows are kept', () => {
    const rows = ['\u23fa Design', '', '  - One short item.', '', '    indented line', '  The end.'].map(pad);
    assert.equal(all(rows), '\u23fa Design\n\n  - One short item.\n\n    indented line\n  The end.');
  });

  test('(+) a selection that starts and ends inside rows takes those parts only', () => {
    const rows = ['first row here', 'second row here'].map(pad);
    assert.equal(MR.copyText(rows, { row: 0, col: 6 }, { row: 1, col: 6 }, COLS), 'row here\nsecond');
  });

  test('(-) a slice that ends inside a row keeps the spaces it holds: only a row\'s pad is dropped', () => {
    const rows = [pad('alpha  beta')];
    assert.equal(MR.copyText(rows, { row: 0, col: 0 }, { row: 0, col: 7 }, COLS), 'alpha  ');
    assert.equal(MR.copyText(rows, { row: 0, col: 0 }, { row: 0, col: 30 }, COLS), 'alpha  beta', 'an end inside the pad is the row\'s end');
  });
});

describe('copyText: wrapped rows are joined only when it is sure', () => {
  test('(+) a wrapped list item comes out as one line, with its marker and indent', () => {
    const rows = wrapped('  - Rows: ', SENTENCE, 4).map(pad);
    assert.ok(rows.length >= 3, 'the fixture wraps twice');
    assert.equal(all(rows), `  - Rows: ${SENTENCE}`);
  });

  test('(+) a wrapped paragraph under Claude\'s mark, then a blank row and a second wrapped item', () => {
    const rows = [...wrapped('\u23fa ', SENTENCE, 2), '', ...wrapped('  1. ', SENTENCE, 5)].map(pad);
    assert.equal(all(rows), `\u23fa ${SENTENCE}\n\n  1. ${SENTENCE}`);
  });

  test('(+) the join is decided on whole rows: a selection that starts in the middle of the first row still joins', () => {
    const rows = wrapped('  - Rows: ', SENTENCE, 4).map(pad);
    const end = { row: rows.length - 1, col: COLS };
    assert.equal(MR.copyText(rows, { row: 0, col: 10 }, end, COLS), SENTENCE);
    const second = MR.copyText(rows, { row: 1, col: 0 }, end, COLS);
    assert.equal(second.split('\n').length, 1, 'rows under a head that is above the selection are still known to continue it');
  });

  const full = `  - ${'abc '.repeat(13)}ab`; // 58 of 60 cells: a word of two or more would not have fitted behind it
  const stays = (name, rows) => test(`(-) ${name}`, () => {
    assert.equal(all(rows.map(pad)), rows.map((r) => r.trimEnd()).join('\n'));
  });
  stays('a hard line break: the next word would have fitted', ['  - a short row', '    and its second line']);
  stays('a row that ends short of the width', [`  - ${'abc '.repeat(8)}`.trimEnd(), '    more text']);
  stays('a row at the same indent', [`  ${'abc '.repeat(14)}`.trimEnd(), '  next paragraph line']);
  stays('a new list item, also a deeper one', [full, '    - nested item', '  - next item', `${full}`, '      2. numbered', '      a) lettered']);
  stays('a blank row', [full, '', '    after the blank row']);
  stays('code-block lines', ['  if (alpha(beta) && gamma(delta) && epsilon(zeta) && e) {', '      return;', '  }']);
  stays('a code line that ends in an opening bracket', ['  const everything = await collectEveryThingThereIsToKnow(', '    first,', '  );']);
  stays('a table', [
    '  \u250c\u2500\u2500\u2500\u252c\u2500\u2500\u2500\u2510', `  \u2502 ${'a '.repeat(24)}\u2502 b \u2502`, '    \u2502 more \u2502', `  | ${'name '.repeat(10)} |`, '    | value |',
  ]);
  stays('the first line of a tool\'s output', [`  \u23bf  ${'out '.repeat(13)}put`, '     second line of output']);
  stays('a tool call line', [`\u23fa Bash(${'echo '.repeat(9)}done`, '      second line of the command']);
  stays('a word cut at the width (a long address) is not joined with a space', [`  see https://example.invalid/${'a'.repeat(29)}`, `    ${'b'.repeat(30)}`]);

  test('(-) with an unknown pane width nothing is joined', () => {
    const rows = wrapped('  - Rows: ', SENTENCE, 4);
    assert.equal(MR.copyText(rows, { row: 0, col: 0 }, { row: rows.length - 1, col: COLS }, 0), rows.join('\n'));
  });
});

// ---- a selection over the drawn rows -------------------------------------------------------------------------------

/** A small tree with document-order positions, enough for a Range: rows of text nodes inside #term-rows, a strip after it. */
function dom(rowRuns, stripText = 'Input box - mirrored below') {
  const el = (kids = [], tag = 'div') => ({
    nodeType: 1, tag, childNodes: kids, get children() { return this.childNodes.filter((k) => k.nodeType === 1); },
    get textContent() { return this.childNodes.map((k) => k.textContent).join(''); },
    contains(n) { return n === this || this.childNodes.some((k) => k.nodeType === 1 ? k.contains(n) : k === n); },
  });
  const text = (t) => ({ nodeType: 3, textContent: t, childNodes: [] });
  const rows = rowRuns.map((runs) => el(runs.map((t, i) => (i % 2 ? el([text(t)], 'span') : text(t)))));
  const box = el(rows);
  const strip = el([text(stripText)]);
  const term = el([box, strip]);
  const outside = el([text('history text')]);
  const body = el([outside, term]);
  let at = 0;
  const walk = (n) => { n.open = at; at += 1; n.childNodes.forEach(walk); n.close = at; at += 1; };
  walk(body);
  const point = (node, offset) => (node.nodeType === 3 ? node.open + (offset + 1) / 10_000 : (offset < node.childNodes.length ? node.childNodes[offset].open : node.close) - 0.5);
  const select = (startNode, startOffset, endNode, endOffset, { backwards = false } = {}) => {
    const start = point(startNode, startOffset);
    const end = point(endNode, endOffset);
    const range = {
      startContainer: startNode, startOffset, endContainer: endNode, endOffset,
      intersectsNode: (n) => n.open - 0.5 < end && n.close + 0.5 > start,
    };
    return {
      rangeCount: 1, isCollapsed: start === end, getRangeAt: () => range,
      anchorNode: backwards ? endNode : startNode, focusNode: backwards ? startNode : endNode,
    };
  };
  const t = (row, run = 0) => { const kid = rows[row].childNodes[run]; return kid.nodeType === 3 ? kid : kid.childNodes[0]; };
  return { box, rows, term, strip, outside, body, select, t };
}

describe('selectedText: what a selection holds of the mirror rows', () => {
  const ROWS = [[pad('first row')], ['second ', 'styled', ' row   '], [], [pad('  last row')]];

  test('(+) a selection from a text node to a text node inside a span, over a blank row', () => {
    const d = dom(ROWS);
    assert.equal(MR.selectedText(d.select(d.t(0), 6, d.t(3), 6), d.box, COLS), 'row\nsecond styled row\n\n  last');
    assert.equal(MR.selectedText(d.select(d.t(0), 0, d.t(1, 1), 3), d.box, COLS), 'first row\nsecond sty');
  });

  test('(+) endpoints on the elements themselves (a row, or the row container)', () => {
    const d = dom(ROWS);
    assert.equal(MR.selectedText(d.select(d.rows[1], 1, d.rows[1], 2), d.box, COLS), 'styled');
    assert.equal(MR.selectedText(d.select(d.box, 0, d.box, 2), d.box, COLS), 'first row\nsecond styled row', 'rows 0 and 1, no third line');
  });

  test('(+) an end outside the rows is clipped to them: the strip is never copied', () => {
    const d = dom(ROWS);
    assert.equal(MR.selectedText(d.select(d.t(3), 2, d.strip.childNodes[0], 5), d.box, COLS), 'last row');
    assert.equal(MR.selectedText(d.select(d.outside.childNodes[0], 3, d.t(0), 5), d.box, COLS), 'first');
  });

  test('(-) nothing of the rows: null for no selection, a collapsed one, one in the strip only', () => {
    const d = dom(ROWS);
    assert.equal(MR.selectedText(null, d.box, COLS), null);
    assert.equal(MR.selectedText({ rangeCount: 0 }, d.box, COLS), null);
    assert.equal(MR.selectedText(d.select(d.t(0), 3, d.t(0), 3), d.box, COLS), null);
    assert.equal(MR.selectedText(d.select(d.strip.childNodes[0], 0, d.strip.childNodes[0], 5), d.box, COLS), null);
  });
});

// ---- the copy handler (session.js) ---------------------------------------------------------------------------------

describe('the terminal\'s copy handler', () => {
  const copy = (pick) => {
    const d = dom([[pad('  - one')], [pad('  - two')]]);
    const log = { data: [], prevented: 0 };
    const ctx = {
      document: { getSelection: () => pick(d) }, selectedText: (...a) => MR.selectedText(...a), M: { cols: COLS, drawnCols: COLS },
      $: (id) => (id === 'term' ? d.term : d.box),
    };
    const e = { clipboardData: { setData: (type, value) => log.data.push([type, value]) }, preventDefault: () => { log.prevented += 1; } };
    run(['function copyEvent(e)'], 'copyEvent', ctx)(e);
    return log;
  };

  test('(+) sets text/plain from the rows, and nothing else', () => {
    const log = copy((d) => d.select(d.t(0), 0, d.t(1), COLS));
    assert.deepEqual(log.data, [['text/plain', '  - one\n  - two']]);
    assert.equal(log.prevented, 1);
  });

  test('(+) a selection dragged from the mirror down past it carries no strip text', () => {
    const log = copy((d) => d.select(d.t(1), 0, d.strip.childNodes[0], 4));
    assert.deepEqual(log.data, [['text/plain', '  - two']]);
  });

  test('(-) leaves the browser\'s copy alone: no selection, a collapsed one, one that started outside the terminal', () => {
    for (const pick of [() => null, (d) => d.select(d.t(0), 1, d.t(0), 1), (d) => d.select(d.outside.childNodes[0], 0, d.t(1), 3)]) {
      assert.deepEqual(copy(pick), { data: [], prevented: 0 });
    }
  });

  test('(+) wireTerminal puts it on the terminal', () => {
    assert.match(fnOf('function wireTerminal()'), /term\.addEventListener\('copy', copyEvent\);/);
  });

  test('(+) Ctrl+Shift+C builds the same text', async () => {
    const d = dom([[pad('  - one')], [pad('  - two')]]);
    const written = [];
    const ctx = {
      $: (id) => (id === 'term' ? d.term : d.box), document: { getSelection: () => d.select(d.t(0), 0, d.t(1), COLS) },
      selectedText: (...a) => MR.selectedText(...a), M: { cols: COLS, drawnCols: COLS },
      navigator: { clipboard: { writeText: async (t) => { written.push(t); } } }, say() {}, showProblem() {},
    };
    await run(['async function copySelection()'], 'copySelection', ctx)();
    assert.deepEqual(written, ['  - one\n  - two']);
  });
});

// ---- the hold: nothing is redrawn under a selection ----------------------------------------------------------------

const target = () => {
  const on = {};
  return { on, addEventListener: (type, fn) => { (on[type] ??= []).push(fn); }, fire(type, e = {}) { for (const fn of on[type] ?? []) fn(e); } };
};

describe('createMirrorHold', () => {
  const rig = () => {
    const inside = { id: 'inside' };
    const sel = { rangeCount: 0, isCollapsed: true, anchorNode: null, focusNode: null, removeAllRanges() { Object.assign(this, { rangeCount: 0, isCollapsed: true, anchorNode: null, focusNode: null }); } };
    const doc = Object.assign(target(), { getSelection: () => sel });
    const win = target();
    const box = Object.assign(target(), { contains: (n) => n === inside });
    const seen = [];
    const hold = MR.createMirrorHold({ doc, win, box, changed: () => seen.push([hold.held(), hold.picked()]) });
    const pick = (anchorNode, focusNode = anchorNode) => { Object.assign(sel, { rangeCount: 1, isCollapsed: false, anchorNode, focusNode }); doc.fire('selectionchange'); };
    return { hold, doc, win, box, sel, inside, seen, pick };
  };

  test('(+) a drag holds from the mouse press to the release', () => {
    const r = rig();
    assert.deepEqual([r.hold.held(), r.hold.picked()], [false, false]);
    r.box.fire('mousedown', { button: 0 });
    assert.deepEqual(r.seen.at(-1), [true, false]);
    r.doc.fire('mouseup');
    assert.deepEqual(r.seen.at(-1), [false, false]);
  });

  test('(+) a selection in the rows holds until it is gone', () => {
    const r = rig();
    r.box.fire('mousedown', { button: 0 });
    r.pick(r.inside);
    r.doc.fire('mouseup');
    assert.deepEqual([r.hold.held(), r.hold.picked()], [true, true]);
    r.sel.removeAllRanges();
    r.doc.fire('selectionchange');
    assert.deepEqual(r.seen.at(-1), [false, false]);
  });

  test('(+) release() drops the selection and says so', () => {
    const r = rig();
    r.box.fire('mousedown', { button: 0 });
    r.pick(r.inside);
    r.hold.release();
    assert.equal(r.sel.rangeCount, 0);
    assert.deepEqual(r.seen.at(-1), [false, false]);
  });

  test('(-) a right press, or a selection somewhere else, holds nothing', () => {
    const r = rig();
    r.box.fire('mousedown', { button: 2 });
    r.pick({ id: 'history' });
    assert.deepEqual([r.hold.held(), r.hold.picked()], [false, false]);
  });

  test('(-) a drag cannot stick: the window losing focus or a drag of the selected text ends it', () => {
    for (const end of [(r) => r.win.fire('blur'), (r) => r.doc.fire('dragend')]) {
      const r = rig();
      r.box.fire('mousedown', { button: 0 });
      end(r);
      assert.equal(r.hold.held(), false);
    }
  });
});

describe('session.js under a hold', () => {
  const DRAW = ['function drawMirror()', 'function cropFor(body, cut)', 'function paintStrip(kind)'];
  const BODY = { cols: 80, rows: Array.from({ length: 12 }, (_, i) => [{ t: `row ${i}`, s: {} }]), cursor: { x: 2, y: 10, visible: true } };
  const draw = ({ held, M = {} }) => {
    const out = { drawn: 0, term: { scrollTop: 123, scrollHeight: 500 }, strip: { hidden: true } };
    const ctx = {
      M: { body: BODY, draft: null, frozen: false, cut: null, crop: null, stripKind: null, sel: { held: () => held }, stale: false, ...M },
      P: { on: false }, W: { pane: 'ok', dialog: null }, panelNow: () => null, cropOf, renderLayout() {}, INPUT_TEXT, CROP_TEXT,
      cutAt, cutCursor: MR.cutCursor, toRenderModel: MR.toRenderModel, applyMirror: () => { out.drawn += 1; },
      $: (id) => (id === 'term-cut' ? out.strip : id === 'term' ? out.term : id),
    };
    run(DRAW, 'drawMirror', ctx)();
    return { ...out, M: ctx.M };
  };

  test('(+) no row is rebuilt and the view is not moved; the draw is owed', () => {
    const r = draw({ held: true });
    assert.deepEqual([r.drawn, r.term.scrollTop, r.M.stale], [0, 123, true]);
  });

  test('(-) with no hold the rows are drawn and pinned as before, and the width drawn is kept for the copy', () => {
    const r = draw({ held: false });
    assert.deepEqual([r.drawn, r.term.scrollTop, r.M.stale, r.M.drawnCols], [1, 500, false, 80]);
  });

  test('(+) a new capture under a hold does not pin the view, and starts no glide', () => {
    const term = { style: {}, scrollTop: 123, scrollHeight: 500 };
    const log = [];
    const ctx = {
      recovered() {}, noteScreen() {}, $: () => term, M: { frozen: false, sel: { held: () => true } }, setLive() {}, MID: ' - ', TIMES: 'x', ETAG: /^[0-9a-f]{1,64}$/,
      cleanDraft: () => null, Q: { queued: false }, renderQuick() {}, DS: { capture: () => log.push('sync') }, drawMirror: () => log.push('draw'), renderSuggestion() {}, ATT: { sending: () => false },
      setGone() {}, serverMessage: () => '', setPaneState() {}, setInputEnabled() {}, showOverlay() {},
      GL: { arm: { armed: () => true, offer: () => ({ act: 'glide' }) } }, frameOf: () => ({}), cropFor: () => null, startGlide: () => log.push('glide'), endGlide() {},
    };
    run(['function handleCapture(r)'], 'handleCapture', ctx)({ status: 200, body: { ...BODY, etag: 'ab12' } });
    assert.equal(term.scrollTop, 123);
    assert.deepEqual(log, ['draw', 'sync'], 'the capture is still taken: the draft sync sees it');
  });

  // said: what the page last announced (M.heldSaid); picked: a selection lives in the rows (the note and the announcement follow it, not the press); the default is "no change"
  const changed = ({ held, stale, picked = held, said = picked }) => {
    const log = [];
    const ctx = {
      M: { stale, heldSaid: said, sel: { held: () => held, picked: () => picked } }, renderNote: () => log.push('note'), drawMirror: () => log.push('draw'),
      announce: (m) => log.push(`say: ${m}`), heldSay,
    };
    run(['function holdChanged()'], 'holdChanged', ctx)();
    changed.after = ctx.M.heldSaid;
    return log;
  };

  test('(+) when the hold ends the newest capture is drawn at once (an unchanged screen would never redraw it)', () => {
    assert.deepEqual(changed({ held: false, stale: true }), ['note', 'draw']);
  });

  test('(-) while it lasts, or when nothing was kept back, only the note is drawn', () => {
    assert.deepEqual(changed({ held: true, stale: true }), ['note']);
    assert.deepEqual(changed({ held: false, stale: false }), ['note']);
  });

  test('(+) nit 3: a selection that starts to hold is announced once, and so is its release', () => {
    assert.deepEqual(changed({ held: true, said: false, stale: false }), ['note', 'say: Held while you select. Escape or Jump to live returns to the live view.']);
    assert.equal(changed.after, true);
    assert.deepEqual(changed({ held: false, said: true, stale: false }), ['note', 'say: Back at the live view.']);
    assert.equal(changed.after, false);
    assert.deepEqual(changed({ held: false, said: true, stale: true }), ['note', 'say: Back at the live view.', 'draw'], 'the newest capture is still drawn at the release');
  });

  test('(-) nit 3: nothing is announced while the state stays the same (selectionchange fires for every growth of the selection)', () => {
    assert.deepEqual(changed({ held: true, said: true, stale: false }), ['note']);
    assert.deepEqual(changed({ held: false, said: false, stale: false }), ['note']);
  });

  test('(-) nit 3: a press without a selection holds the rows but is no selection: no announcement, as before', () => {
    assert.deepEqual(changed({ held: true, picked: false, said: false, stale: false }), ['note']);
    assert.equal(changed.after, false);
  });

  test('(+) nit 3: the two announcements are fixed words, and Scrolled up\'s are another pair', () => {
    assert.equal(heldSay(true), 'Held while you select. Escape or Jump to live returns to the live view.');
    assert.equal(heldSay(false), 'Back at the live view.');
    assert.notEqual(heldSay(true), scrolledSay(true));
    assert.match(SRC, /import \{[^}]*\bheldSay\b[^}]*\} from '\.\/scroll\.js';/);
    assert.match(SRC, /heldSaid: false/, 'the announcement state starts as no selection');
  });

  /**
   * A keydown as the browser dispatches it: the document's capture listener (holdKey) first, then, unless it stopped the event,
   * the listener of the focused element. The two roads to Claude are the message box and the mirror with Type into pane on.
   */
  const keys = () => {
    const log = [];
    const sel = { on: false };
    const heard = {};
    const el = (id) => ({ value: '', selectionStart: 0, selectionEnd: 0, addEventListener: (type, fn) => { heard[`${id}:${type}`] = fn; } });
    const ctx = {
      M: { sel: { picked: () => sel.on, release: () => { sel.on = false; log.push('release'); } } },
      $: el, composer: () => el('composer'), wirePalette() {}, suggestionNow: () => null, composerKey, hasAnswerButtons: () => false, DF: null,
      PL: { active: -1, open: false }, Q: { pop: false }, W: { pane: 'ok', prompt: null, dialog: null, promptOpen: false }, A: { kind: 'busy' }, SW: { busy: null },
      P: { on: true, buf: '', timer: 0 }, MAC: false, keyForEvent: MR.keyForEvent, flushPass() {}, endArrows: () => false, sendKey: (k) => log.push(`sent ${k}`),
    };
    const page = run(['function holdKey(e)', 'function wirePassthrough()', 'function wireComposer()'], '({ holdKey, wirePassthrough, wireComposer })', ctx);
    page.wirePassthrough();
    page.wireComposer();
    const press = (road, { key = 'Escape', repeat = false } = {}) => {
      const e = {
        key, repeat, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, stopped: false, defaultPrevented: false,
        preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.stopped = true; },
      };
      page.holdKey(e);
      if (!e.stopped) heard[`${road}:keydown`](e);
      return e;
    };
    return { log, sel, press };
  };

  for (const [road, name] of [['composer', 'the message box'], ['term', 'Type into pane']]) {
    test(`(+) ${name}: Escape under a held selection releases it and sends no key`, () => {
      const r = keys();
      r.sel.on = true;
      const e = r.press(road);
      assert.deepEqual(r.log, ['release']);
      assert.deepEqual([e.defaultPrevented, e.stopped], [true, true], 'nothing else gets the key');
    });

    test(`(+) ${name}: the repeats of that press send nothing either`, () => {
      const r = keys();
      r.sel.on = true;
      r.press(road);
      r.press(road, { repeat: true });
      r.press(road, { repeat: true });
      assert.deepEqual(r.log, ['release']);
    });

    test(`(-) ${name}: Escape with no held selection reaches Claude as before, the next press after a used one too`, () => {
      const r = keys();
      r.press(road);
      assert.deepEqual(r.log, ['sent Escape']);
      r.sel.on = true;
      r.press(road);
      r.press(road);
      assert.deepEqual(r.log, ['sent Escape', 'release', 'sent Escape']);
    });
  }

  test('(-) another key under a held selection is left alone', () => {
    const r = keys();
    r.sel.on = true;
    const e = r.press('term', { key: 'Enter' });
    assert.deepEqual([r.log, r.sel.on, e.defaultPrevented], [['sent Enter'], true, true]);
  });

  test('(+) Jump to live releases it', () => {
    const log = [];
    const ctx = {
      M: { etag: 'x', gone: false, fatal: false, sel: { release: () => log.push('release') } }, SC: { scrolled: false, planner: null },
      $: () => ({ scrollTop: 0, scrollLeft: 9, scrollHeight: 50, focus() {} }), setFrozen: () => log.push('live'),
    };
    run(['function jumpToLive()'], 'jumpToLive', ctx)();
    assert.deepEqual(log, ['release', 'live']);
  });

  test('(+) nit 3: the held note\'s icon is drawn by the page: session.html has an exact copy of the index page\'s #i-copy', () => {
    const symbol = (html) => /<symbol id="i-copy"[^>]*>[\s\S]*?<\/symbol>/.exec(html)?.[0];
    const own = symbol(read('session.html'));
    assert.ok(own, 'the symbol is in the sprite');
    assert.equal(own, symbol(read('index.html')));
    assert.equal(read('session.html').match(/<symbol id="i-copy"/g).length, 1);
  });

  test('(+) wireTerminal makes the hold and listens for Escape', () => {
    const src = fnOf('function wireTerminal()');
    assert.match(src, /M\.sel = createMirrorHold\(\{ doc: document, win: window, box: \$\('term-rows'\), changed: holdChanged \}\);/);
    assert.match(src, /document\.addEventListener\('keydown', holdKey, true\);/);
  });

  test('(+) the corner note says it: its own icon, label and colour, with Jump to live', () => {
    const v = noteView({ held: true, frozen: true, scrolled: true });
    assert.deepEqual(v, { jump: true, note: { kind: 'held', icon: 'copy', text: 'Held while you select' } });
    const own = [noteView({ frozen: true }), noteView({ scrolled: true })].map((x) => x.note.icon);
    assert.deepEqual(own, ['pause', 'up']);
    assert.ok(!own.includes(v.note.icon), 'an icon no other note in that corner uses (nit 3)');
    const colour = (k) => new RegExp(`\\.paused-note\\[data-k="${k}"\\]\\s*\\{[^}]*?(?<![-a-z])color:\\s*(var\\(--[a-z-]+\\))`).exec(CSS)?.[1];
    assert.equal(colour('held'), 'var(--m-plan)');
    assert.notEqual(colour('held'), colour('scrolled'));
    assert.doesNotMatch(/\.paused-note\s*\{([^}]*)\}/.exec(CSS)[1], /var\(--m-plan\)/, 'not the Paused colour either');
    assert.match(fnOf('function renderNote()'), /held: M\.sel\?\.picked\(\) === true/);
  });
});
