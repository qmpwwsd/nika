// The command palette as a dialog, wired into the page: tested through boot over the fake host.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { after, before, beforeEach, test } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { createBridge, h } from '../src/shared/index.js';
import { parseSheet } from './contrast.js';
import { El, focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const OPS = JSON.parse(FIXTURES['ops.json']);
const EMPTY = JSON.parse(FIXTURES['snapshot-empty.json']);
const WEB = 'a'.repeat(16);

let restore;
const running = [];
const scrolled = [];
before(() => {
  restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
  El.prototype.scrollIntoView = function scrollIntoView(options) {
    scrolled.push([this, options]);
  };
});
after(() => {
  delete El.prototype.scrollIntoView;
  restore();
});
beforeEach(() => {
  for (const app of running.splice(0)) app.stop();
  scrolled.splice(0);
  focus.el = null;
  document.body.replaceChildren(h('div', { id: 'app' }));
});

const settle = () => new Promise((resolve) => setImmediate(resolve));
const part = (selector) => document.body.querySelector(selector);
const parts = (selector) => document.body.querySelectorAll(selector);
const input = () => part('.palette-input');
const options = () => parts('[role="option"]');
const labelOf = (option) => option.querySelector('.palette-label').textContent;
const shownLabels = () => options().map(labelOf);
const marked = () => options().filter((el) => el.getAttribute('aria-selected') === 'true');
const count = () => part('.palette').querySelector('[role="status"]').textContent;
const note = () => part('.palette-note');
const search = () => part('.topbar-search');

/** A keydown on `target`, with no modifier but those of `mods`. */
function press(target, key, mods = {}) {
  const event = {
    type: 'keydown',
    bubbles: true,
    defaultPrevented: false,
    isComposing: false,
    repeat: false,
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    getModifierState: () => false,
    ...mods,
    key,
  };
  target.dispatchEvent(event);
  return event;
}

/** Puts `text` into the search field, as typing does. */
function type(text) {
  input().value = text;
  input().dispatchEvent({ type: 'input', bubbles: true });
}

/** The page over the fake host; `answer(op, args, real)` may replace what a host op answers. */
async function start({ scenario = 'busy', answer = null, platform = 'MacIntel' } = {}) {
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario });
  const saves = [];
  const invoke = (name, args) => {
    const real = () => host.invoke(name, args);
    if (name !== 'host_call') return real();
    if (args.op === 'settings.set') saves.push(args.args.patch);
    return answer ? answer(args.op, args.args, real) : real();
  };
  const win = Object.assign(fakeWindow(), { navigator: { platform } });
  const app = await boot({ bridge: createBridge({ invoke, listen: host.listen }), doc: document, win });
  running.push(app);
  await settle();
  return { app, host, saves, win };
}

const withGroups = (...groups) => ({
  answer: (op, _args, real) => (op === 'snapshot.get' ? Promise.resolve({ ...EMPTY, groups }) : real()),
});
const group = (name, key = WEB) => ({ key, kind: 'project', name, dir: `~/w/${name}`, sessions: [] });

/** Opens the palette with its button. */
function open() {
  search().click();
  return input();
}

test('(+) the search button and Mod+K open it; Esc closes it and the focus returns', async () => {
  await start();
  // A click does not focus a button in every webview: the button is still where the focus goes back.
  open();
  assert.equal(document.activeElement, input());
  assert.equal(part('.dialog-title').textContent, 'Search or run a command');
  part('dialog').pressEscape();
  await settle();
  assert.equal(part('dialog'), null);
  assert.equal(document.activeElement, search());

  const link = part('.side-link');
  link.focus();
  assert.equal(press(link, 'k', { metaKey: true }).defaultPrevented, true);
  assert.equal(document.activeElement, input());
  part('dialog').pressEscape();
  await settle();
  assert.equal(document.activeElement, link);
});

