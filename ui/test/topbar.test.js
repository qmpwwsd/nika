// The top bar (count pills, search, bell slot) and the page width, mostly through boot over the fake host.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { after, before, beforeEach, test } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { createBridge, createStore, h, ICONS } from '../src/shared/index.js';
import { createTopbar } from '../src/widgets/topbar/index.js';
import { parseSheet } from './contrast.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const OPS = JSON.parse(FIXTURES['ops.json']);
const BUSY = JSON.parse(FIXTURES['snapshot-busy.json']);
const EMPTY = JSON.parse(FIXTURES['snapshot-empty.json']);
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
const header = () => part('header');
const needsPill = () => part('.pill-needs');
const workingPill = () => part('.pill-working');
const texts = () => parts('.pill').map((el) => el.textContent);
const names = () => parts('.pill').map((el) => el.getAttribute('aria-label'));
const main = () => part('main');

async function start({ scenario = 'busy', hash = '', awaits = true, answer = null } = {}) {
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario, awaits });
  const invoke = (name, args) => {
    const real = () => host.invoke(name, args);
    return name === 'host_call' && answer ? answer(args.op, args.args, real) : real();
  };
  const win = fakeWindow(hash);
  const app = await boot({ bridge: createBridge({ invoke, listen: host.listen }), doc: document, win });
  running.push(app);
  await settle();
  const link = (state) => host.push({ ev: 'shell.link', data: { state, reason: null, agents: null } });
  const push = (...groups) => host.push({ ev: 'agents', data: { ...EMPTY, groups } });
  return { app, host, win, link, push };
}

/** A group of `n` sessions of each state in `states`. */
function group(states, { key = 'a'.repeat(16), kind = 'project', name = 'web-shop' } = {}) {
  const sessions = Object.entries(states).flatMap(([state, n]) =>
    Array.from({ length: n }, (_, i) => ({ session: `${state}-${i}`, state, agent: null })),
  );
  return { key, kind, name, sessions };
}

test('(+) pills of the busy snapshot', async () => {
  await start();
  assert.deepEqual(texts(), ['2 need you', '5 working · 3 projects']);
  assert.deepEqual(names(), texts());
  for (const pill of parts('.pill')) assert.equal(pill.getAttribute('href'), '#/agents');
  assert.equal(needsPill().querySelector('.pill-dot').getAttribute('aria-hidden'), 'true');
  assert.equal(workingPill().querySelector('.pill-dot'), null);
  assert.equal(header().className, 'topbar topbar-on');
});

test('(+) one is singular', async () => {
  const { push } = await start();
  push(group({ attention: 1, working: 1 }));
  assert.deepEqual(texts(), ['1 needs you', '1 working · 1 project']);
});

test('(+) work in folders only names no projects', async () => {
  const { push } = await start();
  push(group({ working: 2 }, { kind: 'folder' }));
  assert.deepEqual(texts(), ['2 working']);
});

test('(−) nothing needs you: no pill', async () => {
  const { push } = await start();
  push(group({ working: 1 }));
  assert.equal(needsPill(), null);
  assert.equal(workingPill().textContent, '1 working · 1 project');
});

test('(+) a count above 99 reads 99+', async () => {
  const { push } = await start();
  push(group({ attention: 120, working: 100 }));
  assert.deepEqual(texts(), ['99+ need you', '99+ working · 1 project']);
  assert.deepEqual(names(), ['99+ need you, 120 in all', '99+ working · 1 project, 100 in all']);
});

test('(+) sidebar, topbar and page show the same number', async () => {
  const { push } = await start();
  push(group({ attention: 2 }), group({ attention: 1 }, { key: 'b'.repeat(16), name: 'tide-api' }));
  assert.equal(needsPill().textContent, '3 need you');
  assert.equal(part('.side-badge').textContent, '3');
  const rows = parts('.side-project').map((el) => el.getAttribute('aria-label'));
  assert.deepEqual(rows, ['web-shop, 2 need you, 2 live', 'tide-api, 1 needs you, 1 live']);
  // No page has content of its own yet, so main draws no number that could differ.
  assert.doesNotMatch(main().textContent, /\d/);
});

