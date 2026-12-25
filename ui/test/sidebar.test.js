// The sidebar: its links and project rows, the host line, the two saved toggles, and the window layout around it. It is
// tested through boot, over the fake host.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { after, before, beforeEach, test } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { PAGES } from '../src/app/frame.js';
import { createBridge, h, ICONS, ROUTES, routeHref } from '../src/shared/index.js';
import { parseSheet } from './contrast.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const OPS = JSON.parse(FIXTURES['ops.json']);
const BUSY = JSON.parse(FIXTURES['snapshot-busy.json']);
const EMPTY = JSON.parse(FIXTURES['snapshot-empty.json']);
const WEB = 'a'.repeat(16);
const TIDE = 'b'.repeat(16);
const NARROW = '(max-width: 56.25rem)';
const NOT_SAVED = 'Could not save the setting. It is back as it was.';
const TOO_NARROW = 'The window is too narrow for the full sidebar.';
const LATER = 'Comes with a host update';
const sheet = (name) => parseSheet(fs.readFileSync(new URL(`../src/${name}`, import.meta.url), 'utf8')).rules;

let restore;
const running = [];
before(() => {
  restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
});
after(() => restore());
beforeEach(() => {
  for (const app of running.splice(0)) app.stop();
  focus.el = null;
  document.body.replaceChildren(h('div', { id: 'app' }));
});

const settle = () => new Promise((resolve) => setImmediate(resolve));
const part = (selector) => document.body.querySelector(selector);
const parts = (selector) => document.body.querySelectorAll(selector);
const said = () => part('[id="say"]').textContent;
const nav = () => parts('.side-link');
const rows = () => parts('.side-project');
const names = (list) => list.map((el) => el.getAttribute('aria-label'));
const tool = (label) => part('.side').querySelector(`[aria-label="${label}"]`);
const side = () => part('.side');
const inRail = () => side().className.split(' ').includes('side-rail');
const isOff = (el) => el.getAttribute('aria-disabled') === 'true';

/**
 * The page over the fake host. `answer(op, args, real)` may replace what a host op answers, `command(name, real)` a
 * command of the shell; `saves` records the patches of `settings.set`.
 */
async function start({ scenario = 'busy', hash = '', awaits = true, answer = null, command = null, win = null } = {}) {
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario, awaits });
  const saves = [];
  const sent = [];
  const invoke = (name, args) => {
    const real = () => host.invoke(name, args);
    if (name !== 'host_call') {
      sent.push(name);
      return command ? command(name, real) : real();
    }
    if (args.op === 'settings.set') saves.push(args.args.patch);
    return answer ? answer(args.op, args.args, real) : real();
  };
  const window = win ?? fakeWindow(hash);
  const app = await boot({ bridge: createBridge({ invoke, listen: host.listen }), doc: document, win: window });
  running.push(app);
  await settle();
  return { app, host, saves, sent, win: window };
}

/** An `answer` that holds back every `settings.set` until the test lets it through or refuses it. */
function heldSaves() {
  const waiting = [];
  const answer = (op, _args, real) =>
    op === 'settings.set'
      ? new Promise((resolve, reject) => waiting.push({ pass: () => resolve(real()), refuse: reject }))
      : real();
  return { answer, waiting };
}

const groupOf = (name, key = WEB) => ({ key, kind: 'project', name, sessions: [] });
const snapshotOf = (...groups) => ({ ...EMPTY, groups });

test('(+) the header has the logo, the name and two icon buttons', async () => {
  await start();
  assert.equal(part('.side-logo').querySelector('path').getAttribute('d'), ICONS.logo);
  assert.equal(part('.side-name').textContent, 'nikaLocal');
  assert.deepEqual(names(part('.side-tools').querySelectorAll('button')), ['Collapse sidebar', 'Full width']);
});

test('(+) the tab order follows the screen: skip link, sidebar, header, main', async () => {
  await start();
  const app = part('[id="app"]');
  assert.deepEqual(
    app.children.map((el) => el.tag),
    ['button', 'div', 'header', 'main', 'div'],
  );
  assert.equal(app.children[1].className, 'side');
});

