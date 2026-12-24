// The Settings page: its sections, its address, the marks, the states without settings and what is above the panel.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { pageOf, SECTIONS } from '../src/pages/settings/sections.js';
import { focus } from './fake-dom.js';
import {
  mountDom,
  part,
  parts,
  pressable,
  reset,
  sectionHeading,
  selected,
  settle,
  start,
  tab,
  testSections,
} from './settings-app.js';

let restore;
before(() => {
  restore = mountDom();
});
after(() => restore());
beforeEach(reset);

const SETTINGS = JSON.parse(FIXTURES['settings.json']).settings;
const AWAITS = JSON.parse(FIXTURES['settings-awaits.json']);

// The paths of the tables of Tasks 6 and 7.
const PATHS = {
  general: ['ui.theme', 'ui.pageWidth', 'ui.density', 'ui.singleKeyShortcuts', 'host.afterRestart'],
  models: ['models.orchestrator', 'models.reasoner', 'models.builder', 'models.scout'],
  permissions: ['permissionMode'],
  agents: ['limits.maxAgents', 'ui.sessionView'],
  compact: ['compaction.enabled', 'compaction.pct', 'compaction.window'],
  notifications: ['notifications.needsYou', 'notifications.workflowFailed'],
  integrations: ['remoteControl.enabled', 'remoteControl.prefix', 'attachments.keepDays'],
  terminal: ['terminal.engine', 'terminal.theme'],
  about: [],
};
/** Keys of the document that have no row here. */
const WITHOUT = ['defaults.plugins', 'defaults.skills', 'rules.localTemplate', 'ui.sidebar'];

const leaves = (doc) =>
  Object.entries(doc).flatMap(([key, value]) =>
    typeof value === 'object' && value !== null ? Object.keys(value).map((sub) => `${key}.${sub}`) : [key],
  );

test('(+) every setting path belongs to exactly one page', () => {
  assert.deepEqual(Object.fromEntries(SECTIONS.map((section) => [section.id, section.paths])), PATHS);
  const all = Object.values(PATHS).flat();
  assert.equal(new Set(all).size, all.length);
  const doc = [...new Set([...leaves(SETTINGS), ...leaves(AWAITS)])].filter((path) => !WITHOUT.includes(path));
  assert.deepEqual(
    doc.filter((path) => !all.includes(path)),
    [],
  );
  for (const path of all) assert.ok(pageOf(path), path);
});

test('(−) a path of no page has none', () => {
  for (const path of ['ui.sidebar', 'constructor', '__proto__', '', 'ui']) assert.equal(pageOf(path), null, path);
});

test('(+) the sections are stubs until their pages come', () => {
  const filled = ['general', 'models', 'permissions', 'agents'];
  for (const section of SECTIONS.filter((one) => !filled.includes(one.id))) {
    const made = section.render({});
    assert.deepEqual(made.rows, [], section.id);
    assert.equal(made.el.textContent, 'These settings come with the next step.');
  }
});

test('(+) #/settings shows General under the line of the page', async () => {
  await start();
  assert.equal(part('h1').textContent, 'Settings');
  assert.equal(part('.set-intro').textContent, "Defaults for every project. A project's own settings win over these.");
  assert.equal(document.title, 'Settings · nika');
  assert.deepEqual(selected(), ['General']);
  assert.equal(sectionHeading().textContent, 'General');
  assert.equal(part('[role="tablist"]').getAttribute('aria-orientation'), 'vertical');
  assert.equal(parts('[role="tab"]').length, 9);
  assert.ok(parts('[role="tab"]').every((el) => el.querySelector('svg')));
  assert.equal(part('select').getAttribute('aria-label'), 'Section');
});

test('(+) #/settings/terminal opens Terminal and the tab is chosen', async () => {
  await start({ hash: '#/settings/terminal' });
  assert.deepEqual(selected(), ['Terminal']);
  assert.equal(sectionHeading().textContent, 'Terminal');
  assert.equal(part('select').value, 'terminal');
});

test('(−) an unknown section shows General', async () => {
  await start({ hash: '#/settings/nope' });
  assert.deepEqual(selected(), ['General']);
  assert.equal(sectionHeading().textContent, 'General');
});

test('(+) a tab change adds no history entry, keeps the focus and redraws nothing', async () => {
  const { win } = await start();
  const heading = part('h1');
  const list = part('[role="tablist"]');
  tab('Terminal').focus();
  tab('Terminal').click();
  assert.equal(win.location.hash, '#/settings/terminal');
  assert.deepEqual(win.replaced, ['#/settings/terminal']);
  assert.deepEqual(win.pushed, []);
  assert.equal(focus.el, tab('Terminal'));
  assert.equal(part('h1'), heading);
  assert.equal(part('[role="tablist"]'), list);
  assert.equal(document.title, 'Settings · nika');
  assert.equal(sectionHeading().textContent, 'Terminal');
});

