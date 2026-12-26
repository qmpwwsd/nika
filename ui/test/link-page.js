// What link-states.test.js and page-faults.test.js share: the page booted over the fake host, and how to read it.
import { after, before, beforeEach } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { boot } from '../src/app/boot.js';
import { createBridge, h } from '../src/shared/index.js';
import { El, focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

export const OPS = JSON.parse(FIXTURES['ops.json']);

export const running = [];

/** Stops every page that is up and leaves an empty document, for the next one. */
export function reset() {
  for (const app of running.splice(0)) app.stop();
  focus.el = null;
  document.body.replaceChildren(h('div', { id: 'app' }));
}

/** Puts the fake DOM in for the tests of the file that calls it. */
export function withDom() {
  let restore;
  before(() => {
    restore = installDom({ getElementById: (id) => document.body.querySelector(`[id="${id}"]`) });
    El.prototype.scrollIntoView = () => {};
  });
  after(() => {
    delete El.prototype.scrollIntoView;
    restore();
  });
  beforeEach(reset);
}

export const settle = () => new Promise((resolve) => setImmediate(resolve));
export const part = (selector) => document.body.querySelector(selector);
export const parts = (selector) => document.body.querySelectorAll(selector);
export const pressable = (name) => parts('button').find((el) => el.querySelector('.btn-label')?.textContent === name);
export const lost = () => part('.banner-warn');
export const lostText = () => lost()?.querySelector('.banner-text').textContent ?? null;
export const said = () => part('[id="say"]').textContent;

/** A held call: `waiting` gets `{ land(), refuse(error) }` for each. */
export function holder() {
  const waiting = [];
  const hold = (real) =>
    new Promise((resolve, reject) => waiting.push({ land: (value) => resolve(value ?? real()), refuse: reject }));
  return { waiting, hold };
}

/**
 * The page over the fake host. `answer(op, args, real)` replaces what a host op answers, `command(name, args, real)`
 * any other call of the shell. `calls` records the ops and the shell's commands and window actions, in order.
 */
export async function start({ scenario = 'busy', hash = '', answer = null, command = null, sections = null } = {}) {
  const host = createFakeHost({ fixtures: FIXTURES, ops: OPS, scenario });
  const calls = [];
  const invoke = (name, args) => {
    const real = () => host.invoke(name, args);
    if (name === 'host_call') {
      calls.push(args.op);
      return answer ? answer(args.op, args.args, real) : real();
    }
    calls.push(name === 'window' ? args.action : name);
    return command ? command(name, args, real) : real();
  };
  const win = fakeWindow(hash);
  const bridge = createBridge({ invoke, listen: host.listen });
  const app = await boot({ bridge, doc: document, win, sections });
  running.push(app);
  await settle();
  const link = (state, reason = null, agents = null) =>
    host.push({ ev: 'shell.link', data: { state, reason, agents } });
  return { app, host, win, calls, link };
}