test('(+) eight nav links, the current one marked', async () => {
  const { app } = await start({ hash: '#/agents' });
  assert.deepEqual(
    nav().map((el) => [el.getAttribute('href'), el.querySelector('.side-label').textContent]),
    ROUTES.map((page) => [routeHref(page), PAGES[page].title]),
  );
  for (const [i, el] of nav().entries()) {
    assert.equal(el.querySelector('path').getAttribute('d'), ICONS[PAGES[ROUTES[i]].icon]);
  }
  const current = () =>
    part('nav')
      .querySelectorAll('[aria-current="page"]')
      .map((el) => el.getAttribute('href'));
  assert.deepEqual(current(), ['#/agents']);
  app.router.go('#/settings');
  assert.deepEqual(current(), ['#/settings']);
});

test('(+) on a project the Projects link and the project row are both current', async () => {
  const { app } = await start({ hash: `#/projects/${TIDE}` });
  assert.deepEqual(names(part('nav').querySelectorAll('[aria-current="page"]')), ['Projects']);
  assert.deepEqual(
    rows().map((el) => el.getAttribute('aria-current')),
    [null, 'true', null],
  );
  app.router.go('#/agents');
  assert.deepEqual(part('.side').querySelectorAll('[aria-current="true"]'), []);
});

test('(+) the current nav link carries the accent line, in the rail too', () => {
  const rules = sheet('widgets/sidebar/sidebar.css');
  const decls = (selector) =>
    Object.fromEntries(
      rules.filter((rule) => rule.selector.split(/\s*,\s*/).includes(selector)).flatMap((rule) => rule.decls),
    );
  for (const selector of ['.side-link[aria-current="page"]', '.side-project[aria-current="true"]']) {
    assert.equal(decls(selector)['border-inline-start-color'], 'var(--accent)', selector);
  }
  // No rule of the rail may take the line or its colour away again.
  const rail = rules.filter((rule) => rule.selector.includes('.side-rail'));
  assert.ok(rail.length > 0);
  assert.deepEqual(
    rail.flatMap((rule) => rule.decls).filter(([name]) => name.startsWith('border')),
    [],
  );
});

test('(+) the badge counts what needs you and is in the name, not read by itself', async () => {
  const { host } = await start();
  const agents = () => nav()[ROUTES.indexOf('agents')];
  assert.equal(agents().getAttribute('aria-label'), 'Agents, 2 need you');
  assert.equal(part('.side-badge').textContent, '2');
  assert.equal(part('.side-badge').getAttribute('aria-hidden'), 'true');
  const asking = (n) => {
    const sessions = Array.from({ length: n }, (_, i) => ({ session: `s${i}`, state: 'attention', agent: null }));
    host.push({ ev: 'agents', data: snapshotOf({ ...groupOf('web-shop'), sessions }) });
  };
  asking(1);
  assert.equal(agents().getAttribute('aria-label'), 'Agents, 1 needs you');
  asking(120);
  assert.equal(part('.side-badge').textContent, '99+');
  asking(0);
  assert.equal(agents().getAttribute('aria-label'), 'Agents');
  assert.equal(part('.side-badge'), null);
});

test('(+) a project row says its counts in words', async () => {
  await start();
  const spoken = ['web-shop, 1 needs you, 3 live', 'tide-api, 1 needs you, 3 live', 'notes, working, 3 live'];
  assert.deepEqual(names(rows()), spoken);
  assert.deepEqual(
    rows().map((el) => el.getAttribute('href')),
    ['a', 'b', 'c'].map((c) => `#/projects/${c.repeat(16)}`),
  );
  const [web, , notes] = rows();
  assert.equal(web.querySelector('.side-initial').textContent, 'W');
  assert.equal(web.querySelector('.side-live').textContent, '3');
  // A needs-you dot differs in shape too: it is the chip's icon.
  assert.equal(web.querySelector('.side-mark-attention').querySelector('path').getAttribute('d'), ICONS.alert);
  assert.equal(notes.querySelector('.side-mark-working').querySelector('path'), null);
});

