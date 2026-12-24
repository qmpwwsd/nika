// No control is named by a tooltip alone: every button and link of the frame and of the sheet has words or an
// aria-label. The sheet asks for its files by the paths of the preview server, so those are resolved to ui/src here.
import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import { after, before, test } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { createBridge, h } from '../src/shared/index.js';
import { installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const SRC = new URL('../src', import.meta.url).href;
const ROLES = ['button', 'menuitem', 'switch', 'radio', 'tab', 'link'];
const HIDDEN = ['sr-only', 'visually-hidden'];

const isControl = (el) => el.tag === 'button' || el.tag === 'a' || ROLES.includes(el.getAttribute('role'));

/** The words a person sees in `el`. */
function words(el) {
  const unseen = el.hidden || el.getAttribute('aria-hidden') === 'true';
  if (unseen || el.className.split(' ').some((name) => HIDDEN.includes(name))) return '';
  return el.own + el.kids.map(words).join('');
}

/** Each control under `root` with no visible words and no `aria-label`, as its tag and class. */
function auditIconControls(root) {
  const named = (el) => Boolean(el.getAttribute('aria-label')?.trim() || words(el).trim());
  return root.all((el) => isControl(el) && !named(el)).map((el) => `${el.tag}.${el.className}`);
}

let restore;
before(() => {
  restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
});
after(() => restore());

const settle = () => new Promise((resolve) => setImmediate(resolve));

test('(−) the audit finds one without', () => {
  const root = h(
    'div',
    null,
    h('button', { class: 'bare', 'data-tip': 'Tip', title: 'Title' }, h('span', { 'aria-hidden': 'true' }, 'x')),
    h('a', { href: '#/a', class: 'quiet' }, h('span', { class: 'sr-only' }, 'x')),
    h('div', { role: 'menuitem', class: 'blank', 'aria-label': '  ' }),
    h('button', { 'aria-label': 'Named' }),
    h('button', null, 'Words'),
  );
  assert.deepEqual(auditIconControls(root), ['button.bare', 'a.quiet', 'div.blank']);
});

test('(+) no icon control in the frame or the sheet lacks a name', async () => {
  const host = createFakeHost({ fixtures: FIXTURES, ops: JSON.parse(FIXTURES['ops.json']), scenario: 'busy' });
  const win = fakeWindow();
  document.body.replaceChildren(h('div', { id: 'app' }));
  const app = await boot({ bridge: createBridge(host), doc: document, win });
  await settle();
  assert.ok(document.body.querySelectorAll('button').length > 2);
  assert.deepEqual(auditIconControls(document.body), []);
  win.media('(max-width: 56.25rem)', true);
  assert.deepEqual(auditIconControls(document.body), []);
  app.stop();

  const saved = {};
  const stubs = {
    window: fakeWindow(),
    CSSStyleSheet: class {
      cssRules = [];
      insertRule(rule) {
        this.cssRules.push({ cssText: rule });
      }
    },
    CSS: { supports: () => false },
    getComputedStyle: () => ({ getPropertyValue: () => '' }),
  };
  for (const [name, value] of Object.entries(stubs)) {
    saved[name] = globalThis[name];
    globalThis[name] = value;
  }
  document.styleSheets = [];
  const hooks = registerHooks({
    resolve: (specifier, context, next) =>
      specifier.startsWith('/') && context.parentURL?.endsWith('/dev/sheet.js')
        ? next(`${SRC}${specifier}`, context)
        : next(specifier, context),
  });
  try {
    document.body.replaceChildren(h('main', { id: 'sheet' }));
    await import('../dev/sheet.js');
    assert.deepEqual(auditIconControls(document.body), []);
    const openers = () => document.body.querySelectorAll('[aria-haspopup]');
    assert.ok(openers().length >= 3, 'the sheet shows menus and a popover');
    for (const opener of openers()) {
      opener.click();
      assert.equal(opener.getAttribute('aria-expanded'), 'true');
      assert.deepEqual(auditIconControls(document.body), []);
      opener.click();
    }
    assert.ok(document.body.querySelector('[data-tip]'), 'the sheet shows a tooltip');
    const inDialog = document.body.querySelectorAll('button').find((el) => el.textContent === 'Open dialog with menus');
    inDialog.click();
    const dialog = document.body.querySelector('dialog');
    assert.ok(dialog.querySelector('[aria-haspopup]') && dialog.querySelector('[data-tip]'));
    assert.deepEqual(auditIconControls(document.body), []);
  } finally {
    hooks.deregister();
    Object.assign(globalThis, saved);
  }
});