test('(+) the field is a combobox over a list box, and the first option is marked', async () => {
  await start();
  const el = open();
  const list = part('[role="listbox"]');
  assert.equal(el.getAttribute('role'), 'combobox');
  assert.equal(el.getAttribute('aria-controls'), list.getAttribute('id'));
  assert.equal(el.getAttribute('aria-expanded'), 'true');
  assert.equal(el.getAttribute('aria-autocomplete'), 'list');
  assert.equal(el.getAttribute('aria-label'), 'Search or run a command');
  assert.equal(el.getAttribute('autocomplete'), 'off');
  assert.equal(el.getAttribute('spellcheck'), 'false');
  assert.equal(list.getAttribute('aria-label'), 'Results');
  assert.deepEqual(marked(), [options()[0]]);
  assert.equal(el.getAttribute('aria-activedescendant'), options()[0].getAttribute('id'));
  // The list is not read out as the dialog's description, and no count is said at opening.
  assert.equal(part('.palette').getAttribute('aria-describedby'), null);
  assert.equal(count(), '');
});

test('(+) each row names its group in a word and shows a project with its whole folder', async () => {
  await start(withGroups(group('web-shop')));
  open();
  type('web');
  const [row] = options();
  assert.equal(row.querySelector('.palette-detail').textContent, '~/w/web-shop');
  assert.equal(row.querySelector('.palette-kind').textContent, 'Project');
  assert.equal(row.getAttribute('title'), 'web-shop, ~/w/web-shop');
  type('');
  const kinds = new Set(options().map((el) => el.querySelector('.palette-kind').textContent));
  assert.deepEqual([...kinds], ['Page', 'Setting', 'Action', 'Project']);
});

test('(+) the arrows move the mark, scroll to it and leave Home and End to the text', async () => {
  await start();
  const el = open();
  const down = press(el, 'ArrowDown');
  assert.equal(down.defaultPrevented, true);
  assert.deepEqual(marked(), [options()[1]]);
  assert.equal(el.getAttribute('aria-activedescendant'), options()[1].getAttribute('id'));
  assert.deepEqual(scrolled.at(-1), [options()[1], { block: 'nearest' }]);
  press(el, 'ArrowUp');
  press(el, 'ArrowUp');
  assert.deepEqual(marked(), [options()[0]]);
  for (const key of ['Home', 'End']) assert.equal(press(el, key).defaultPrevented, false, key);
});

test('(+) a change of the text marks the first option and says the count', async () => {
  await start();
  const el = open();
  press(el, 'ArrowDown');
  type('settings:');
  assert.deepEqual(marked(), [options()[0]]);
  assert.equal(count(), '9 results');
  type('settings: term');
  assert.equal(count(), '1 result');
  type(' xyz ');
  assert.equal(count(), 'Nothing matches “xyz”');
  assert.equal(note().textContent, 'Nothing matches “xyz”');
  assert.equal(note().hidden, false);
  assert.equal(options().length, 0);
  assert.equal(el.getAttribute('aria-activedescendant'), null);
  assert.equal(el.getAttribute('aria-expanded'), 'false');
  type('about');
  assert.equal(note().hidden, true);
  assert.equal(el.getAttribute('aria-expanded'), 'true');
});

/** As in a browser, `children` of `el` is a collection with indexes, a length and an iterator, but no Array methods. */
function asCollection(el) {
  const elements = () => el.kids.filter((kid) => kid.tag !== '#text');
  const collection = () => ({
    ...elements(),
    length: elements().length,
    [Symbol.iterator]: () => elements()[Symbol.iterator](),
  });
  Object.defineProperty(el, 'children', { get: collection, configurable: true });
}

test('(+) the mark works on the collection a browser gives, which is no array', async () => {
  await start();
  const el = open();
  asCollection(part('[role="listbox"]'));
  type('agents');
  press(el, 'ArrowDown');
  assert.deepEqual(marked(), [options()[1]]);
});

test('(+) past 50 results a last line in words, which is no option', async () => {
  const many = Array.from({ length: 60 }, (_, i) => group(`p${i}`, String(i).padStart(16, '0')));
  await start(withGroups(...many));
  open();
  type('');
  const total = Number(count().split(' ')[0]);
  assert.ok(total > 60);
  assert.equal(options().length, 50);
  assert.equal(note().textContent, `Showing 50 of ${total}.`);
  assert.equal(part('[role="listbox"]').contains(note()), false);
});