test('(+) the select changes the section as the tabs do', async () => {
  const { win } = await start();
  const select = part('select');
  select.focus();
  select.value = 'agents';
  select.fire('change');
  assert.equal(win.location.hash, '#/settings/agents');
  assert.deepEqual(selected(), ['Agents']);
  assert.equal(focus.el, select);
  assert.equal(sectionHeading().textContent, 'Agents');
});

test("(+) a section reached another way focuses the section's heading", async () => {
  const { win } = await start();
  const heading = part('h1');
  win.open('#/settings/compact');
  assert.deepEqual(selected(), ['Auto-compact']);
  assert.equal(focus.el, sectionHeading());
  assert.equal(part('h1'), heading);
  win.open('#/settings');
  assert.equal(sectionHeading().textContent, 'General');
  assert.equal(focus.el, sectionHeading());
});

test('(−) a replaceState that throws still switches the page, its title and focus', async () => {
  const { win } = await start();
  win.history.replaceState = () => {
    throw new Error('rate limit');
  };
  const reported = globalThis.reportError;
  globalThis.reportError = () => {};
  try {
    tab('Terminal').focus();
    tab('Terminal').click();
    assert.equal(sectionHeading().textContent, 'Terminal');
    assert.equal(document.title, 'Settings · nika');
    assert.equal(focus.el, tab('Terminal'));
  } finally {
    globalThis.reportError = reported;
  }
});

test('(+) a changed section has a mark: icon, the word and a mark in the select', async () => {
  const { app } = await start();
  app.draft.set('ui.theme', 'dark');
  const mark = tab('General').querySelector('.tab-mark');
  assert.equal(mark.textContent, 'Unsaved');
  assert.ok(mark.querySelector('svg'));
  assert.equal(tab('General').accName, 'General Unsaved');
  assert.equal(tab('Agents').querySelector('.tab-mark'), null);
  const option = () => parts('option').find((el) => el.getAttribute('value') === 'general');
  assert.equal(option().textContent, 'General (unsaved)');
  app.draft.set('ui.theme', 'system');
  assert.equal(tab('General').querySelector('.tab-mark'), null);
  assert.equal(option().textContent, 'General');
});

test('(−) a key the host lacks is disabled and says why', async () => {
  await start({ hash: '#/settings/terminal' });
  const lacking = parts('.set-row')[1];
  assert.equal(lacking.querySelector('select').getAttribute('aria-disabled'), 'true');
  assert.match(lacking.textContent, /Needs a newer nika host\./);
});

test('(+) warnings and notices are shown once each, as text, above the panel', async () => {
  const answer = (op, _args, real) =>
    op === 'settings.get'
      ? real().then((found) => ({
          ...found,
          warnings: ['<b>bold</b>', '<b>bold</b>', 'a\u202eb'],
          notices: ['A note'],
        }))
      : real();
  await start({ answer });
  const notes = parts('.set-note');
  assert.deepEqual(
    notes.map((note) => note.textContent),
    ['Warning <b>bold</b>', 'Warning ab', 'Note A note'],
  );
  assert.ok(notes.every((note) => note.querySelector('svg')));
  assert.equal(part('.set-main').children[0], part('.set-notes'));
  assert.equal(part('b'), null);
});

test('(−) without warnings there is no note', async () => {
  await start();
  assert.equal(part('.set-note'), null);
});

test('(+) without settings the page is loading', async () => {
  const answer = (op, _args, real) => (op === 'settings.get' ? new Promise(() => {}) : real());
  await start({ answer });
  assert.equal(part('main').querySelector('h2').textContent, 'Loading');
  assert.match(part('main').textContent, /Reading your settings\./);
  assert.equal(part('.set-layout'), null);
});

test('(+) refused settings are an error with Try again, which reads again', async () => {
  let refused = true;
  const answer = (op, _args, real) =>
    op === 'settings.get' && refused ? Promise.reject({ code: 'internal' }) : real();
  const { ops } = await start({ answer });
  assert.equal(part('main').querySelector('h2').textContent, 'Could not load this page');
  assert.match(part('main').textContent, /\(internal\)/);
  refused = false;
  ops.length = 0;
  pressable('Try again').focus();
  pressable('Try again').click();
  await settle();
  assert.deepEqual(ops, ['settings.get']);
  assert.equal(sectionHeading().textContent, 'General');
  assert.equal(focus.el, sectionHeading());
});

test('(−) Try again that is refused again says so and keeps the state', async () => {
  const answer = (op, _args, real) => (op === 'settings.get' ? Promise.reject({ code: 'internal' }) : real());
  await start({ answer });
  pressable('Try again').click();
  await settle();
  assert.equal(part('[id="say"]').textContent, 'That did not work. Try again.');
  assert.equal(part('main').querySelector('h2').textContent, 'Could not load this page');
});

test('(−) a misshapen settings answer is an error too', async () => {
  const answer = (op, _args, real) => (op === 'settings.get' ? Promise.resolve({ settings: 4 }) : real());
  await start({ answer });
  assert.match(part('main').textContent, /\(internal\)/);
});