test('(+) two sessions that need you say so', async () => {
  const sessions = [1, 2].map((i) => ({ session: `s${i}`, state: 'attention', agent: null }));
  sessions.push({ session: 's3', state: 'working', agent: null }, { session: 's4', state: 'waiting', agent: null });
  const { host } = await start();
  host.push({ ev: 'agents', data: snapshotOf({ ...groupOf('web-shop'), sessions }) });
  assert.deepEqual(names(rows()), ['web-shop, 2 need you, 4 live']);
});

test('(+) a failed project has the failed icon; folders are not listed', async () => {
  const failed = [{ session: 's1', state: 'ended', agent: { status: 'failed' } }];
  const { host } = await start();
  const folder = { ...groupOf('tmp', TIDE), kind: 'folder' };
  host.push({ ev: 'agents', data: snapshotOf({ ...groupOf('atlas'), sessions: failed }, folder) });
  assert.deepEqual(names(rows()), ['atlas, failed, 0 live']);
  assert.equal(part('.side-mark-failed').querySelector('path').getAttribute('d'), ICONS.x);
});

test('(+) the initial is the first letter or digit, as a whole code point', async () => {
  const { host } = await start();
  const cases = [
    ['  _élan', 'É'],
    ['- 2fa', '2'],
    ['\u{1F600}\u{10428}x', '\u{10400}'],
    ['...', '?'],
    ['', '?'],
  ];
  for (const [name, initial] of cases) {
    host.push({ ev: 'agents', data: snapshotOf(groupOf(name)) });
    assert.equal(part('.side-initial').textContent, initial, name);
  }
});

test('(−) a hostile name is text', async () => {
  const hostile = `<img src=x>\u202e${'a'.repeat(300)}`;
  const clean = `<img src=x>${'a'.repeat(300)}`;
  const { host } = await start();
  host.push({ ev: 'agents', data: snapshotOf(groupOf(hostile)) });
  const [row] = rows();
  assert.equal(row.querySelector('.side-label').textContent, clean);
  assert.equal(row.getAttribute('title'), `${clean}, 0 live`);
  assert.equal(row.getAttribute('aria-label'), `${clean}, 0 live`);
  assert.equal(part('.side').querySelector('img'), null);
});

test('(+) loading shows a busy list, not "no projects"', async () => {
  await start({ scenario: 'loading' });
  const list = part('.side-projects');
  assert.equal(list.getAttribute('aria-busy'), 'true');
  assert.equal(list.querySelectorAll('.side-skeleton').length, 3);
  assert.ok(!side().textContent.includes('No projects yet.'));
});

test('(−) a snapshot without projects says so', async () => {
  await start({ scenario: 'empty' });
  assert.equal(part('.side-none').textContent, 'No projects yet.');
  assert.equal(part('.side-projects'), null);
});

test('(+) a redraw keeps focus on the same project', async () => {
  const { host } = await start();
  rows()[1].focus();
  const before = rows()[1];
  host.push({ ev: 'agents', data: { ...BUSY, groups: [...BUSY.groups].reverse() } });
  assert.notEqual(focus.el, before);
  assert.equal(focus.el, rows()[1]);
  assert.equal(focus.el.getAttribute('href'), `#/projects/${TIDE}`);
  host.push({ ev: 'agents', data: snapshotOf(groupOf('web-shop')) });
  assert.equal(focus.el, part('.side-title'));
  assert.equal(focus.el.textContent, 'Projects');
  assert.equal(focus.el.getAttribute('tabindex'), '-1');
});

test('(−) the same snapshot twice draws once', async () => {
  const { host } = await start();
  const kept = [...nav(), ...rows(), part('.side-badge'), part('.side-host').firstElementChild];
  host.push({ ev: 'agents', data: structuredClone(BUSY) });
  const now = [...nav(), ...rows(), part('.side-badge'), part('.side-host').firstElementChild];
  assert.ok(kept.every((el, i) => now[i] === el));
});