test('(+) Enter runs the marked entry once and closes', async () => {
  const { app } = await start();
  open();
  type('agents');
  const event = press(input(), 'Enter');
  assert.equal(event.defaultPrevented, true);
  assert.equal(part('dialog'), null);
  assert.equal(app.router.current().page, 'agents');
  // The dialog closed first, so the page's own focus wins.
  assert.equal(document.activeElement, part('main').querySelector('h1'));
});

test('(+) a click runs that option; the pointer alone moves no mark', async () => {
  const { app } = await start();
  open();
  const row = options().find((el) => labelOf(el) === 'Reports');
  row.dispatchEvent({ type: 'pointerover', bubbles: true });
  assert.deepEqual(marked(), [options()[0]]);
  row.click();
  assert.equal(part('dialog'), null);
  assert.equal(app.router.current().page, 'reports');
});

test('(−) Enter with no match does nothing', async () => {
  const { app } = await start();
  open();
  type('zzz');
  press(input(), 'Enter');
  assert.ok(part('dialog'));
  assert.equal(app.router.current().page, 'dashboard');
});

test('(−) while an input method composes, its keys are left alone', async () => {
  const { app } = await start();
  open();
  type('agents');
  for (const key of ['Enter', 'ArrowDown']) {
    assert.equal(press(input(), key, { isComposing: true }).defaultPrevented, false, key);
  }
  // WebKit sends the Enter that confirms a composition with `isComposing` false.
  assert.equal(press(input(), 'Enter', { keyCode: 229 }).defaultPrevented, false, '229');
  assert.ok(part('dialog'));
  assert.equal(app.router.current().page, 'dashboard');
});

test('(−) a held Enter runs nothing; held arrows go on moving the mark', async () => {
  const { app } = await start();
  open();
  press(input(), 'ArrowDown', { repeat: true });
  assert.deepEqual(marked(), [options()[1]]);
  assert.equal(press(input(), 'Enter', { repeat: true }).defaultPrevented, true);
  assert.ok(part('dialog'));
  assert.equal(app.router.current().page, 'dashboard');
});

test('(−) the list takes no focus, by Tab or by a press on it', async () => {
  await start();
  open();
  assert.equal(part('[role="listbox"]').getAttribute('tabindex'), '-1');
  for (const target of [part('[role="listbox"]'), options()[1]]) {
    const event = { type: 'mousedown', bubbles: true, defaultPrevented: false };
    target.dispatchEvent(event);
    assert.equal(event.defaultPrevented, true);
  }
});

test('(−) Mod+K while it is open makes no second palette', async () => {
  for (const [platform, mods] of [
    ['MacIntel', { metaKey: true }],
    ['Linux x86_64', { ctrlKey: true }],
  ]) {
    const { app } = await start({ platform });
    press(part('.side-link'), 'k', mods);
    assert.equal(parts('dialog').length, 1, platform);
    press(input(), 'k', mods);
    assert.equal(parts('dialog').length, 1, platform);
    app.stop();
  }
});

test('(−) a theme pressed after the link dropped is refused in words', async () => {
  const { host, saves } = await start();
  open();
  type('dark theme');
  host.scenario('offline');
  await settle();
  press(input(), 'Enter');
  await settle();
  assert.deepEqual(saves, [{ ui: { theme: 'dark' } }]);
  assert.equal(part('[id="say"]').textContent, 'That did not work. Try again.');
  assert.notEqual(document.documentElement.getAttribute('data-theme'), 'dark');
});

test('(+) a theme entry saves the setting and the page takes it', async () => {
  const { saves } = await start();
  open();
  type('dark theme');
  press(input(), 'Enter');
  await settle();
  assert.deepEqual(saves, [{ ui: { theme: 'dark' } }]);
  assert.equal(document.documentElement.getAttribute('data-theme'), 'dark');
  assert.equal(document.activeElement, search());
  // The theme that is on has no entry for itself.
  open();
  type('theme');
  assert.deepEqual(shownLabels(), ['Use the light theme', 'Follow the system theme']);
});