test('(+) a new load clears the error', async () => {
  let refused = true;
  const answer = (op, _args, real) =>
    op === 'settings.get' && refused ? Promise.reject({ code: 'internal' }) : real();
  const { app, link } = await start({ answer });
  assert.ok(app.store.get().failed['settings.get']);
  refused = false;
  link('offline');
  link('online');
  await settle();
  assert.deepEqual(app.store.get().failed, {});
  assert.equal(sectionHeading().textContent, 'General');
});

test('(−) a later refusal over settings that are there changes nothing', async () => {
  let refused = false;
  const answer = (op, _args, real) =>
    op === 'settings.get' && refused ? Promise.reject({ code: 'internal' }) : real();
  const { app, link } = await start({ answer });
  refused = true;
  link('offline');
  link('online');
  await settle();
  assert.deepEqual(app.store.get().failed, {});
  assert.equal(sectionHeading().textContent, 'General');
});

test('(+) a refused first snapshot is an error on the pages of the sessions, with Try again', async () => {
  let refused = true;
  const answer = (op, _args, real) => (op === 'snapshot.get' && refused ? Promise.reject({ code: 'busy' }) : real());
  const { app } = await start({ hash: '#/agents', answer });
  assert.equal(part('main').querySelector('h2').textContent, 'Could not load this page');
  assert.match(part('main').textContent, /\(busy\)/);
  refused = false;
  pressable('Try again').click();
  await settle();
  assert.equal(part('main').querySelector('h2').textContent, 'Nothing here yet');
  assert.deepEqual(app.store.get().failed, {});
});

test('(−) a refused later snapshot changes nothing', async () => {
  let refused = false;
  const answer = (op, _args, real) => (op === 'snapshot.get' && refused ? Promise.reject({ code: 'busy' }) : real());
  const { app, link } = await start({ hash: '#/agents', answer });
  refused = true;
  link('offline');
  link('online');
  await settle();
  assert.deepEqual(app.store.get().failed, {});
  assert.equal(part('main').querySelector('h2').textContent, 'Nothing here yet');
});

test('(+) a lost link and its banner redraw nothing under it and lose no edit', async () => {
  const { app, link } = await start({ hash: '#/settings/agents' });
  app.draft.set('limits.maxAgents', 7);
  const panel = part('.set-panel');
  const control = part('.set-row').querySelector('button');
  control.focus();
  link('offline');
  assert.ok(part('.banner'));
  assert.equal(part('.set-panel'), panel);
  assert.equal(focus.el, control);
  assert.equal(app.draft.get('limits.maxAgents'), 7);
  link('mismatch', 2);
  assert.match(part('.banner').textContent, /2 agents/);
  assert.equal(part('.set-panel'), panel);
  link('online');
  await settle();
  assert.equal(part('.banner'), null);
  assert.equal(part('.set-panel'), panel);
  assert.equal(focus.el, control);
});

test('(+) a banner that changes is replaced alone on every page', async () => {
  const { link } = await start({ hash: '#/reports' });
  const heading = part('h1');
  link('offline');
  assert.equal(part('h1'), heading);
  assert.deepEqual(
    part('main').children.map((node) => node.tag),
    ['div', 'h1', 'section'],
  );
  link('online');
  await settle();
  assert.equal(part('h1'), heading);
  assert.deepEqual(
    part('main').children.map((node) => node.tag),
    ['h1', 'section'],
  );
});

test('(−) leaving Settings stops the page: the draft moves nothing', async () => {
  const { app, win } = await start();
  // The bar is kept in hand: it is off the page either way, but a running one would still show itself.
  const left = part('.set-bar');
  win.open('#/reports');
  app.draft.set('ui.theme', 'dark');
  assert.equal(left.hidden, true);
  assert.equal(left.querySelector('.set-bar-count').textContent, '0 unsaved changes');
});

/** Wraps `source.subscribe` so that each later subscription counts how often it was stopped. */
function counted(source) {
  const stops = [];
  const subscribe = source.subscribe;
  source.subscribe = (fn) => {
    const stop = subscribe(fn);
    const at = stops.push(0) - 1;
    return () => {
      stops[at] += 1;
      stop();
    };
  };
  return stops;
}

test('(+) leaving Settings stops the bar and every row once', async () => {
  const rows = [];
  const sections = testSections.map((section) => ({
    ...section,
    render(ctx) {
      const made = section.render(ctx);
      return {
        ...made,
        rows: made.rows.map((row) => {
          const at = rows.push(0) - 1;
          return {
            ...row,
            stop() {
              rows[at] += 1;
              row.stop();
            },
          };
        }),
      };
    },
  }));
  const { app, win } = await start({ hash: '#/reports', sections });
  // The page is opened after this, so these are its own: the bar, the marks, the notes and the rows.
  const draft = counted(app.draft);
  const store = counted(app.store);
  win.open('#/settings');
  assert.ok(draft.length >= 2 && store.length >= 2 && rows.length > 0);
  win.open('#/reports');
  assert.deepEqual(
    rows,
    rows.map(() => 1),
  );
  assert.deepEqual(
    draft,
    draft.map(() => 1),
  );
  assert.deepEqual(
    store,
    store.map(() => 1),
  );
});