test('(+) the host box says each link state in words', async () => {
  const { host } = await start();
  const box = () => part('.side-host');
  const state = () => [box().textContent, box().querySelector('.side-dot').className];
  assert.deepEqual(state(), ['Host running · 1.0.0', 'side-dot side-dot-working']);
  const cases = [
    ['offline', 'Host not running', 'ended'],
    ['mismatch', 'Host is an older version', 'waiting'],
    ['connecting', 'Connecting…', 'waiting'],
  ];
  for (const [link, words, colour] of cases) {
    host.push({ ev: 'shell.link', data: { state: link, reason: null, agents: null } });
    assert.deepEqual(state(), [words, `side-dot side-dot-${colour}`], link);
  }
});

test('(−) without the shell the host box names no version', async () => {
  const command = (name, real) => (name === 'window' ? real().then(() => null) : real());
  const { host } = await start({ command });
  host.push({ ev: 'shell.link', data: { state: 'online', reason: null, agents: null } });
  await settle();
  assert.equal(part('.side-host').textContent, 'Host running');
});

test('(+) a toggle saves once and shows at once', async () => {
  const { answer, waiting } = heldSaves();
  const { saves, app } = await start({ answer });
  tool('Collapse sidebar').focus();
  tool('Collapse sidebar').click();
  assert.equal(inRail(), true);
  assert.deepEqual(saves, [{ ui: { sidebar: 'rail' } }]);
  assert.equal(focus.el, tool('Expand sidebar'));
  waiting[0].pass();
  await settle();
  assert.equal(app.store.get().settings.ui.sidebar, 'rail');
  assert.equal(inRail(), true);
  assert.equal(saves.length, 1);
  assert.equal(said(), '');
});

