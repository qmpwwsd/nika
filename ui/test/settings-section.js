// One section of Settings drawn alone, over its own draft and store, for the tests of the sections.
import { FIXTURES } from '../dev/fixtures.gen.js';
import { createDraft } from '../src/features/settings-draft/index.js';
import { createStore, h } from '../src/shared/index.js';

const json = (name) => JSON.parse(FIXTURES[name]);

export const MODELS = json('models.json').models;
export const MODES = json('modes.json').modes;

/** The settings of the fixtures with the keys the host still lacks, then `patch`, one level of groups. */
export function document_(patch = {}) {
  const doc = json('settings.json').settings;
  for (const layer of [json('settings-awaits.json'), patch]) {
    for (const [key, value] of Object.entries(layer)) {
      doc[key] = typeof value === 'object' && value !== null ? { ...doc[key], ...value } : value;
    }
  }
  return doc;
}

const drawn = [];

/** Call in beforeEach(). */
export function clear() {
  for (const made of drawn.splice(0)) for (const row of made.rows) row.stop();
}

/** Draws `section`; `state` is what the store holds, `ctx` adds to what the section is given. */
export function draw(section, { patch = {}, state = {}, ctx = {} } = {}) {
  const doc = document_(patch);
  const draft = createDraft(doc);
  const store = createStore({ settings: doc, models: MODELS, modes: MODES, shell: null, failed: {}, ...state });
  const made = section.render({ draft, store, bridge: null, readShell: async () => {}, ...ctx });
  drawn.push(made);
  document.body.replaceChildren(h('div', null, made.el));
  return { ...made, draft, store, doc };
}

/** The row with the title `name`. */
export function rowOf(made, name) {
  const found = made.rows.find((row) => row.el.querySelector('.set-title').textContent === name);
  if (!found) throw new Error(`no row ${name}`);
  return found;
}

export const titleOf = (row) => row.el.querySelector('.set-title').textContent;
export const hintOf = (row) => row.el.querySelector('.set-hint').textContent;
export const radios = (row) => row.el.querySelectorAll('[role="radio"]');
export const radio = (row, name) => radios(row).find((el) => el.querySelector('.segment-label').textContent === name);
export const selectOf = (row) => row.el.querySelector('select');
export const optionsOf = (row) => row.el.querySelectorAll('option').map((el) => el.textContent);

/** Chooses `value` in the select of `row`, as a user does. */
export function choose(row, value) {
  const el = selectOf(row);
  el.value = value;
  el.fire('change');
}