test('(+) offline keeps the last counts and says so', async () => {
  const { link } = await start();
  for (const state of ['offline', 'mismatch', 'connecting']) {
    link(state);
    assert.deepEqual(texts(), ['2 need you', '5 working · 3 projects'], state);
    assert.deepEqual(names(), ['2 need you, last known', '5 working · 3 projects, last known'], state);
    for (const pill of parts('.pill')) {
      assert.equal(pill.getAttribute('title'), 'Last known', state);
      assert.ok(pill.className.split(' ').includes('pill-stale'), state);
    }
  }
  link('online');
  // Last known until the new snapshot is there.
  await settle();
  assert.deepEqual(names(), ['2 need you', '5 working · 3 projects']);
  assert.equal(needsPill().getAttribute('title'), null);
  assert.ok(!needsPill().className.includes('pill-stale'));
});

test('(+) a changed number keeps the pill, and focus on it', async () => {
  const { push } = await start();
  const pill = needsPill();
  pill.focus();
  push(group({ attention: 7 }));
  assert.equal(needsPill(), pill);
  assert.equal(focus.el, pill);
  assert.equal(pill.textContent, '7 need you');
});

test('(+) focus on a pill that goes away moves to the heading of main', async () => {
  const { push } = await start();
  needsPill().focus();
  push(group({ working: 1 }));
  assert.equal(focus.el, main().querySelector('h1'));
  // Also when the same snapshot draws another page state, with another heading.
  workingPill().focus();
  push();
  assert.equal(focus.el, main().querySelector('h1'));
});

test('(−) a pill that goes away without focus moves no focus', async () => {
  const { push } = await start();
  push(group({ working: 1 }));
  assert.equal(focus.el, null);
});

test('(+) the pills come back in their order', async () => {
  const { push } = await start();
  push(group({ working: 1 }));
  push(group({ working: 1, attention: 1 }));
  assert.deepEqual(texts(), ['1 needs you', '1 working · 1 project']);
});

/** The top bar alone, over a store that has no snapshot. */
function alone(options = {}) {
  const store = createStore({ snapshot: null, link: { state: 'connecting' } });
  const bar = createTopbar({ store, ...options });
  document.body.append(bar.el);
  return bar;
}

// The frame always has a bell, so a header that takes no room is checked without the frame.
test('(−) without pills, search and bell the header takes no room', () => {
  const bar = alone();
  const store = createStore({ snapshot: { groups: [group({ waiting: 1 })] }, link: { state: 'online' } });
  const waiting = createTopbar({ store });
  for (const { el } of [bar, waiting]) {
    assert.equal(el.querySelector('a'), null);
    assert.equal(el.className, 'topbar');
  }
});

test('(−) no snapshot: no pills', async () => {
  assert.equal(alone().el.className, 'topbar');
  assert.equal(parts('.pill').length, 0);
  document.body.replaceChildren(h('div', { id: 'app' }));
  await start({ scenario: 'loading' });
  assert.equal(parts('.pill').length, 0);
});

test('(−) no search button and no hint without a handler', () => {
  const bar = alone({ searchHint: { text: '⌘K', aria: 'Meta+K' } });
  assert.equal(bar.el.querySelector('button'), null);
  assert.ok(!bar.el.textContent.includes('K'));
  assert.equal(bar.el.className, 'topbar');
});

test('(+) the search button shows the hint it is given', () => {
  let pressed = 0;
  const bar = alone({ searchHint: { text: 'Ctrl K', aria: 'Control+K' }, onSearch: () => pressed++ });
  const search = bar.el.querySelector('button');
  assert.equal(search.getAttribute('aria-keyshortcuts'), 'Control+K');
  assert.equal(search.querySelector('.topbar-hint').textContent, 'Ctrl K');
  assert.equal(search.querySelector('.topbar-hint').getAttribute('aria-hidden'), 'true');
  assert.equal(search.accName, 'Search or run a command');
  assert.equal(search.querySelector('path').getAttribute('d'), ICONS.search);
  assert.equal(bar.el.className, 'topbar topbar-on');
  search.click();
  assert.equal(pressed, 1);
});

test('(−) without a hint the search button names no key', () => {
  const search = alone({ onSearch: () => {} }).el.querySelector('button');
  assert.equal(search.getAttribute('aria-keyshortcuts'), null);
  assert.equal(search.querySelector('.topbar-hint'), null);
});

test('(+) the bell stands last; stop ends the redraws', () => {
  const store = createStore({ snapshot: null, link: { state: 'online' } });
  const bell = h('span', { class: 'bell' });
  const bar = createTopbar({ store, bell });
  assert.equal(bar.el.children.at(-1), bell);
  assert.equal(bar.el.className, 'topbar topbar-on');
  bar.stop();
  store.set({ snapshot: BUSY });
  assert.equal(bar.el.querySelector('a'), null);
});

