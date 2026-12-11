// public/shortcuts.js: the Keyboard shortcuts window and the key rules around it (docs/design/spec.md 3.13 and 4.6). The pure parts
// run in Node; openShortcuts runs on a tiny fake page, so the test also proves that every cell is built as text. Fixtures are static
// copy from the spec, nothing from a real session.
import { test, describe, before, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { SHORTCUTS, shortcutsFor, isMac, isTextEntry, wantsHelp, wantsBack, wantsHistToggle, wantsSideToggle, navKey, backHint, helpHint, histHint, sideHint, passKeyLabel, windowAction, wireWindowKeys, openShortcuts } from '../public/shortcuts.js';
import { initDialogs, initMenus, openDialog } from '../public/ui.js';
import { fakeStyle } from './fake-dom.js';
import { setHere, makeRef, HAND_KEY } from '../public/nav.js'; // the instance shortcuts.js imports (same URL)

const SRC = fs.readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public', 'shortcuts.js'), 'utf8');

// Key glyphs are literal characters in this file; only public/shortcuts.js has to stay plain ASCII (it writes them as escapes).
const CMD = '⌘';
const SHIFT = '⇧';
const CTRL = '⌃';
const LEFT = '←';
const RIGHT = '→';
const UP = '↑';
const DOWN = '↓';

/** What a Shortcut cell reads as: keys joined by "+", alternatives joined by the row's separator. */
const cell = (row) => row.keys.map((combo) => combo.join('+')).join(row.alt);
const table = (groups) => groups.map((g) => [g.group, g.rows.map((r) => [r.name, cell(r), r.description])]);

// ---- fake page (just what dom.js h() and openShortcuts touch) ----------------------------------------------------------

const page = { active: null, ids: {}, h1: null, location: null, dialogs: [], menus: [], docListeners: {}, focusLog: [] };

class FNode {
  constructor(tag, text = '') {
    this.tag = tag; this.text = text; this.kids = []; this.attrs = {}; this.className = ''; this.listeners = {};
    this.isConnected = true; this.open = false; this.shown = 0; this.id = ''; this.hidden = false; this.previousElementSibling = null;
    this.style = fakeStyle();
  }

  setAttribute(k, v) { this.attrs[k] = String(v); }

  getAttribute(k) { return this.attrs[k] ?? null; }

  hasAttribute(k) { return k in this.attrs; }

  removeAttribute(k) { delete this.attrs[k]; }

  contains(n) { return this === n || this.kids.some((k) => k.contains(n)); }

  /** Only what ui.js asks: the disclosure menu around this node (the fake keeps no parent pointers; page.menus lists the menus). */
  closest(sel) { return sel === '.menu' ? (page.menus?.find((m) => m.contains(this)) ?? null) : null; }

  append(...nodes) { this.kids.push(...nodes); }

  replaceChildren(...nodes) { this.kids = nodes; }

  addEventListener(type, fn, opts) { (this.listeners[type] ??= []).push({ fn, once: Boolean(opts?.once) }); }

  fire(type) {
    const list = this.listeners[type] ?? [];
    this.listeners[type] = list.filter((l) => !l.once);
    for (const l of list) l.fn({ type });
  }

  focus() { page.active = this; page.focusLog.push(this); }

  showModal() {
    if (this.open) throw new Error('already open');
    this.open = true;
    this.shown += 1;
  }

  close() {
    if (!this.open) return;
    this.open = false;
    this.fire('close');
  }

  set textContent(v) { this.kids = []; this.text = String(v); }

  get textContent() { return this.text + this.kids.map((k) => k.textContent).join(''); }

  find(pred) {
    const out = [];
    const walk = (n) => { if (pred(n)) out.push(n); n.kids.forEach(walk); };
    walk(this);
    return out;
  }
}

const tagged = (root, tag) => root.find((n) => n.tag === tag);
const button = (root, label) => root.find((n) => n.tag === 'button' && n.textContent === label)[0];

let saved;
before(() => {
  saved = { document: globalThis.document, Node: globalThis.Node, location: globalThis.location, window: globalThis.window };
  globalThis.window = { addEventListener() {} }; // ui.js initMenus listens for a resize
  globalThis.Node = FNode;
  globalThis.document = {
    createElement: (tag) => new FNode(tag),
    createTextNode: (t) => new FNode('#text', t),
    getElementById: (id) => page.ids[id] ?? null,
    get activeElement() { return page.active; },
    addEventListener: (type, fn) => { (page.docListeners[type] ??= []).push(fn); },
    // the selectors ui.js and shortcuts.js ask for; the screen heading answers both heading lookups
    querySelector: (sel) => {
      if (sel === 'h1' || sel === '.screen:not([hidden]) h1') return page.h1;
      if (sel === 'dialog[open]') return page.dialogs.find((d) => d.open) ?? null;
      if (sel === '.menu:not([hidden])') return page.menus.find((m) => !m.hidden) ?? null;
      return null;
    },
    querySelectorAll: (sel) => {
      if (sel === 'dialog') return [...page.dialogs];
      if (sel === 'dialog[open]') return page.dialogs.filter((d) => d.open);
      if (sel === '.menu:not([hidden])') return page.menus.filter((m) => !m.hidden);
      return [];
    },
  };
});
after(() => {
  globalThis.document = saved.document;
  globalThis.Node = saved.Node;
  if (saved.window === undefined) delete globalThis.window;
  else globalThis.window = saved.window;
  if (saved.location === undefined) delete globalThis.location;
  else globalThis.location = saved.location;
});

/** A fresh dialog skeleton like the one in index.html and session.html. */
function freshPage() {
  page.active = null;
  page.ids = {};
  page.menus = [];
  page.docListeners = {};
  page.focusLog = [];
  for (const id of ['kbd-dlg', 'kbd-h', 'kbd-sub', 'kbd-body', 'kbd-foot']) {
    page.ids[id] = new FNode(id === 'kbd-dlg' ? 'dialog' : id === 'kbd-h' ? 'h2' : 'div');
    page.ids[id].id = id;
  }
  page.ids['kbd-dlg'].setAttribute('data-own-focus', ''); // as in the markup: openShortcuts returns the focus itself
  page.dialogs = [page.ids['kbd-dlg']];
  page.h1 = new FNode('h1');
  page.location = { hash: '', href: 'http://127.0.0.1:4100/#dashboard', assigned: [], assign(u) { this.assigned.push(u); } }; // 0.6.0 (NAV): go() reads href
  globalThis.location = page.location;
  page.store = new Map();
  globalThis.window.sessionStorage = { getItem: (k) => page.store.get(k) ?? null, setItem: (k, v) => page.store.set(k, String(v)), removeItem: (k) => page.store.delete(k) };
  setHere(null); // no page describes itself unless a test says so
  return page.ids;
}

// ---- shortcutsFor: the spec 4.6 tables as data ---------------------------------------------------------------------------

describe('shortcutsFor: the dashboard, app tier', () => {
  const NAV = [
    ['Dashboard', 'Ctrl+1', 'Show all projects and agents'],
    ['Settings', 'Ctrl+,', 'Open Settings'],
    ['Add project', 'Ctrl+O', 'Choose a folder to add as a project'],
    ['Filter agents', 'Ctrl+F', 'Move to the agent filter (dashboard)'],
    ['Back', `Alt+${LEFT}`, 'Go back to the previous page (project view, Settings)'],
    ['Sidebar', 'Ctrl+\\', 'Collapse the sidebar to icons or expand it (windows wider than 900 px)'],
    ['Keyboard shortcuts', '? or Ctrl+/', 'Show this list'],
  ];
  const DIALOGS = [
    ['Run the main action', 'Ctrl+Enter', 'Spawn, save or apply in the open dialog or in Settings'],
    ['Close', 'Esc', 'Close the open menu or dialog'],
  ];

  const WINDOW = [
    ['Quit nika', 'Ctrl+Q', 'Quit the app (your agents keep running in tmux)'],
    ['Close window', 'Ctrl+W', 'Close this window'],
    ['Zoom in', 'Ctrl+= or Ctrl++', 'Make the window content larger'],
    ['Zoom out', 'Ctrl+-', 'Make the window content smaller'],
    ['Actual size', 'Ctrl+0', 'Reset the zoom'],
  ];

  test('(+) lists the spec rows in order, in three groups (Linux labels); F2: the window keys are the last group', () => {
    assert.deepEqual(table(shortcutsFor({ window: 'dashboard', tier: 'app', mac: false })), [['Navigation', NAV], ['Dialogs and menus', DIALOGS], ['Window', WINDOW]]);
  });

  test('(+) F2: macOS lists the app menu\'s keys in the same group: Command+Q, W, =, - and 0', () => {
    const win = shortcutsFor({ window: 'dashboard', tier: 'app', mac: true }).find((g) => g.group === 'Window');
    assert.deepEqual(win.rows.map((r) => [r.name, cell(r)]), [['Quit nika', `${CMD}+Q`], ['Close window', `${CMD}+W`], ['Zoom in', `${CMD}+=`], ['Zoom out', `${CMD}+-`], ['Actual size', `${CMD}+0`]]);
  });

  test('(+) macOS labels use the command glyph, and Back is the command glyph plus [', () => {
    const rows = shortcutsFor({ window: 'dashboard', tier: 'app', mac: true }).flatMap((g) => g.rows);
    const by = Object.fromEntries(rows.map((r) => [r.name, cell(r)]));
    assert.equal(by.Dashboard, `${CMD}+1`);
    assert.equal(by.Settings, `${CMD}+,`);
    assert.equal(by['Add project'], `${CMD}+O`);
    assert.equal(by.Back, `${CMD}+[`);
    assert.equal(by.Sidebar, `${CMD}+\\`);
    assert.equal(by['Keyboard shortcuts'], `? or ${CMD}+/`);
    assert.equal(by['Run the main action'], `${CMD}+Enter`);
    assert.equal(by.Close, 'Esc');
  });

  test('(+) other platforms use Ctrl and Alt plus the left arrow, never the macOS glyphs', () => {
    const text = JSON.stringify(shortcutsFor({ window: 'dashboard', tier: 'app', mac: false }));
    assert.match(text, /Ctrl/);
    assert.match(text, new RegExp(`Alt.*${LEFT}`));
    for (const glyph of [CMD, SHIFT, CTRL]) assert.equal(text.includes(glyph), false, glyph);
  });

  test('(−) no label says "Mod": it is resolved to the platform key', () => {
    for (const mac of [true, false]) for (const win of ['dashboard', 'session']) {
      assert.doesNotMatch(JSON.stringify(shortcutsFor({ window: win, tier: 'app', mac })), /\bMod\b/);
    }
  });
});

describe('shortcutsFor: the dashboard, browser tier', () => {
  test('(+) lists only Keyboard shortcuts (Mod+/) and Close', () => {
    assert.deepEqual(table(shortcutsFor({ window: 'dashboard', tier: 'browser', mac: false })), [
      ['Navigation', [['Keyboard shortcuts', 'Ctrl+/', 'Show this list']]],
      ['Dialogs and menus', [['Close', 'Esc', 'Close the open menu']]],
    ]);
    const mac = shortcutsFor({ window: 'dashboard', tier: 'browser', mac: true }).flatMap((g) => g.rows);
    assert.equal(cell(mac[0]), `${CMD}+/`);
  });

  test('(−) the question mark is app-tier only: the browser tier cannot store the setting that turns it off', () => {
    const rows = shortcutsFor({ window: 'dashboard', tier: 'browser', mac: false }).flatMap((g) => g.rows);
    assert.equal(rows.length, 2);
    assert.doesNotMatch(JSON.stringify(rows), /\?/);
  });
});

describe('shortcutsFor: the session window', () => {
  const EXPECT = [
    ['Window', [
      ['Back', `Alt+${LEFT}`, 'Back to the previous page'],
      ['Dashboard', 'Ctrl+1', 'Open the dashboard'],
      ['Settings', 'Ctrl+,', 'Open Settings'],
      ['Sidebar', 'Ctrl+\\', 'Collapse the sidebar to icons or expand it (windows wider than 900 px)'],
      ['Show or hide transcript', 'Ctrl+Shift+H', 'Give the terminal the full width (wide windows; narrow ones have tabs)'],
      ['Keyboard shortcuts', '? or Ctrl+/', 'Show this list'],
      ['Quit nika', 'Ctrl+Q', 'Quit the app (your agents keep running in tmux), also while typing into the pane'],
      ['Close window', 'Ctrl+W', 'Close this window (while typing into the pane, Ctrl+W goes to Claude)'],
      ['Zoom in', 'Ctrl+= or Ctrl++', 'Make the window content larger'],
      ['Zoom out', 'Ctrl+-', 'Make the window content smaller'],
      ['Actual size', 'Ctrl+0', 'Reset the zoom'],
    ]],
    ['Message box', [
      ['Send', 'Enter', 'Send the text, then Enter, to Claude (empty box: Enter only)'],
      ['New line', 'Shift+Enter', 'Start a new line in the message box'],
      ['Press Esc in Claude', 'Esc', "Stop Claude's turn or close Claude's menu (when nothing in nika is open)"],
      ['Interrupt', 'Ctrl+C', "Stop Claude's turn, as Stop does (while Claude works and no text is selected)"],
      ['Next permission mode', 'Shift+Tab', 'Press Shift-Tab in Claude (not before the pane is read, nor while Claude asks you something)'],
      ['Arrow keys in Claude', `${UP} ${DOWN} ${LEFT} ${RIGHT}`, "In an empty box: move through Claude's menus and earlier prompts"],
      ['Move focus back', 'Ctrl+Shift+Tab', 'Leave the message box backward (Shift+Tab goes to Claude)'],
      ['Commands', '/', 'Open the command list (at the start of an empty box)'],
      ['Type into the pane', 'Ctrl+]', "Send every key straight to Claude's terminal"],
    ]],
    ['Typing into the pane', [
      ['Stop typing into the pane', 'Ctrl+]', 'Keys go to the message box again'],
      ['Copy', 'Ctrl+Shift+C', 'Copy the text selected in the terminal (Ctrl+C goes to Claude)'],
      ['Paste', 'Ctrl+Shift+V or Ctrl+V', 'Send the clipboard to Claude as one paste'],
    ]],
    ['Terminal (Type into pane off)', [
      ["Scroll Claude's view", 'PgUp / PgDn', "Scroll Claude's view one page (the mouse wheel and the trackpad scroll it over the terminal)"],
      ['Top, or back to live', 'Home / End', "Claude's view: top / back to live (Ctrl+Home and Ctrl+End do the same)"],
    ]],
    ['Mode switcher', [
      ['Move between modes', `${LEFT} ${RIGHT} Home End`, 'Moves focus; does not switch'],
      ['Switch', 'Enter or Space', 'Switch to the focused mode'],
    ]],
    ['Command list', [
      ['Move', `${UP} ${DOWN}`, 'Move through the commands'],
      ['Insert', 'Enter or Tab', 'Put the command in the message box'],
      ['Close', 'Esc', 'Close the list and keep the text'],
    ]],
  ];

  test('(+) lists the spec rows in order, the palette rows included (Linux labels)', () => {
    assert.deepEqual(table(shortcutsFor({ window: 'session', tier: 'app', mac: false })), EXPECT);
  });

  test('(+) macOS shows its own glyphs for Back, Shift+Enter, Ctrl+C and Ctrl+]', () => {
    const by = Object.fromEntries(shortcutsFor({ window: 'session', tier: 'app', mac: true }).flatMap((g) => g.rows).map((r) => [`${r.name}`, cell(r)]));
    assert.equal(by.Back, `${CMD}+[`);
    assert.equal(by['Show or hide transcript'], `${CMD}+${SHIFT}+H`);
    assert.equal(by['New line'], `${SHIFT}+Enter`);
    assert.equal(by.Interrupt, `${CTRL}+C`);
    assert.equal(by['Next permission mode'], `${SHIFT}+Tab`);
    assert.equal(by['Move focus back'], `${CTRL}+${SHIFT}+Tab`);
    assert.equal(by['Arrow keys in Claude'], `${UP} ${DOWN} ${LEFT} ${RIGHT}`);
    assert.equal(by['Type into the pane'], `${CTRL}+]`);
    assert.equal(by['Keyboard shortcuts'], `? or ${CMD}+/`);
  });

  test('(+) F2: macOS lists Command+Q/W/=/-/0 and Command+C/V for the pane; Linux and macOS name Ctrl+C as Claude\'s', () => {
    const rows = shortcutsFor({ window: 'session', tier: 'app', mac: true }).flatMap((g) => g.rows);
    const by = Object.fromEntries(rows.map((r) => [r.name, cell(r)]));
    assert.deepEqual([by['Quit nika'], by['Close window'], by['Zoom in'], by['Zoom out'], by['Actual size']], [`${CMD}+Q`, `${CMD}+W`, `${CMD}+=`, `${CMD}+-`, `${CMD}+0`]);
    assert.equal(by.Copy, `${CMD}+C`);
    assert.equal(by.Paste, `${CMD}+V`);
  });

  test('(+) 0.3.4: the transcript row sits in the Window group right after Back and the three navigation rows (0.6.0 (NAV)), and only in the session window', () => {
    for (const mac of [false, true]) {
      const names = shortcutsFor({ window: 'session', tier: 'app', mac })[0].rows.map((r) => r.name);
      assert.deepEqual(names, ['Back', 'Dashboard', 'Settings', 'Sidebar', 'Show or hide transcript', 'Keyboard shortcuts', 'Quit nika', 'Close window', 'Zoom in', 'Zoom out', 'Actual size']);
    }
    for (const tier of ['app', 'browser']) {
      const all = shortcutsFor({ window: 'dashboard', tier, mac: false }).flatMap((g) => g.rows).map((r) => r.name);
      assert.ok(!all.includes('Show or hide transcript'), `the dashboard (${tier}) has no transcript`);
    }
  });

  test('(−) the window is app-tier only: the browser tier gets no session rows', () => {
    assert.deepEqual(shortcutsFor({ window: 'session', tier: 'browser', mac: false }), []);
  });
});

describe('shortcutsFor: the read-only subagent view (0.5, W8, design 4.4)', () => {
  const EXPECT = [
    ['Window', [
      ['Back', `Alt+${LEFT}`, 'Back to the previous page, else the session that runs it'],
      ['Dashboard', 'Ctrl+1', 'Open the dashboard'],
      ['Settings', 'Ctrl+,', 'Open Settings'],
      ['Sidebar', 'Ctrl+\\', 'Collapse the sidebar to icons or expand it (windows wider than 900 px)'],
      ['Keyboard shortcuts', '? or Ctrl+/', 'Show this list'],
      ['Quit nika', 'Ctrl+Q', 'Quit the app (your agents keep running in tmux)'],
      ['Close window', 'Ctrl+W', 'Close this window'],
      ['Zoom in', 'Ctrl+= or Ctrl++', 'Make the window content larger'],
      ['Zoom out', 'Ctrl+-', 'Make the window content smaller'],
      ['Actual size', 'Ctrl+0', 'Reset the zoom'],
    ]],
  ];

  test('(+) one Window group: Back, Dashboard, Settings, Sidebar, Keyboard shortcuts, Quit, Close, Zoom in, Zoom out, Actual size (Linux labels)', () => {
    assert.deepEqual(table(shortcutsFor({ window: 'subagent', tier: 'app', mac: false })), EXPECT);
  });

  test('(+) macOS shows its own glyphs for Back and the window keys', () => {
    const by = Object.fromEntries(shortcutsFor({ window: 'subagent', tier: 'app', mac: true }).flatMap((g) => g.rows).map((r) => [r.name, cell(r)]));
    assert.equal(by.Back, `${CMD}+[`);
    assert.equal(by['Keyboard shortcuts'], `? or ${CMD}+/`);
    assert.deepEqual([by['Quit nika'], by['Close window'], by['Zoom in'], by['Zoom out'], by['Actual size']], [`${CMD}+Q`, `${CMD}+W`, `${CMD}+=`, `${CMD}+-`, `${CMD}+0`]);
  });

  test('(−) nothing of the live session is listed: no Message box, Terminal, Mode switcher, Command list or Typing rows, no transcript toggle', () => {
    const all = shortcutsFor({ window: 'subagent', tier: 'app', mac: false });
    assert.deepEqual(all.map((g) => g.group), ['Window']);
    const names = all.flatMap((g) => g.rows).map((r) => r.name);
    for (const gone of ['Send', 'New line', 'Interrupt', 'Next permission mode', 'Type into the pane', 'Copy', 'Paste', 'Show or hide transcript', 'Switch', 'Insert']) assert.ok(!names.includes(gone), gone);
  });

  test('(−) the browser tier gets no subagent rows, and the other windows get no subagent rows', () => {
    assert.deepEqual(shortcutsFor({ window: 'subagent', tier: 'browser', mac: false }), []);
    for (const win of ['dashboard', 'session']) {
      for (const tier of ['app', 'browser']) {
        const back = shortcutsFor({ window: win, tier, mac: false }).flatMap((g) => g.rows).filter((r) => r.description === 'Back to the previous page, else the session that runs it');
        assert.deepEqual(back, [], `${win} ${tier}`);
      }
    }
  });
});

describe('shortcutsFor: the sidebar and navigation rows (0.6.0 (NAV))', () => {
  const SIDE = 'Collapse the sidebar to icons or expand it (windows wider than 900 px)';
  const rowsOf = (win, tier, mac) => shortcutsFor({ window: win, tier, mac }).flatMap((g) => g.rows.map((r) => [g.group, r.name, cell(r), r.description]));

  test('(+) the dashboard lists Sidebar in Navigation right after Back; macOS shows the command glyph', () => {
    const names = shortcutsFor({ window: 'dashboard', tier: 'app', mac: false })[0].rows.map((r) => r.name);
    assert.equal(names[names.indexOf('Back') + 1], 'Sidebar');
    assert.deepEqual(rowsOf('dashboard', 'app', true).find((r) => r[1] === 'Sidebar'), ['Navigation', 'Sidebar', `${CMD}+\\`, SIDE]);
  });

  test('(+) the session and subagent windows list Dashboard, Settings and Sidebar in Window right after Back, on both platforms', () => {
    for (const win of ['session', 'subagent']) {
      for (const [mac, m] of [[false, 'Ctrl+'], [true, `${CMD}+`]]) {
        const rows = rowsOf(win, 'app', mac);
        const at = rows.findIndex((r) => r[1] === 'Back');
        assert.deepEqual(rows.slice(at + 1, at + 4), [
          ['Window', 'Dashboard', `${m}1`, 'Open the dashboard'],
          ['Window', 'Settings', `${m},`, 'Open Settings'],
          ['Window', 'Sidebar', `${m}\\`, SIDE],
        ], `${win} ${mac}`);
      }
    }
  });

  test('(-) the browser tier lists no Sidebar, Dashboard or Settings row in any window', () => {
    for (const win of ['dashboard', 'session', 'subagent']) {
      const names = rowsOf(win, 'browser', false).map((r) => r[1]);
      for (const n of ['Sidebar', 'Dashboard', 'Settings']) assert.ok(!names.includes(n), `${win}: ${n}`);
    }
  });
});

describe('shortcutsFor: filtering and shape', () => {
  test('(−) an unknown window or tier is an empty list, never a throw', () => {
    assert.deepEqual(shortcutsFor({ window: 'nope', tier: 'app', mac: false }), []);
    assert.deepEqual(shortcutsFor({ window: 'dashboard', tier: 'nope', mac: false }), []);
    assert.deepEqual(shortcutsFor({}), []);
  });

  test('(+) a "both" row shows in the app and the browser tier; groups keep first-seen order; the list is a parameter', () => {
    const mk = (tier, group, name) => ({ window: 'dashboard', tier, group, name, keys: { mac: [['a']], other: [['b']] }, description: 'd', alt: ' or ' });
    const list = [mk('both', 'One', 'x'), mk('app', 'Two', 'y'), mk('browser', 'One', 'z')];
    assert.deepEqual(table(shortcutsFor({ window: 'dashboard', tier: 'app', mac: false }, list)).map(([g, rows]) => [g, rows.map((r) => r[0])]), [['One', ['x']], ['Two', ['y']]]);
    assert.deepEqual(table(shortcutsFor({ window: 'dashboard', tier: 'browser', mac: true }, list)).map(([g, rows]) => [g, rows.map((r) => r[0])]), [['One', ['x', 'z']]]);
  });

  test('(+) every row is complete data: both platforms, at least one key, a description', () => {
    assert.equal(SHORTCUTS.length, 56, '16 dashboard rows (14 app, 2 browser), 30 session rows and 10 subagent rows (0.6.0 (NAV): Sidebar on the dashboard; Dashboard, Settings and Sidebar in the two windows)');
    for (const r of SHORTCUTS) {
      assert.ok(['dashboard', 'session', 'subagent'].includes(r.window), r.name);
      assert.ok(['app', 'browser', 'both'].includes(r.tier), r.name);
      for (const p of ['mac', 'other']) {
        assert.ok(r.keys[p].length > 0 && r.keys[p].every((c) => c.length > 0 && c.every((k) => typeof k === 'string' && k)), `${r.name} ${p}`);
      }
      assert.ok(r.group && r.name && r.description, r.name);
    }
  });
});

// ---- platform and key rules ----------------------------------------------------------------------------------------------

describe('isMac', () => {
  test('(+) macOS from navigator.platform, and from userAgentData.platform first', () => {
    assert.equal(isMac({ platform: 'MacIntel' }), true);
    assert.equal(isMac({ userAgentData: { platform: 'macOS' }, platform: 'Linux x86_64' }), true);
  });

  test('(−) Linux, userAgentData saying Linux, and a missing navigator are not macOS', () => {
    assert.equal(isMac({ platform: 'Linux x86_64' }), false);
    assert.equal(isMac({ userAgentData: { platform: 'Linux' }, platform: 'MacIntel' }), false);
    assert.equal(isMac({}), false);
    assert.equal(isMac(undefined), false);
  });
});

const ev = (key, more = {}) => ({ key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...more });
const CTX = { mac: false, singleKey: true, textEntry: false, passthrough: false, dialogOpen: false };

describe('wantsHelp', () => {
  test('(+) "?" with no modifiers outside text entry opens it; Shift is how "?" is typed, so it is allowed', () => {
    assert.equal(wantsHelp(ev('?'), CTX), true);
    assert.equal(wantsHelp(ev('?', { shiftKey: true }), CTX), true);
    assert.equal(wantsHelp(ev('?'), { ...CTX, mac: true }), true);
  });

  test('(+) Mod+/ opens it: Ctrl on Linux, Command on macOS, with or without Shift', () => {
    assert.equal(wantsHelp(ev('/', { ctrlKey: true }), CTX), true);
    assert.equal(wantsHelp(ev('/', { ctrlKey: true, shiftKey: true }), CTX), true);
    assert.equal(wantsHelp(ev('/', { metaKey: true }), { ...CTX, mac: true }), true);
  });

  test('(+) Mod+/ works in text entry and with the single-key setting off ("?" does not)', () => {
    assert.equal(wantsHelp(ev('/', { ctrlKey: true }), { ...CTX, textEntry: true }), true);
    assert.equal(wantsHelp(ev('/', { ctrlKey: true }), { ...CTX, singleKey: false }), true);
    assert.equal(wantsHelp(ev('?'), { ...CTX, singleKey: false }), false);
  });

  test('(+) Command+/ stays an app shortcut in passthrough on macOS', () => {
    assert.equal(wantsHelp(ev('/', { metaKey: true }), { ...CTX, mac: true, passthrough: true }), true);
  });

  test('(−) "?" is ignored in text entry (input, textarea, select, contenteditable and the mirror), in passthrough, with a dialog open, with the setting off', () => {
    for (const over of [{ textEntry: true }, { passthrough: true }, { dialogOpen: true }, { singleKey: false }]) {
      assert.equal(wantsHelp(ev('?'), { ...CTX, ...over }), false, JSON.stringify(over));
    }
  });

  test('(−) Ctrl+/ in passthrough on Linux is false: Ctrl+] is the only key nika keeps there', () => {
    assert.equal(wantsHelp(ev('/', { ctrlKey: true }), { ...CTX, passthrough: true }), false);
  });

  test('(−) with any dialog open (the shortcuts window included) neither key does anything', () => {
    assert.equal(wantsHelp(ev('?'), { ...CTX, dialogOpen: true }), false);
    assert.equal(wantsHelp(ev('/', { ctrlKey: true }), { ...CTX, dialogOpen: true }), false);
    assert.equal(wantsHelp(ev('/', { metaKey: true }), { ...CTX, mac: true, dialogOpen: true }), false);
  });

  test('(−) Alt+?, Ctrl+? and Command+? are not the shortcut', () => {
    for (const mod of ['altKey', 'ctrlKey', 'metaKey']) assert.equal(wantsHelp(ev('?', { [mod]: true }), CTX), false, mod);
    assert.equal(wantsHelp(ev('?', { metaKey: true }), { ...CTX, mac: true }), false);
  });

  test('(−) the wrong Mod for the platform, Alt on top of Mod, and the bare slash are not the shortcut', () => {
    assert.equal(wantsHelp(ev('/', { metaKey: true }), CTX), false, 'Command on Linux');
    assert.equal(wantsHelp(ev('/', { ctrlKey: true }), { ...CTX, mac: true }), false, 'Ctrl on macOS');
    assert.equal(wantsHelp(ev('/', { ctrlKey: true, altKey: true }), CTX), false);
    assert.equal(wantsHelp(ev('/', { ctrlKey: true, metaKey: true }), CTX), false);
    assert.equal(wantsHelp(ev('/'), CTX), false);
    assert.equal(wantsHelp(ev('a'), CTX), false);
    assert.equal(wantsHelp(ev('Enter', { ctrlKey: true }), CTX), false);
  });
});

describe('wantsBack', () => {
  const B = { mac: false, passthrough: false, dialogOpen: false };

  test('(+) Command+[ on macOS, Alt+Left on Linux', () => {
    assert.equal(wantsBack(ev('[', { metaKey: true }), { ...B, mac: true }), true);
    assert.equal(wantsBack(ev('ArrowLeft', { altKey: true }), B), true);
  });

  test('(−) the other platform\'s key, extra modifiers and other keys are not Back', () => {
    assert.equal(wantsBack(ev('ArrowLeft', { altKey: true }), { ...B, mac: true }), false);
    assert.equal(wantsBack(ev('[', { metaKey: true }), B), false);
    assert.equal(wantsBack(ev('ArrowLeft', { altKey: true, shiftKey: true }), B), false);
    assert.equal(wantsBack(ev('ArrowLeft', { altKey: true, ctrlKey: true }), B), false);
    assert.equal(wantsBack(ev('ArrowLeft'), B), false);
    assert.equal(wantsBack(ev('[', { metaKey: true, shiftKey: true }), { ...B, mac: true }), false);
  });

  test('(−) ignored in passthrough and while a dialog is open', () => {
    assert.equal(wantsBack(ev('ArrowLeft', { altKey: true }), { ...B, passthrough: true }), false);
    assert.equal(wantsBack(ev('[', { metaKey: true }), { mac: true, passthrough: true, dialogOpen: false }), false);
    assert.equal(wantsBack(ev('ArrowLeft', { altKey: true }), { ...B, dialogOpen: true }), false);
  });
});

describe('wantsHistToggle (0.3.4, spec 4.1: Mod+Shift+H shows or hides the transcript)', () => {
  const H = { mac: false, passthrough: false, dialogOpen: false };

  test('(+) Ctrl+Shift+H on Linux and Command+Shift+H on macOS, with the key as "H" or "h"', () => {
    assert.equal(wantsHistToggle(ev('H', { ctrlKey: true, shiftKey: true }), H), true);
    assert.equal(wantsHistToggle(ev('h', { ctrlKey: true, shiftKey: true }), H), true);
    assert.equal(wantsHistToggle(ev('H', { metaKey: true, shiftKey: true }), { ...H, mac: true }), true);
    assert.equal(wantsHistToggle(ev('h', { metaKey: true, shiftKey: true }), { ...H, mac: true }), true);
  });

  test('(−) Alt held, or no Shift, is not the toggle', () => {
    assert.equal(wantsHistToggle(ev('H', { ctrlKey: true, shiftKey: true, altKey: true }), H), false);
    assert.equal(wantsHistToggle(ev('H', { metaKey: true, shiftKey: true, altKey: true }), { ...H, mac: true }), false);
    assert.equal(wantsHistToggle(ev('h', { ctrlKey: true }), H), false, 'Ctrl+H alone is not it');
    assert.equal(wantsHistToggle(ev('h', { metaKey: true }), { ...H, mac: true }), false, 'Command+H alone (hide the app) is not it');
    assert.equal(wantsHistToggle(ev('H', { shiftKey: true }), H), false, 'a capital H with no Mod is typing');
  });

  test('(−) the other platform\'s Mod, both Mods, other keys and a missing key are not the toggle', () => {
    assert.equal(wantsHistToggle(ev('H', { metaKey: true, shiftKey: true }), H), false);
    assert.equal(wantsHistToggle(ev('H', { ctrlKey: true, shiftKey: true }), { ...H, mac: true }), false);
    assert.equal(wantsHistToggle(ev('H', { ctrlKey: true, metaKey: true, shiftKey: true }), H), false);
    assert.equal(wantsHistToggle(ev('H', { ctrlKey: true, metaKey: true, shiftKey: true }), { ...H, mac: true }), false);
    for (const key of ['J', 'Enter', '/', ' ', '']) assert.equal(wantsHistToggle(ev(key, { ctrlKey: true, shiftKey: true }), H), false, key);
    assert.equal(wantsHistToggle({ ctrlKey: true, shiftKey: true }, H), false, 'no key at all');
  });

  test('(−) passthrough on Linux keeps the key for the pane; on macOS the Command key stays the app\'s', () => {
    assert.equal(wantsHistToggle(ev('H', { ctrlKey: true, shiftKey: true }), { ...H, passthrough: true }), false);
    assert.equal(wantsHistToggle(ev('H', { metaKey: true, shiftKey: true }), { ...H, mac: true, passthrough: true }), true);
  });

  test('(−) not while a dialog is open', () => {
    assert.equal(wantsHistToggle(ev('H', { ctrlKey: true, shiftKey: true }), { ...H, dialogOpen: true }), false);
    assert.equal(wantsHistToggle(ev('H', { metaKey: true, shiftKey: true }), { ...H, mac: true, dialogOpen: true }), false);
  });
});

describe('wantsSideToggle (0.6.0 (NAV), design 1.3: Mod+\\ collapses or expands the sidebar)', () => {
  const S = { mac: false, passthrough: false, dialogOpen: false };
  const MAC = { ...S, mac: true };

  test('(+) Ctrl+\\ on Linux and Command+\\ on macOS, by key and by the physical key', () => {
    assert.equal(wantsSideToggle(ev('\\', { ctrlKey: true }), S), true);
    assert.equal(wantsSideToggle(ev('\\', { metaKey: true }), MAC), true);
    assert.equal(wantsSideToggle(ev('#', { ctrlKey: true, code: 'Backslash' }), S), true, 'a layout where that key types another character');
    assert.equal(wantsSideToggle(ev('#', { metaKey: true, code: 'Backslash' }), MAC), true);
    assert.equal(wantsSideToggle(ev('\\', { ctrlKey: true, code: 'IntlBackslash' }), S), true, 'by key alone');
  });

  test('(+) Command+\\ still works in passthrough on macOS, where the Command key stays the app\'s', () => {
    assert.equal(wantsSideToggle(ev('\\', { metaKey: true }), { ...MAC, passthrough: true }), true);
  });

  test('(-) Alt, Shift, Meta on Linux, Ctrl on macOS, both Mods, no Mod, other keys and a missing key are not the toggle', () => {
    assert.equal(wantsSideToggle(ev('\\', { ctrlKey: true, altKey: true }), S), false);
    assert.equal(wantsSideToggle(ev('\\', { metaKey: true, altKey: true }), MAC), false);
    assert.equal(wantsSideToggle(ev('|', { ctrlKey: true, shiftKey: true, code: 'Backslash' }), S), false);
    assert.equal(wantsSideToggle(ev('|', { metaKey: true, shiftKey: true, code: 'Backslash' }), MAC), false);
    assert.equal(wantsSideToggle(ev('\\', { metaKey: true }), S), false, 'Meta on Linux');
    assert.equal(wantsSideToggle(ev('\\', { ctrlKey: true }), MAC), false, 'Ctrl on macOS');
    assert.equal(wantsSideToggle(ev('\\', { ctrlKey: true, metaKey: true }), S), false);
    assert.equal(wantsSideToggle(ev('\\', { ctrlKey: true, metaKey: true }), MAC), false);
    assert.equal(wantsSideToggle(ev('\\'), S), false, 'a bare backslash is typing');
    for (const key of ['/', ']', 'Enter', '']) assert.equal(wantsSideToggle(ev(key, { ctrlKey: true }), S), false, key);
    assert.equal(wantsSideToggle({ ctrlKey: true, code: 'Backslash' }, S), false, 'no key at all');
  });

  test('(-) over a dialog on both platforms, and in passthrough on Linux (the pane keeps every key but Ctrl+])', () => {
    assert.equal(wantsSideToggle(ev('\\', { ctrlKey: true }), { ...S, dialogOpen: true }), false);
    assert.equal(wantsSideToggle(ev('\\', { metaKey: true }), { ...MAC, dialogOpen: true }), false);
    assert.equal(wantsSideToggle(ev('\\', { ctrlKey: true }), { ...S, passthrough: true }), false);
  });
});

describe('navKey (0.6.0 (NAV), design 1.3: Mod+1 and Mod+, on both pages)', () => {
  const N = { mac: false, passthrough: false, dialogOpen: false };
  const MAC = { ...N, mac: true };

  test('(+) Mod+1 is the dashboard and Mod+, is Settings: Ctrl on Linux, Command on macOS', () => {
    assert.equal(navKey(ev('1', { ctrlKey: true }), N), 'dashboard');
    assert.equal(navKey(ev(',', { ctrlKey: true }), N), 'settings');
    assert.equal(navKey(ev('1', { metaKey: true }), MAC), 'dashboard');
    assert.equal(navKey(ev(',', { metaKey: true }), MAC), 'settings');
  });

  test('(-) never in passthrough, on either platform: both keys leave the page', () => {
    for (const k of ['1', ',']) {
      assert.equal(navKey(ev(k, { ctrlKey: true }), { ...N, passthrough: true }), null, k);
      assert.equal(navKey(ev(k, { metaKey: true }), { ...MAC, passthrough: true }), null, k);
    }
  });

  test('(-) never over a dialog, with Alt or Shift, with the other platform\'s Mod, both Mods or none', () => {
    for (const k of ['1', ',']) {
      assert.equal(navKey(ev(k, { ctrlKey: true }), { ...N, dialogOpen: true }), null);
      assert.equal(navKey(ev(k, { metaKey: true }), { ...MAC, dialogOpen: true }), null);
      assert.equal(navKey(ev(k, { ctrlKey: true, altKey: true }), N), null);
      assert.equal(navKey(ev(k, { ctrlKey: true, shiftKey: true }), N), null);
      assert.equal(navKey(ev(k, { metaKey: true, altKey: true }), MAC), null);
      assert.equal(navKey(ev(k, { metaKey: true, shiftKey: true }), MAC), null);
      assert.equal(navKey(ev(k, { metaKey: true }), N), null);
      assert.equal(navKey(ev(k, { ctrlKey: true }), MAC), null);
      assert.equal(navKey(ev(k, { ctrlKey: true, metaKey: true }), N), null);
      assert.equal(navKey(ev(k), N), null);
    }
  });

  test('(-) other keys with Mod are not navigation', () => {
    for (const k of ['2', '0', '.', '\\', '[', 'Enter', '']) assert.equal(navKey(ev(k, { ctrlKey: true }), N), null, k);
    assert.equal(navKey({ ctrlKey: true }, N), null, 'no key at all');
  });
});

describe('windowAction (F2): the keys the page turns into window actions where the OS has no menu for them (Linux)', () => {
  const W = { mac: false, passthrough: false };
  const ctrl = (key, more = {}) => ev(key, { ctrlKey: true, ...more });

  test('(+) Linux: Ctrl+Q quits, Ctrl+W closes, Ctrl+= and Ctrl++ zoom in, Ctrl+- zooms out, Ctrl+0 resets', () => {
    assert.equal(windowAction(ctrl('q'), W), 'quit');
    assert.equal(windowAction(ctrl('w'), W), 'close');
    assert.equal(windowAction(ctrl('='), W), 'zoom-in');
    assert.equal(windowAction(ctrl('+', { shiftKey: true }), W), 'zoom-in', 'Shift+= types a plus');
    assert.equal(windowAction(ctrl('+'), W), 'zoom-in', 'the numpad plus');
    assert.equal(windowAction(ctrl('-'), W), 'zoom-out');
    assert.equal(windowAction(ctrl('0'), W), 'zoom-reset');
  });

  test('(+) a capital Q or W (Caps Lock, no Shift) counts like the small one', () => {
    assert.equal(windowAction(ctrl('Q'), W), 'quit');
    assert.equal(windowAction(ctrl('W'), W), 'close');
  });

  test('(+) in Type into pane Ctrl+Q and the zoom keys still belong to the window', () => {
    const P = { mac: false, passthrough: true };
    assert.equal(windowAction(ctrl('q'), P), 'quit');
    for (const [key, action] of [['=', 'zoom-in'], ['-', 'zoom-out'], ['0', 'zoom-reset']]) assert.equal(windowAction(ctrl(key), P), action, key);
  });

  test('(−) in Type into pane Ctrl+W is not Close: it goes to Claude', () => {
    assert.equal(windowAction(ctrl('w'), { mac: false, passthrough: true }), null);
  });

  test('(−) macOS: the page ignores every one of them (the app menu owns Command+Q/W/M and zoom), Command and Ctrl alike', () => {
    for (const key of ['q', 'w', '=', '+', '-', '0', 'm']) {
      for (const more of [{ metaKey: true }, { ctrlKey: true }]) {
        for (const passthrough of [false, true]) assert.equal(windowAction(ev(key, more), { mac: true, passthrough }), null, `${key} ${JSON.stringify(more)}`);
      }
    }
  });

  test('(−) a missing Ctrl, an extra Shift, Alt or Command, a composing IME or another key is not a window key', () => {
    for (const e of [ev('q'), ev('w'), ev('-'), ev('0'), ctrl('q', { shiftKey: true }), ctrl('w', { shiftKey: true }), ctrl('0', { shiftKey: true }), ctrl('q', { altKey: true }), ctrl('-', { altKey: true }),
      ctrl('q', { metaKey: true }), ctrl('w', { metaKey: true }), ctrl('q', { isComposing: true }), ctrl('m'), ctrl('Q', { shiftKey: true }), ctrl('x'), { ctrlKey: true }]) {
      assert.equal(windowAction(e, W), null, JSON.stringify(e));
    }
  });

  test('(−) the native editing keys are never window keys: copy, cut, paste, select all, undo, redo (Ctrl+Y and Ctrl+Shift+Z)', () => {
    for (const e of [ctrl('c'), ctrl('x'), ctrl('v'), ctrl('a'), ctrl('z'), ctrl('y'), ctrl('Z', { shiftKey: true }), ctrl('V', { shiftKey: true }), ctrl('C', { shiftKey: true })]) {
      assert.equal(windowAction(e, W), null, JSON.stringify(e));
    }
  });

  test('(+) Shift is ignored on the zoom keys only: Ctrl+Shift+= and Ctrl+Shift+- still zoom, Ctrl+Shift+Q/W/0 do nothing', () => {
    assert.equal(windowAction(ctrl('=', { shiftKey: true }), W), 'zoom-in');
    assert.equal(windowAction(ctrl('-', { shiftKey: true }), W), 'zoom-out');
    for (const k of ['Q', 'W', '0']) assert.equal(windowAction(ctrl(k, { shiftKey: true }), W), null, k);
  });

  test('(+) without options it is not a Mac (Ctrl+Q quits); (−) no event at all gives nothing', () => {
    assert.equal(windowAction(ctrl('q')), 'quit', 'a missing mac means not a Mac');
    assert.equal(windowAction(ctrl('q'), { mac: true }), null);
    assert.equal(windowAction(undefined, W), null);
  });
});

describe('wireWindowKeys (F2): one document keydown listener that sends the action to the shell', () => {
  const rig = ({ mac = false, passthrough = false } = {}) => {
    freshPage();
    const sent = [];
    wireWindowKeys({ mac, passthrough: () => passthrough, send: (a) => sent.push(a) });
    const [listener, ...more] = page.docListeners.keydown ?? [];
    assert.equal(more.length, 0, 'exactly one listener');
    return {
      sent,
      press: (key, over = {}) => {
        const e = { ...ev(key, { ctrlKey: true }), repeat: false, prevented: 0, stopped: 0, preventDefault() { this.prevented += 1; }, stopPropagation() { this.stopped += 1; }, ...over };
        listener(e);
        return e;
      },
    };
  };

  test('(+) Ctrl+Q sends quit and the key is consumed; the zoom keys send their action', () => {
    const r = rig();
    assert.equal(r.press('q').prevented, 1);
    for (const key of ['=', '-', '0']) r.press(key);
    assert.deepEqual(r.sent, ['quit', 'zoom-in', 'zoom-out', 'zoom-reset']);
  });

  test('(+) a held zoom key repeats; a held Ctrl+Q or Ctrl+W sends once (the repeat is consumed, not sent)', () => {
    const r = rig();
    r.press('=');
    r.press('=', { repeat: true });
    const q = r.press('q', { repeat: true });
    r.press('w', { repeat: true });
    assert.deepEqual(r.sent, ['zoom-in', 'zoom-in']);
    assert.equal(q.prevented, 1, 'a repeat of Ctrl+Q does not fall through to the page');
  });

  test('(+) with a dialog open the window keys still work (they are not page navigation)', () => {
    const r = rig();
    page.dialogs[0].open = true;
    r.press('q');
    assert.deepEqual(r.sent, ['quit']);
  });

  test('(+) Ctrl+W closes outside Type into pane; the answer of passthrough() is read at the key press', () => {
    const state = { on: false };
    freshPage();
    const sent = [];
    wireWindowKeys({ mac: false, passthrough: () => state.on, send: (a) => sent.push(a) });
    const listener = page.docListeners.keydown[0];
    listener({ ...ev('w', { ctrlKey: true }), repeat: false, preventDefault() {} });
    state.on = true;
    listener({ ...ev('w', { ctrlKey: true }), repeat: false, preventDefault() {} });
    listener({ ...ev('q', { ctrlKey: true }), repeat: false, preventDefault() {} });
    assert.deepEqual(sent, ['close', 'quit']);
  });

  test('(−) in Type into pane Ctrl+W is neither sent nor consumed (the pane gets it)', () => {
    const r = rig({ passthrough: true });
    const e = r.press('w');
    assert.deepEqual(r.sent, []);
    assert.equal(e.prevented, 0);
  });

  test('(−) macOS: no key does anything and none is consumed', () => {
    const r = rig({ mac: true });
    for (const key of ['q', 'w', '=', '-', '0']) {
      assert.equal(r.press(key, { metaKey: true, ctrlKey: false }).prevented, 0, key);
      assert.equal(r.press(key).prevented, 0, `Ctrl+${key}`);
    }
    assert.deepEqual(r.sent, []);
  });

  test('(−) editing keys and other keys are left alone, so a text field keeps copy, cut, paste, select all, undo and redo', () => {
    const r = rig();
    for (const e of [r.press('c'), r.press('x'), r.press('v'), r.press('a'), r.press('z'), r.press('y'), r.press('Z', { shiftKey: true }), r.press('f'), r.press('o'), r.press('1')]) assert.equal(e.prevented, 0, e.key);
    assert.deepEqual(r.sent, []);
  });
});

describe('isTextEntry', () => {
  const el = (tag, more = {}) => ({ tagName: tag, isContentEditable: false, closest: () => null, ...more });

  test('(+) input, textarea, select, contenteditable and the terminal mirror count', () => {
    for (const tag of ['INPUT', 'TEXTAREA', 'SELECT']) assert.equal(isTextEntry(el(tag)), true, tag);
    assert.equal(isTextEntry(el('DIV', { isContentEditable: true })), true);
    assert.equal(isTextEntry(el('DIV', { closest: (s) => (s === '#term' ? {} : null) })), true, 'the mirror, or something inside it');
  });

  test('(−) a button, a link, the body, nothing: not text entry', () => {
    for (const tag of ['BUTTON', 'A', 'BODY', 'H1']) assert.equal(isTextEntry(el(tag)), false, tag);
    assert.equal(isTextEntry(null), false);
    assert.equal(isTextEntry(undefined), false);
    assert.equal(isTextEntry({ tagName: 'DIV' }), false, 'an object without closest() does not throw');
  });
});

describe('button and link hints', () => {
  test('(+) the Back title and aria-keyshortcuts follow the platform (spec 3.13)', () => {
    assert.deepEqual(backHint({ label: 'Dashboard', mac: true }), { title: `Back to Dashboard (${CMD}[)`, keys: 'Meta+BracketLeft' });
    assert.deepEqual(backHint({ label: 'demo-api', mac: false }), { title: `Back to demo-api (Alt+${LEFT})`, keys: 'Alt+ArrowLeft' });
  });

  test('(+) the transcript toggle names Mod+Shift+H in its title and aria-keyshortcuts (0.3.4)', () => {
    assert.deepEqual(histHint({ mac: true, on: true }), { title: `Transcript: on. Hide it (${CMD}${SHIFT}H)`, keys: 'Meta+Shift+H' });
    assert.deepEqual(histHint({ mac: false, on: true }), { title: 'Transcript: on. Hide it (Ctrl+Shift+H)', keys: 'Control+Shift+H' });
    // 0.6.0 (LC): the button shows no on/off word, so the title names the state, then what a press does
    assert.deepEqual(histHint({ mac: true, on: false }), { title: `Transcript: off. Show it (${CMD}${SHIFT}H)`, keys: 'Meta+Shift+H' });
    assert.deepEqual(histHint({ mac: false, on: false }), { title: 'Transcript: off. Show it (Ctrl+Shift+H)', keys: 'Control+Shift+H' });
  });

  test('(+) 0.6.0 (NAV): the sidebar toggle names Mod+\\, and its state and verb follow the state', () => {
    assert.deepEqual(sideHint({ mac: true, side: 'full' }), { title: `Sidebar: Full. Collapse it (${CMD}\\)`, keys: 'Meta+Backslash' });
    assert.deepEqual(sideHint({ mac: false, side: 'full' }), { title: 'Sidebar: Full. Collapse it (Ctrl+\\)', keys: 'Control+Backslash' });
    assert.deepEqual(sideHint({ mac: true, side: 'rail' }), { title: `Sidebar: Rail. Expand it (${CMD}\\)`, keys: 'Meta+Backslash' });
    assert.deepEqual(sideHint({ mac: false, side: 'rail' }), { title: 'Sidebar: Rail. Expand it (Ctrl+\\)', keys: 'Control+Backslash' });
  });

  test('(+) the Keyboard shortcuts button names "?" while the setting is on, and both keys in aria-keyshortcuts', () => {
    assert.deepEqual(helpHint({ mac: true, singleKey: true }), { title: 'Keyboard shortcuts (?)', keys: 'Shift+Slash Meta+Slash' });
    assert.deepEqual(helpHint({ mac: false, singleKey: true }), { title: 'Keyboard shortcuts (?)', keys: 'Shift+Slash Control+Slash' });
  });

  test('(−) with the setting off the title and keys name only Mod+/ (the question mark does nothing then)', () => {
    assert.deepEqual(helpHint({ mac: true, singleKey: false }), { title: `Keyboard shortcuts (${CMD}/)`, keys: 'Meta+Slash' });
    assert.deepEqual(helpHint({ mac: false, singleKey: false }), { title: 'Keyboard shortcuts (Ctrl+/)', keys: 'Control+Slash' });
  });
});

// ---- openShortcuts on the fake page --------------------------------------------------------------------------------------------

describe('passKeyLabel (page copy for the passthrough key)', () => {
  test('(+) a Mac shows the control glyph and "]"; the table row uses the same glyph', () => {
    assert.equal(passKeyLabel(true), '\u2303]');
    const row = shortcutsFor({ window: 'session', tier: 'app', mac: true, singleKey: true }).flatMap((g) => g.rows).find((r) => r.keys.some((c) => c.at(-1) === ']'));
    assert.ok(row, 'the passthrough row exists');
    assert.deepEqual(row.keys[0], ['\u2303', ']'], 'the same glyph, as separate key caps');
  });

  test('(−) everywhere else it reads "Ctrl+]" (never the glyph), and the label is plain ASCII there', () => {
    assert.equal(passKeyLabel(false), 'Ctrl+]');
    assert.equal(passKeyLabel(undefined), 'Ctrl+]');
    assert.match(passKeyLabel(false), /^[\x20-\x7e]+$/);
  });
});

describe('openShortcuts', () => {
  const open = (over = {}) => {
    const ids = freshPage();
    if (over.window === 'session' || over.window === 'subagent') page.location.href = 'http://127.0.0.1:4100/session.html?session=11111111-1111-4111-8111-111111111111'; // 0.6.0 (NAV): the page it is on
    const opener = new FNode('button');
    openShortcuts({ window: 'dashboard', tier: 'app', mac: false, singleKey: true, opener, ...over });
    return { ids, opener, dlg: ids['kbd-dlg'], over };
  };

  test('(+) opens the modal, names the window, focuses the heading and builds one table per group', () => {
    const { ids, dlg } = open();
    assert.equal(dlg.open, true);
    assert.equal(ids['kbd-sub'].textContent, 'Dashboard');
    assert.equal(page.active, ids['kbd-h']);
    const sections = tagged(ids['kbd-body'], 'section');
    assert.deepEqual(sections.map((s) => tagged(s, 'h3')[0].textContent), ['Navigation', 'Dialogs and menus', 'Window']);
    for (const s of sections) {
      const t = tagged(s, 'table')[0];
      assert.equal(tagged(t, 'caption')[0].textContent, tagged(s, 'h3')[0].textContent, 'the hidden caption is the group name');
      assert.match(tagged(t, 'caption')[0].className, /\bsr-only\b/);
      const heads = tagged(t, 'th');
      assert.deepEqual(heads.map((th) => th.textContent), ['Name', 'Shortcut', 'Description']);
      for (const th of heads) assert.equal(th.getAttribute('scope'), 'col');
    }
  });

  test('(+) every table sits in its own scroll wrapper: a focusable region named after the group (a 320 px window scrolls the table, not the page)', () => {
    const { ids } = open();
    for (const s of tagged(ids['kbd-body'], 'section')) {
      const group = tagged(s, 'h3')[0].textContent;
      const wrap = tagged(s, 'div').find((d) => /\btbl-wrap\b/.test(d.className) || d.getAttribute('class') === 'tbl-wrap');
      assert.ok(wrap, `${group}: wrapper exists`);
      assert.equal(wrap.getAttribute('role'), 'region');
      assert.equal(wrap.getAttribute('aria-label'), `${group}, shortcuts`);
      assert.equal(wrap.getAttribute('tabindex'), '0', 'keyboard users can scroll it');
      assert.equal(tagged(wrap, 'table').length, 1, 'the table is inside, and is the only one');
    }
  });

  test('(+) the session window is named in the muted line', () => {
    assert.equal(open({ window: 'session' }).ids['kbd-sub'].textContent, 'Session window');
  });

  test('(+) the Shortcut cell holds one kbd per key joined by "+", and alternatives joined by " or "', () => {
    const { ids } = open();
    const row = tagged(ids['kbd-body'], 'tr').find((tr) => tagged(tr, 'td')[0]?.textContent === 'Keyboard shortcuts');
    const shortcut = tagged(row, 'td')[1];
    assert.deepEqual(tagged(shortcut, 'kbd').map((k) => k.textContent), ['?', 'Ctrl', '/']);
    assert.equal(shortcut.textContent, '? or Ctrl+/');
    const back = tagged(ids['kbd-body'], 'tr').find((tr) => tagged(tr, 'td')[0]?.textContent === 'Back');
    assert.equal(tagged(back, 'td')[1].textContent, `Alt+${LEFT}`);
  });

  test('(+) macOS labels reach the page', () => {
    const { ids } = open({ mac: true });
    const row = tagged(ids['kbd-body'], 'tr').find((tr) => tagged(tr, 'td')[0]?.textContent === 'Dashboard');
    assert.equal(tagged(row, 'td')[1].textContent, `${CMD}+1`);
  });

  test('(+) app tier footer: the single-key state, Change in Settings, then Close', () => {
    const on = open();
    assert.deepEqual(on.ids['kbd-foot'].kids.filter((k) => k.tag === 'span' && k.className !== 'sp').map((k) => k.textContent), ['Single-key shortcuts: On']);
    assert.ok(button(on.ids['kbd-foot'], 'Change in Settings'));
    const labels = tagged(on.ids['kbd-foot'], 'button').map((b) => b.textContent);
    assert.deepEqual(labels, ['Change in Settings', 'Close']);
    assert.equal(open({ singleKey: false }).ids['kbd-foot'].textContent.includes('Single-key shortcuts: Off'), true);
  });

  test('(−) browser tier footer has only Close: nothing to change there', () => {
    const { ids } = open({ tier: 'browser' });
    assert.deepEqual(tagged(ids['kbd-foot'], 'button').map((b) => b.textContent), ['Close']);
    assert.doesNotMatch(ids['kbd-foot'].textContent, /Single-key|Settings/);
  });

  test('(+) Close closes the dialog and focus returns to the opener', () => {
    const { ids, opener, dlg } = open();
    button(ids['kbd-foot'], 'Close').fire('click');
    assert.equal(dlg.open, false);
    assert.equal(page.active, opener);
  });

  test('(+) Esc closes through the dialog\'s own close event and focus returns to the opener', () => {
    const { opener, dlg } = open();
    dlg.close(); // what the browser does after Esc fires cancel
    assert.equal(page.active, opener);
  });

  test('(−) when the opener is gone, focus goes to the screen heading, which becomes focusable', () => {
    const ids = freshPage();
    const opener = new FNode('button');
    openShortcuts({ window: 'dashboard', tier: 'app', mac: false, singleKey: true, opener });
    opener.isConnected = false;
    ids['kbd-dlg'].close();
    assert.equal(page.active, page.h1);
    assert.equal(page.h1.getAttribute('tabindex'), '-1');
  });

  test('(+) Change in Settings on the dashboard goes to #settings, closes, and leaves focus to the new screen', () => {
    const { ids, dlg, opener } = open();
    page.active = null;
    button(ids['kbd-foot'], 'Change in Settings').fire('click');
    assert.equal(dlg.open, false);
    assert.deepEqual(page.location.assigned, ['/#settings'], '0.6.0 (NAV): go() assigns the checked address, a same-document push on index.html');
    assert.equal(page.location.hash, '');
    assert.notEqual(page.active, opener, 'the route focuses the Settings heading itself');
  });

  test('(+) 0.6.0 (NAV): Change in Settings hands off, so Settings\' Back returns to the page it was opened on', () => {
    const { ids } = open();
    setHere(() => makeRef('dashboard', 'Dashboard'));
    button(ids['kbd-foot'], 'Change in Settings').fire('click');
    assert.deepEqual(JSON.parse(page.store.get(HAND_KEY)), { nika: 1, to: '/#settings', back: { kind: 'dashboard', name: 'Dashboard' } });
    const sess = open({ window: 'session' });
    setHere(() => makeRef('session', 'fix-login'));
    button(sess.ids['kbd-foot'], 'Change in Settings').fire('click');
    assert.deepEqual(JSON.parse(page.store.get(HAND_KEY)), { nika: 1, to: '/#settings', back: { kind: 'session', name: 'fix-login' } });
    assert.deepEqual(page.location.assigned, ['/#settings']);
  });

  test('(-) 0.6.0 (NAV): Change in Settings while Settings is the page it is on navigates nowhere and hands off nothing', () => {
    const { ids, dlg } = open();
    page.location.href = 'http://127.0.0.1:4100/#settings';
    setHere(() => makeRef('settings', 'Settings'));
    button(ids['kbd-foot'], 'Change in Settings').fire('click');
    assert.equal(dlg.open, false);
    assert.deepEqual([page.location.assigned, page.store.size], [[], 0]);
  });

  test('(+) 0.6.0 (PSUX): on a Settings page, Change in Settings asks onSettings, which shows Appearance in place: the window closes, nothing is assigned or handed off', () => {
    const asked = [];
    const { ids, dlg } = open({ onSettings: () => { asked.push(1); return true; } });
    page.location.href = 'http://127.0.0.1:4100/#settings/plugins';
    setHere(() => makeRef('settings', 'Settings'));
    button(ids['kbd-foot'], 'Change in Settings').fire('click');
    assert.equal(dlg.open, false);
    assert.equal(asked.length, 1);
    assert.deepEqual([page.location.assigned, page.store.size], [[], 0], 'one Settings entry, so Back still leaves Settings');
  });

  test('(\u2212) 0.6.0 (PSUX): when onSettings answers false (another screen), Change in Settings goes to #settings as before', () => {
    const asked = [];
    const { ids, dlg } = open({ onSettings: () => { asked.push(1); return false; } });
    setHere(() => makeRef('dashboard', 'Dashboard'));
    button(ids['kbd-foot'], 'Change in Settings').fire('click');
    assert.equal(dlg.open, false);
    assert.equal(asked.length, 1);
    assert.deepEqual(page.location.assigned, ['/#settings']);
  });

  test('(+) 0.6.0 (NAV): the source: both branches of Change in Settings go through go(), none sets location', () => {
    const src = fs.readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public', 'shortcuts.js'), 'utf8');
    const body = src.slice(src.indexOf('const toSettings = () => {'), src.indexOf('};', src.indexOf('const toSettings = () => {')));
    assert.match(body, /go\(onSessionPage \? '\/#settings' : '#settings'\);/);
    assert.doesNotMatch(body, /location\./);
    assert.match(src, /^import \{ go \} from '\.\/nav\.js';$/m);
  });

  test('(+) Change in Settings in the session window opens the dashboard\'s Settings in the same window', () => {
    const { ids, dlg } = open({ window: 'session' });
    button(ids['kbd-foot'], 'Change in Settings').fire('click');
    assert.equal(dlg.open, false);
    assert.deepEqual(page.location.assigned, ['/#settings']);
    assert.equal(page.location.hash, '');
  });

  test('(+) 0.5, W8: the read-only subagent view is named in the muted line, lists its one group and has the app footer', () => {
    const { ids } = open({ window: 'subagent' });
    assert.equal(ids['kbd-sub'].textContent, 'Subagent window');
    assert.deepEqual(tagged(ids['kbd-body'], 'section').map((s) => tagged(s, 'h3')[0].textContent), ['Window']);
    const names = tagged(ids['kbd-body'], 'tr').map((tr) => tagged(tr, 'td')[0]?.textContent).filter(Boolean);
    assert.deepEqual(names, ['Back', 'Dashboard', 'Settings', 'Sidebar', 'Keyboard shortcuts', 'Quit nika', 'Close window', 'Zoom in', 'Zoom out', 'Actual size']);
    assert.deepEqual(tagged(ids['kbd-foot'], 'button').map((b) => b.textContent), ['Change in Settings', 'Close']);
  });

  test('(+) 0.5, W8: Change in Settings in the subagent view opens Settings in the same window, like the session window (it is the same page)', () => {
    const { ids, dlg } = open({ window: 'subagent' });
    button(ids['kbd-foot'], 'Change in Settings').fire('click');
    assert.equal(dlg.open, false);
    assert.deepEqual(page.location.assigned, ['/#settings']);
    assert.equal(page.location.hash, '', 'not a hash change on session.html');
  });

  test('(−) opening while it is already open does nothing (no second showModal, no rebuild)', () => {
    const { ids, dlg } = open();
    const body = ids['kbd-body'].kids;
    openShortcuts({ window: 'session', tier: 'app', mac: true, singleKey: false, opener: new FNode('button') });
    assert.equal(dlg.shown, 1);
    assert.equal(ids['kbd-body'].kids, body);
    assert.equal(ids['kbd-sub'].textContent, 'Dashboard');
  });

  test('(−) a page without the dialog markup is a no-op, not a throw', () => {
    freshPage();
    delete page.ids['kbd-dlg'];
    assert.doesNotThrow(() => openShortcuts({ window: 'dashboard', tier: 'app', mac: false, singleKey: true, opener: null }));
  });

  test('(+) reopening rebuilds the tables for the new platform and window (no duplicated rows)', () => {
    const ids = freshPage();
    openShortcuts({ window: 'dashboard', tier: 'app', mac: false, singleKey: true, opener: null });
    ids['kbd-dlg'].close();
    openShortcuts({ window: 'session', tier: 'app', mac: true, singleKey: false, opener: null });
    assert.equal(ids['kbd-sub'].textContent, 'Session window');
    assert.equal(tagged(ids['kbd-body'], 'section').length, 6);
    assert.equal(ids['kbd-foot'].textContent.includes('Single-key shortcuts: Off'), true);
  });
});

// ---- next to the dashboard's menus and dialogs (the real initMenus / initDialogs of ui.js on the same fake page) ----------

describe('openShortcuts next to menus and dialogs (ui.js)', () => {
  /** A disclosure menu as menuEl() builds it: the button, then the list right after it; `item` is the control focus sits on. */
  const addMenu = () => {
    const btn = new FNode('button');
    btn.setAttribute('aria-expanded', 'true');
    const menu = new FNode('div');
    menu.className = 'menu';
    menu.setAttribute('data-up', '1');
    const item = new FNode('button');
    menu.append(item);
    menu.previousElementSibling = btn;
    page.menus.push(menu);
    return { btn, menu, item };
  };
  /** One Esc as the browser treats it: the page's keydown handlers run, and unless one prevented the default, the open modal closes. */
  const esc = () => {
    let prevented = false;
    for (const fn of page.docListeners.keydown ?? []) fn({ key: 'Escape', preventDefault() { prevented = true; } });
    if (!prevented) page.dialogs.filter((d) => d.open).at(-1)?.close();
    return prevented;
  };
  const show = (opener) => openShortcuts({ window: 'dashboard', tier: 'app', mac: false, singleKey: true, opener });

  test('(+) a menu that was open is closed when the window opens, and one Esc then closes the window', () => {
    const ids = freshPage();
    initMenus();
    initDialogs();
    const { btn, menu, item } = addMenu();
    show(item);
    assert.equal(menu.hidden, true);
    assert.equal(btn.getAttribute('aria-expanded'), 'false');
    assert.equal(menu.hasAttribute('data-up'), false, 'the flip marker goes too, as closeMenu does');
    assert.equal(esc(), false, 'the menu handler leaves this Esc to the dialog');
    assert.equal(ids['kbd-dlg'].open, false, 'one press is enough');
  });

  test('(+) the left/right placement goes too (data-x and the inline offset and width), so the next open measures again', () => {
    freshPage();
    const { menu, item } = addMenu();
    menu.setAttribute('data-x', 'fit');
    for (const [k, v] of [['right', 'auto'], ['left', '-142px'], ['min-width', '0px'], ['width', '184px']]) menu.style.setProperty(k, v);
    show(item);
    assert.equal(menu.hasAttribute('data-x'), false);
    assert.deepEqual(menu.style.props, {});
  });

  test('(−) a menu that is already closed keeps its placement attributes and inline values (only open menus are touched)', () => {
    freshPage();
    const { menu } = addMenu();
    menu.hidden = true;
    menu.setAttribute('data-x', 'start');
    menu.style.setProperty('left', '4px');
    show(new FNode('button'));
    assert.equal(menu.getAttribute('data-x'), 'start');
    assert.equal(menu.style.props.left, '4px');
  });

  test('(+) when focus was inside the closed menu, Close returns it to the menu button, not to the hidden item', () => {
    const ids = freshPage();
    const { btn, item } = addMenu();
    show(item);
    ids['kbd-dlg'].close();
    assert.equal(page.active, btn);
  });

  test('(−) a menu that is already closed and an opener outside any menu are left alone', () => {
    const ids = freshPage();
    const { btn, menu } = addMenu();
    menu.hidden = true;
    btn.setAttribute('aria-expanded', 'false');
    menu.setAttribute('data-up', '1');
    const opener = new FNode('button');
    show(opener);
    assert.equal(menu.getAttribute('data-up'), '1');
    ids['kbd-dlg'].close();
    assert.equal(page.active, opener);
  });

  test('(+) ui.js: with a dialog open, Esc leaves an open menu to the dialog (nothing prevented, menu untouched)', () => {
    const ids = freshPage();
    initMenus();
    const { menu } = addMenu();
    ids['kbd-dlg'].showModal();
    assert.equal(esc(), false);
    assert.equal(menu.hidden, false);
    assert.equal(ids['kbd-dlg'].open, false, 'the Esc went to the dialog');
  });

  test('(−) ui.js: with no dialog open, Esc still closes the open menu, prevents the default and focuses its button', () => {
    freshPage();
    initMenus();
    const { btn, menu } = addMenu();
    assert.equal(esc(), true);
    assert.equal(menu.hidden, true);
    assert.equal(btn.getAttribute('aria-expanded'), 'false');
    assert.equal(page.active, btn);
  });

  test('(+) one focus-return path: Close and Esc put focus on the opener once, ui.js restoreFocus stays out of #kbd-dlg', () => {
    for (const close of [(ids) => button(ids['kbd-foot'], 'Close').fire('click'), (ids) => ids['kbd-dlg'].close()]) {
      const ids = freshPage();
      initDialogs();
      const opener = new FNode('button');
      show(opener);
      page.focusLog.length = 0;
      close(ids);
      assert.deepEqual(page.focusLog, [opener]);
    }
  });

  test('(+) a gone opener: the screen heading gets the focus once, and is focusable', () => {
    const ids = freshPage();
    initDialogs();
    const opener = new FNode('button');
    show(opener);
    opener.isConnected = false;
    page.focusLog.length = 0;
    ids['kbd-dlg'].close();
    assert.deepEqual(page.focusLog, [page.h1]);
    assert.equal(page.h1.getAttribute('tabindex'), '-1');
  });

  test('(−) every other dialog still gets its focus back from ui.js restoreFocus', () => {
    freshPage();
    initDialogs();
    const other = new FNode('dialog');
    page.dialogs.push(other);
    other.listeners = {};
    initDialogs();
    const trigger = new FNode('button');
    page.active = trigger;
    openDialog(other, { focus: new FNode('h2') });
    page.focusLog.length = 0;
    other.close();
    assert.equal(page.focusLog.at(-1), trigger);
  });

  test('(+) both pages mark #kbd-dlg data-own-focus, so initDialogs skips it', () => {
    for (const f of ['index.html', 'session.html']) {
      const html = fs.readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public', f), 'utf8');
      assert.match(/<dialog\b[^>]*\bid="kbd-dlg"[^>]*>/.exec(html)?.[0] ?? '', /\bdata-own-focus\b/, f);
    }
  });
});

describe('shortcuts.js source', () => {
  test('(−) no HTML sinks: every cell is a text node or an attribute', () => {
    const sinks = [/inner\s*HTML/, /insertAdjacent\s*HTML/, /outer\s*HTML/, /document\s*\.\s*write/, /\beval\s*\(/, /new\s+Function\b/, /createContextualFragment/, /DOMParser/, /srcdoc/i];
    for (const re of sinks) assert.doesNotMatch(SRC.replace(/\/\/.*$/gm, ''), re, String(re));
  });

  test('(−) the file is plain ASCII (glyphs are escapes), makes no request and names no app route', () => {
    assert.equal([...SRC].every((ch) => ch.codePointAt(0) < 128), true);
    assert.doesNotMatch(SRC.replace(/\/\/.*$/gm, ''), /\bfetch\s*\(|XMLHttpRequest|\/api\/|__NIKA_APP__/);
  });
});