test('(−) a refused theme is said and nothing is thrown', async () => {
  await start({
    answer: (op, _args, real) => (op === 'settings.set' ? Promise.reject({ code: 'invalid' }) : real()),
  });
  open();
  type('dark theme');
  press(input(), 'Enter');
  await settle();
  assert.equal(part('[id="say"]').textContent, 'That did not work. Try again.');
});

test('(−) without the link there is no theme entry', async () => {
  const { host } = await start();
  host.push({ ev: 'shell.link', data: { state: 'offline', reason: 'no-host', agents: null } });
  open();
  type('theme');
  assert.equal(options().length, 0);
  type('sidebar');
  assert.deepEqual(shownLabels(), ['Show or hide the sidebar']);
});

test('(+) the sidebar entry hides it, and the shortcuts entry hands on the opener', async () => {
  await start();
  open();
  type('sidebar');
  press(input(), 'Enter');
  assert.ok(part('.side').className.includes('side-rail'));
  open();
  type('keyboard');
  press(input(), 'Enter');
  assert.equal(parts('dialog').length, 1);
  assert.equal(part('.dialog-title').textContent, 'Keyboard shortcuts');
  assert.match(part('dialog').textContent, /Search or run a command/);
  part('dialog').pressEscape();
  await settle();
  assert.equal(document.activeElement, search());
});

test('(+) before the first snapshot it lists pages and actions', async () => {
  await start({ scenario: 'loading' });
  open();
  const kinds = new Set(options().map((el) => el.querySelector('.palette-kind').textContent));
  assert.deepEqual([...kinds], ['Page', 'Setting', 'Action']);
  assert.ok(!shownLabels().includes('Use the dark theme'));
});

test('(−) a project that went away since the opening opens its route without an error', async () => {
  const { app, host } = await start(withGroups(group('web-shop')));
  open();
  type('web-shop');
  host.push({ ev: 'agents', data: EMPTY });
  press(input(), 'Enter');
  assert.deepEqual([app.router.current().page, app.router.current().id], ['projects', WEB]);
  // There is no "not there" state yet: it is the page every project has.
  assert.ok(part('main').querySelector('h1'));
});

test('(−) a hostile project name is text', async () => {
  await start(withGroups(group('<img src=x onerror=alert(1)>')));
  open();
  type('<img');
  assert.deepEqual(shownLabels(), ['<img src=x onerror=alert(1)>']);
  assert.equal(part('dialog').querySelector('img'), null);
});

test('(−) stop closes an open palette and leaves no listener', async () => {
  const before = document.count();
  const { app } = await start();
  open();
  app.stop();
  running.splice(0);
  assert.equal(part('dialog'), null);
  assert.equal(document.count(), before);
});

test('(+) the sheet cuts long words, marks by a line and keeps the targets', () => {
  const css = fs.readFileSync(new URL('../src/features/palette/palette.css', import.meta.url), 'utf8');
  const of = (selector) =>
    Object.fromEntries(
      parseSheet(css)
        .rules.filter((rule) => rule.selector === selector)
        .flatMap((rule) => rule.decls),
    );
  for (const selector of ['.palette-label', '.palette-detail']) assert.equal(of(selector)['text-overflow'], 'ellipsis');
  const chosen = of('.palette-option[aria-selected="true"]');
  assert.equal(chosen['border-inline-start'], '2px solid var(--accent)');
  assert.equal(chosen['margin-inline-start'], '0');
  // Forced colours draw every border: the others have none and make up its 2 px with a margin.
  const others = of('.palette-option');
  assert.deepEqual(
    [others.border, others['border-inline-start'], others['margin-inline-start']],
    [undefined, undefined, '2px'],
  );
  assert.equal(of('.palette-option')['min-height'], '32px');
});
