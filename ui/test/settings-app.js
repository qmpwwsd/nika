// The page over the fake host, on Settings, for the tests of the Settings page. Its sections are the real ones; three
// of them get rows, since the real rows come later.
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { SECTIONS } from '../src/pages/settings/sections.js';
import { createBridge, h } from '../src/shared/index.js';
import { segmentedRow, selectRow, stepperRow } from '../src/widgets/settings-rows/index.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

const OPS = JSON.parse(FIXTURES['ops.json']);

const choices = (...values) => values.map((value) => ({ value, label: value }));

const holds = (rows) => ({
  el: h(
    'div',
    null,
    rows.map((row) => row.el),
  ),
  rows,
});

const ROWS = {
  general: ({ draft }) =>
    holds([segmentedRow({ title: 'Theme', path: 'ui.theme', options: choices('system', 'light', 'dark'), draft })]),
  agents: ({ draft }) =>
    holds([stepperRow({ title: 'Agents', path: 'limits.maxAgents', min: 1, max: 8, step: 1, unit: '', draft })]),
  terminal: ({ draft }) =>
    holds([
      selectRow({ title: 'Engine', path: 'terminal.engine', options: choices('xterm', 'ghostty'), draft }),
      selectRow({ title: 'Lacking', path: 'terminal.lacking', options: choices('a'), draft }),
    ]),
};

export const testSections = SECTIONS.map((section) =>
  Object.hasOwn(ROWS, section.id) ? { ...section, render: ROWS[section.id] } : section,
);

/** Call in before(); returns the restore for after(). */
export function mountDom() {
  const restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
  return restore;
}

const running = [];

/** Call in beforeEach(). */
export function reset() {
  for (const app of running.splice(0)) app.stop();
  focus.el = null;
  document.body.replaceChildren(h('div', { id: 'app' }));
}

export const settle = () => new Promise((resolve) => setImmediate(resolve));
export const part = (selector) => document.body.querySelector(selector);
export const parts = (selector) => document.body.querySelectorAll(selector);
export const tab = (name) => parts('[role="tab"]').find((el) => el.querySelector('.tab-label').textContent === name);
export const selected = () =>
  parts('[role="tab"]')
    .filter((el) => el.getAttribute('aria-selected') === 'true')
    .map((el) => el.querySelector('.tab-label').textContent);
export const sectionHeading = () => part('.set-panel').querySelector('h2');
/** The button of the page with the words `name`. */
export const pressable = (name, root = document.body) =>
  root.querySelectorAll('button').find((el) => el.querySelector('.btn-label')?.textContent === name);
export const bar = () => part('.set-bar');

/**
 * The page over the fake host. `answer(op, args, real)` may replace what a host op answers, `shell(action, real)` what
 * the shell's window answers; `saves` records the patches that were sent.
 */
export async function start(asked = {}) {
  const { hash = '#/settings', scenario = 'busy', answer = null, shell = null, sections = testSections } = asked;
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario });
  const ops = [];
  const saves = [];
  const invoke = (command, args) => {
    if (command === 'window' && shell) return shell(args.action, () => host.invoke(command, args));
    if (command !== 'host_call') return host.invoke(command, args);
    ops.push(args.op);
    if (args.op === 'settings.set') saves.push(args.args.patch);
    const real = () => host.invoke(command, args);
    return answer ? answer(args.op, args.args, real) : real();
  };
  const win = fakeWindow(hash);
  const app = await boot({ bridge: createBridge({ invoke, listen: host.listen }), doc: document, win, sections });
  running.push(app);
  await settle();
  const link = (state, agents = null) => host.push({ ev: 'shell.link', data: { state, reason: null, agents } });
  return { app, host, win, ops, saves, link };
}