test('(+) page width follows the setting', async () => {
  const { app } = await start();
  assert.equal(main().className, 'compact');
  app.store.set({ settings: { ...app.store.get().settings, ui: { pageWidth: 'full' } } });
  assert.equal(main().className, 'full');
  app.store.set({ settings: { ...app.store.get().settings, ui: {} } });
  assert.equal(main().className, 'compact');
});

test('(−) a missing pageWidth key or no settings is compact', async () => {
  // A host that is older than the key.
  const answer = async (op, _args, real) => {
    const view = await real();
    if (op === 'settings.get') delete view.settings.ui.pageWidth;
    return view;
  };
  await start({ answer });
  assert.equal(main().className, 'compact');
  running.splice(0)[0].stop();
  document.body.replaceChildren(h('div', { id: 'app' }));
  await start({ scenario: 'loading' });
  assert.equal(main().className, 'compact');
});

test('(+) the width follows the choice at once, and a refusal puts it back', async () => {
  let refuse;
  const answer = (op, _args, real) =>
    op === 'settings.set'
      ? new Promise((_resolve, reject) => {
          refuse = reject;
        })
      : real();
  await start({ answer });
  const heading = main().querySelector('h1');
  part('.side').querySelector('[aria-label="Full width"]').click();
  assert.equal(main().className, 'full');
  assert.equal(main().querySelector('h1'), heading, 'the content is not built again');
  refuse({ code: 'internal' });
  await settle();
  assert.equal(main().className, 'compact');
  assert.equal(part('[id="say"]').textContent, 'Could not save the setting. It is back as it was.');
});

const declsOf = (rules, selector) =>
  Object.fromEntries(rules.filter((rule) => rule.selector === selector).flatMap((rule) => rule.decls));

test('(+) compact limits what main holds, and the scrollbar stays at the edge', () => {
  const rules = sheet('app/frame.css');
  const held = declsOf(rules, ':where(#app > main.compact) > *');
  assert.deepEqual(held, { 'max-width': 'var(--w-page)', 'margin-inline': 'auto' });
  assert.equal(declsOf(rules, '#app > main')['max-width'], undefined);
});

test('(+) the header spans the content and the sidebar keeps the full height', () => {
  const rules = sheet('app/frame.css');
  assert.deepEqual(declsOf(rules, '#app > header'), { 'grid-column': '2', 'grid-row': '1' });
  assert.deepEqual(declsOf(rules, '#app > .side'), { 'grid-column': '1', 'grid-row': '1 / -1' });
});

test('(+) only the dot of need you pulses, in 1.8 s, and base.css stills it', () => {
  const rules = sheet('widgets/topbar/topbar.css');
  const moving = rules.filter((rule) => rule.decls.some(([name]) => /^(animation|transition)/.test(name)));
  // The second rule stills the first for a stale pill: a pulse means "live".
  assert.deepEqual(
    moving.map((rule) => rule.selector),
    ['.pill-needs .pill-dot', '.pill-stale .pill-dot'],
  );
  assert.match(declsOf(rules, '.pill-needs .pill-dot').animation, /^topbar-pulse 1\.8s .*infinite$/);
  assert.ok(rules.some((rule) => rule.at.includes('@keyframes topbar-pulse')));
  // The rule for less motion is the universal one of base.css; css.test.js holds its values.
  const still = sheet('styles/base.css').filter((rule) => rule.at.includes('@media (prefers-reduced-motion: reduce)'));
  assert.equal(still[0].selector, '*, *::before, *::after, ::backdrop');
});

test('(−) the dot of a stale pill does not pulse', () => {
  const rules = sheet('widgets/topbar/topbar.css');
  assert.deepEqual(declsOf(rules, '.pill-stale .pill-dot'), { animation: 'none' });
  // Both rules weigh the same, so the later one wins.
  const at = (selector) => rules.findIndex((rule) => rule.selector === selector);
  assert.ok(at('.pill-stale .pill-dot') > at('.pill-needs .pill-dot'));
});

test('(+) pills are 24 px high, dimmed by a muted colour and not by opacity', () => {
  const rules = sheet('widgets/topbar/topbar.css');
  assert.equal(declsOf(rules, '.pill')['min-height'], '24px');
  const stale = declsOf(rules, '.pill-stale');
  assert.equal(stale.color, 'var(--text-muted)');
  assert.equal(stale.background, 'var(--surface-2)');
  assert.equal(stale.opacity, undefined);
  assert.equal(declsOf(rules, '.topbar-slot').display, 'contents');
});