test('(+) three fast toggles end on the last state', async () => {
  for (const [presses, sent] of [
    [3, ['rail']],
    [2, ['rail', 'full']],
  ]) {
    const { answer, waiting } = heldSaves();
    const { saves, app } = await start({ answer });
    for (let i = 0; i < presses; i++) tool(inRail() ? 'Expand sidebar' : 'Collapse sidebar').click();
    const last = sent.at(-1);
    // One save at a time.
    assert.equal(saves.length, 1);
    waiting[0].pass();
    await settle();
    assert.equal(inRail(), last === 'rail', 'the choice shows while a save waits');
    waiting[1]?.pass();
    await settle();
    assert.deepEqual(
      saves.map((patch) => patch.ui.sidebar),
      sent,
    );
    assert.equal(app.store.get().settings.ui.sidebar, last);
    assert.equal(inRail(), last === 'rail');
    running.splice(0)[0].stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

test('(−) a refused save puts the view back and says so', async () => {
  for (const refusal of [(one) => one.refuse({ code: 'internal' }), null]) {
    const { answer, waiting } = heldSaves();
    const misshapen = (op, _args, real) => (op === 'settings.set' ? Promise.resolve({ settings: null }) : real());
    const { app } = await start({ answer: refusal ? answer : misshapen });
    const kept = app.store.get().settings;
    tool('Collapse sidebar').click();
    if (refusal) refusal(waiting[0]);
    await settle();
    assert.equal(inRail(), false);
    assert.equal(said(), NOT_SAVED);
    assert.equal(app.store.get().settings, kept);
    running.splice(0)[0].stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

const pressBoth = (first) => {
  const press = { sidebar: () => tool('Collapse sidebar').click(), pageWidth: () => tool('Full width').click() };
  const other = first === 'sidebar' ? 'pageWidth' : 'sidebar';
  press[first]();
  press[other]();
  return other;
};
const isWide = () => part('main').className === 'full';
const chosen = { sidebar: inRail, pageWidth: isWide };

test('(−) a refused save keeps a later choice of the other key, in both orders', async () => {
  for (const first of ['sidebar', 'pageWidth']) {
    const { answer, waiting } = heldSaves();
    const { saves, app } = await start({ answer });
    const other = pressBoth(first);
    waiting[0].refuse({ code: 'internal' });
    await settle();
    assert.equal(said(), NOT_SAVED, first);
    assert.equal(chosen[first](), false, `${first} goes back`);
    assert.equal(chosen[other](), true, `${other} stays`);
    assert.equal(saves.length, 2, first);
    waiting[1].pass();
    await settle();
    const value = { sidebar: 'rail', pageWidth: 'full' };
    assert.deepEqual(saves[1], { ui: { [other]: value[other] } }, first);
    assert.equal(app.store.get().settings.ui[other], value[other]);
    assert.equal(chosen[other](), true);
    running.splice(0)[0].stop();
    document.body.replaceChildren(h('div', { id: 'app' }));
  }
});

test('(+) a later choice of the same key is kept and sent after a refusal', async () => {
  const { answer, waiting } = heldSaves();
  const { saves, app } = await start({ answer });
  tool('Collapse sidebar').click();
  tool('Expand sidebar').click();
  waiting[0].refuse({ code: 'internal' });
  await settle();
  assert.deepEqual(
    saves.map((patch) => patch.ui.sidebar),
    ['rail', 'full'],
  );
  waiting[1].pass();
  await settle();
  assert.equal(app.store.get().settings.ui.sidebar, 'full');
  assert.equal(inRail(), false);
});

test('(−) two refused saves put both back, and the saving ends', async () => {
  const { answer, waiting } = heldSaves();
  const { saves } = await start({ answer });
  pressBoth('sidebar');
  waiting[0].refuse({ code: 'internal' });
  await settle();
  waiting[1].refuse({ code: 'internal' });
  await settle();
  assert.deepEqual([inRail(), isWide(), said(), saves.length], [false, false, NOT_SAVED, 2]);
  // A choice made afterwards is saved as usual.
  tool('Collapse sidebar').click();
  assert.equal(saves.length, 3);
});

test('(−) after stop a refused save with a later choice draws, says and sends nothing', async () => {
  const { answer, waiting } = heldSaves();
  const { saves, app } = await start({ answer });
  pressBoth('sidebar');
  app.stop();
  const before = [side().className, part('main').className];
  waiting[0].refuse({ code: 'internal' });
  await settle();
  assert.deepEqual([side().className, part('main').className], before);
  assert.equal(said(), '');
  assert.equal(saves.length, 1);
});

test('(+) a project row says its state in words, and shows them in its title', async () => {
  const { host } = await start();
  const session = (state, status = null) => ({ session: 's1', state, agent: status && { status } });
  const cases = [
    ['web-shop', [session('ended', 'failed'), session('working'), session('working'), session('waiting')]],
    ['atlas', [session('working'), session('working'), session('waiting')]],
    ['tide', [session('waiting')]],
    ['api', [session('attention'), session('attention'), session('working')]],
    ['docs', [session('ended')]],
    ['odd', [session('no-such-state')]],
  ];
  const groups = cases.map(([name, sessions], i) => ({ ...groupOf(name, String(i).repeat(16)), sessions }));
  host.push({ ev: 'agents', data: snapshotOf(...groups) });
  const words = [
    'web-shop, failed, 3 live',
    'atlas, working, 3 live',
    'tide, waiting, 1 live',
    'api, 2 need you, 3 live',
    'docs, 0 live',
    'odd, 0 live',
  ];
  assert.deepEqual(names(rows()), words);
  assert.deepEqual(
    rows().map((el) => el.getAttribute('title')),
    words,
  );
});

test('(−) before the settings are read the width button says so', async () => {
  const answer = (op, _args, real) => (op === 'settings.get' ? new Promise(() => {}) : real());
  const { saves } = await start({ answer });
  const width = tool('Full width');
  assert.equal(isOff(width), true);
  assert.equal(width.querySelector('.why').textContent, 'The settings are not loaded yet.');
  width.click();
  assert.equal(said(), 'The settings are not loaded yet.');
  assert.deepEqual(saves, []);
});

test('(−) an unreadable sessions folder without a project does not claim there is none', async () => {
  const { host } = await start();
  host.push({ ev: 'agents', data: { ...EMPTY, sessions_readable: false } });
  assert.equal(part('.side-none').textContent, 'The projects could not be read.');
  host.push({ ev: 'agents', data: { ...BUSY, sessions_readable: false } });
  assert.equal(rows().length, 3);
  host.push({ ev: 'agents', data: EMPTY });
  assert.equal(part('.side-none').textContent, 'No projects yet.');
});

test('(+) the width button follows ui.pageWidth and saves the other one', async () => {
  const { saves, app } = await start();
  assert.equal(tool('Full width').querySelector('path').getAttribute('d'), ICONS.expand);
  tool('Full width').click();
  await settle();
  assert.deepEqual(saves, [{ ui: { pageWidth: 'full' } }]);
  assert.equal(app.store.get().settings.ui.pageWidth, 'full');
  assert.equal(tool('Compact width').querySelector('path').getAttribute('d'), ICONS.compress);
  tool('Compact width').click();
  await settle();
  assert.deepEqual(saves[1], { ui: { pageWidth: 'compact' } });
  assert.ok(tool('Full width'));
});

test('(−) a missing pageWidth key disables the width button with a reason', async () => {
  // A host that is older than the key.
  const answer = async (op, _args, real) => {
    const view = await real();
    if (op === 'settings.get') delete view.settings.ui.pageWidth;
    return view;
  };
  const { saves } = await start({ answer });
  const width = tool('Full width');
  assert.equal(isOff(width), true);
  assert.equal(width.disabled, false, 'it stays in the tab order');
  assert.equal(width.querySelector('.why').textContent, LATER);
  width.click();
  assert.equal(said(), LATER);
  assert.deepEqual(saves, []);
});

test('(+) the reason is a box by CSS alone: hidden until hover or focus, never taken from a screen reader', () => {
  const rules = sheet('widgets/sidebar/sidebar.css');
  const why = rules.filter((rule) => rule.selector.includes('.why'));
  const selectors = why.flatMap((rule) => rule.selector.split(/\s*,\s*/));
  for (const one of ['.side .btn:hover .why', '.side .btn:focus-visible .why']) assert.ok(selectors.includes(one), one);
  const decls = why.flatMap((rule) => rule.decls);
  assert.ok(decls.some(([name]) => name === 'clip-path'));
  const hides = ([name, value]) => name === 'visibility' || (name === 'display' && value === 'none');
  assert.deepEqual(decls.filter(hides), []);
});

test('(−) on a narrow window the toggle changes nothing and says why', async () => {
  const win = fakeWindow();
  win.media(NARROW, true);
  const { saves } = await start({ win });
  assert.equal(inRail(), true);
  const expand = tool('Expand sidebar');
  assert.equal(isOff(expand), true);
  assert.equal(expand.querySelector('.why').textContent, TOO_NARROW);
  expand.click();
  assert.equal(said(), TOO_NARROW);
  assert.equal(inRail(), true);
  assert.deepEqual(saves, []);
});

test('(+) the content scrolls apart from the sidebar, with padding', () => {
  const decls = (name, selector) =>
    Object.fromEntries(
      sheet(name)
        .filter((rule) => rule.selector === selector)
        .flatMap((rule) => rule.decls),
    );
  const main = decls('app/frame.css', '#app > main');
  assert.deepEqual([main.overflow, main.position, main.padding], ['auto', 'relative', 'var(--sp-6)']);
  assert.equal(decls('app/frame.css', '#app').height, '100vh');
  assert.equal(decls('widgets/sidebar/sidebar.css', '.side-scroll').overflow, 'auto');
});

test('(+) a wider window shows the saved sidebar again', async () => {
  const { saves, win } = await start();
  win.media(NARROW, true);
  assert.equal(inRail(), true);
  win.media(NARROW, false);
  assert.equal(inRail(), false);
  assert.equal(isOff(tool('Collapse sidebar')), false);
  assert.deepEqual(saves, []);
});

test('(+) in the rail every link keeps its name', async () => {
  await start();
  const all = () => names([...nav(), ...rows()]);
  const full = all();
  tool('Collapse sidebar').click();
  assert.equal(inRail(), true);
  assert.deepEqual(all(), full);
  // The label of the full view is the name, but for the counts.
  for (const el of nav()) {
    assert.ok(el.getAttribute('aria-label').startsWith(el.querySelector('.side-label').textContent));
  }
});

/** The controls of the sidebar that a tooltip can name, as `[name, tip, title]`. */
const tipped = () =>
  [...nav(), ...rows(), ...part('.side').querySelectorAll('button')].map((el) => [
    el.getAttribute('aria-label'),
    el.getAttribute('data-tip'),
    el.getAttribute('title'),
  ]);

test('(+) in the rail each link and icon button shows its name as a tooltip', async () => {
  const { host } = await start();
  tool('Collapse sidebar').click();
  assert.equal(inRail(), true);
  const all = tipped();
  assert.equal(all.length, 8 + 3 + 4);
  for (const [name, tip, title] of all) assert.deepEqual([tip, title], [name, null]);
  // A redraw and a busy button keep it.
  host.push({ ev: 'agents', data: snapshotOf(groupOf('atlas')) });
  assert.equal(rows()[0].getAttribute('data-tip'), rows()[0].getAttribute('aria-label'));
  tool('Add a project').click();
  assert.equal(tool('Add a project').getAttribute('data-tip'), 'Add a project');
});

test('(+) a window that turns narrow gets the tooltips, and a wide one drops them', async () => {
  const { win } = await start();
  win.media(NARROW, true);
  for (const [name, tip] of tipped()) assert.equal(tip, name);
  win.media(NARROW, false);
  for (const [, tip] of tipped()) assert.equal(tip, null);
});

test('(−) the full sidebar shows no tooltip, and the host line keeps its words', async () => {
  await start();
  for (const [, tip] of tipped()) assert.equal(tip, null);
  tool('Collapse sidebar').click();
  assert.equal(part('.side-host-words').textContent.startsWith('Host running'), true);
});

test('(+) the rail asks for its tooltips at the side, and the full sidebar does not', async () => {
  const { win } = await start();
  const sides = () =>
    [...nav(), ...rows(), ...part('.side').querySelectorAll('button')].map((el) => el.getAttribute('data-tip-side'));
  win.media(NARROW, true);
  assert.deepEqual([...new Set(sides())], ['right']);
  win.media(NARROW, false);
  assert.deepEqual([...new Set(sides())], [null]);
});

test('(−) a reason in the rail sits right below its button, where no side tooltip is', () => {
  const rules = sheet('widgets/sidebar/sidebar.css').filter(
    (rule) => rule.selector.includes('.side-rail') && rule.selector.includes('.why'),
  );
  const tops = rules.map((rule) => Object.fromEntries(rule.decls).top);
  assert.deepEqual(tops, ['100%']);
});

test('(+) Add a project opens the folder picker and is busy until it settles', async () => {
  let release;
  const command = (name, real) =>
    name === 'pick_folder'
      ? new Promise((resolve) => {
          release = () => resolve(real());
        })
      : real();
  const { sent } = await start({ command });
  const add = tool('Add a project');
  add.click();
  add.click();
  assert.equal(isOff(add), true);
  assert.equal(sent.filter((name) => name === 'pick_folder').length, 1);
  release();
  await settle();
  assert.equal(isOff(add), false);
  assert.equal(said(), '');
});

test('(−) a refused folder picker is said', async () => {
  const command = (name, real) => (name === 'pick_folder' ? Promise.reject({ code: 'internal' }) : real());
  await start({ command });
  tool('Add a project').click();
  await settle();
  assert.equal(said(), 'That did not work. Try again.');
  assert.equal(isOff(tool('Add a project')), false);
});

test('(+) + adds a project and says its name', async () => {
  for (const [added, words] of [
    [true, 'Added tide.'],
    [false, 'tide is already in the list.'],
  ]) {
    const answer = { project: { key: TIDE, name: 'tide', dir: '/demo/tide' }, added };
    const command = (name, real) => (name === 'pick_folder' ? Promise.resolve(answer) : real());
    await start({ command });
    tool('Add a project').click();
    await settle();
    assert.equal(said(), words);
  }
});

const FULL = 'The project list is full. Remove a project first.';
const UNREACHABLE = 'The host is not reachable. Try again.';
const NOT_WRITTEN = 'nika cannot change its settings file. Check it in Settings.';
const GENERIC = 'That did not work. Try again.';

/** The code and reason of each refusal of the picker, and what the page says to it. */
const REFUSALS = [
  ['not_found', undefined, 'That folder is not there.'],
  ['invalid', undefined, 'nika cannot use that folder. Choose another one.'],
  ['conflict', 'limit', FULL],
  ['conflict', 'config-full', "nika's settings file is full. The folder was not added."],
  ['conflict', 'dialog-open', 'A folder window is already open.'],
  ['conflict', undefined, GENERIC],
  ['unavailable', 'no-program', UNREACHABLE],
  ['unavailable', 'not-running', UNREACHABLE],
  ['unavailable', 'not-nika', UNREACHABLE],
  ['unavailable', 'setup', UNREACHABLE],
  ['unavailable', 'closed', UNREACHABLE],
  ['unavailable', 'connecting', UNREACHABLE],
  ['unavailable', 'busy', 'nika is busy. Try again in a moment.'],
  ['unavailable', undefined, NOT_WRITTEN],
  ['unavailable', 'something-else', GENERIC],
  ['unavailable', 'timeout', 'No answer yet. Look in the list before you try again.'],
  ['unsupported', 'proto', GENERIC],
];

test('(−) a refused folder says why and changes nothing', async () => {
  for (const [code, reason, words] of REFUSALS) {
    const command = (name, real) => (name === 'pick_folder' ? Promise.reject({ code, reason }) : real());
    await start({ command });
    const before = names(rows());
    tool('Add a project').click();
    await settle();
    assert.equal(said(), words, `${code} ${reason}`);
    assert.deepEqual(names(rows()), before);
    assert.equal(isOff(tool('Add a project')), false);
  }
});

test('(+) the first-run button says the added name, and why a folder is refused', async () => {
  const added = { project: { key: TIDE, name: 'tide', dir: '/demo/tide' }, added: true };
  for (const [outcome, words] of [
    [() => Promise.resolve(added), 'Added tide.'],
    [() => Promise.reject({ code: 'conflict', reason: 'limit' }), FULL],
    [() => Promise.reject({ code: 'internal' }), GENERIC],
    [() => Promise.resolve(null), ''],
  ]) {
    const command = (name, real) => (name === 'pick_folder' ? outcome() : real());
    await start({ scenario: 'empty', command });
    const first = part('main')
      .querySelectorAll('button')
      .find((el) => el.textContent.includes('Add a project'));
    first.click();
    await settle();
    assert.equal(said(), words);
  }
});

test('(+) the first run keeps the added name said, whenever the new list comes', async () => {
  const added = { project: { key: TIDE, name: 'tide', dir: '/demo/tide' }, added: true };
  const listed = { ev: 'agents', seq: 99, data: snapshotOf(groupOf('tide', TIDE)) };
  for (const listFirst of [true, false]) {
    let push;
    const command = (name, real) => {
      if (name !== 'pick_folder') return real();
      if (listFirst) push(listed);
      return Promise.resolve(added);
    };
    const { host } = await start({ scenario: 'empty', command });
    push = host.push;
    part('main')
      .querySelectorAll('button')
      .find((el) => el.textContent.includes('Add a project'))
      .click();
    await settle();
    if (!listFirst) push(listed);
    await settle();
    assert.equal(rows().length, 1);
    assert.equal(said(), 'Added tide.', `list first: ${listFirst}`);
  }
});

test('(−) after stop the window and a late save change nothing', async () => {
  const { answer, waiting } = heldSaves();
  const { app, win } = await start({ answer });
  assert.equal(win.count('change'), 1);
  tool('Collapse sidebar').click();
  app.stop();
  assert.equal(win.count('change'), 0);
  const kept = app.store.get().settings;
  waiting[0].refuse({ code: 'internal' });
  await settle();
  assert.equal(said(), '');
  assert.equal(app.store.get().settings, kept);
});
