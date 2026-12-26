// What a real host and a faulty page may do to the drawing: odd data, a page that throws, data that stops coming.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { createDrawer } from '../src/app/drawer.js';
import { createStore, safeText } from '../src/shared/index.js';
import { El, focus } from './fake-dom.js';
import { mountDom, part, parts, pressable, reset, settle, start, testSections } from './settings-app.js';

let restore;
let reported;
let reportError;
before(() => {
  restore = mountDom();
  El.prototype.scrollIntoView = () => {};
  reportError = globalThis.reportError;
  globalThis.reportError = (error) => reported.push(error);
});
after(() => {
  delete El.prototype.scrollIntoView;
  globalThis.reportError = reportError;
  restore();
});
beforeEach(() => {
  reset();
  reported = [];
});

const snapshot = (app) => app.store.get().snapshot;
const pill = () => part('.pill-needs');
const banner = () => part('.banner');
const bell = () => part('.bell-button').getAttribute('aria-label');
const heading = () => part('h1').textContent;

/** An `answer` whose snapshot is the fake's, changed by `change`. */
const changed = (change) => async (op, _args, real) => {
  const answer = await real();
  if (op === 'snapshot.get') change(answer);
  return answer;
};

test('(−) a project key that no address can hold leaves out that group alone', async () => {
  const { app } = await start({
    hash: '#/agents',
    answer: changed((found) => {
      found.groups[0].key = 'a\nb';
    }),
  });
  assert.ok(snapshot(app).groups.every((group) => group.key !== 'a\nb'));
  assert.equal(app.store.get().missing, 1);
});

test('(−) a session row without an id is left out, so the pill and the bell count the same', async () => {
  for (const session of [undefined, 7, '']) {
    reset();
    const { app } = await start({
      hash: '#/agents',
      answer: changed((found) => {
        found.groups[0].sessions[0].session = session;
      }),
    });
    const rows = snapshot(app).groups.flatMap((group) => group.sessions);
    assert.ok(
      rows.every((row) => typeof row.session === 'string' && row.session),
      String(session),
    );
    assert.equal(app.store.get().missing, 1, String(session));
  }
});

const broken = (works) =>
  testSections.map((section, i) => {
    if (i !== 0) return section;
    return {
      ...section,
      render(ctx) {
        if (!works()) throw new Error('a page fault');
        return section.render(ctx);
      },
    };
  });

test('(−) a page that throws shows the error state under its own title, and Try again draws it anew', async () => {
  let fine = false;
  // Drawn on a route change, over settings that are there: the throw reaches the drawer.
  const { app } = await start({ hash: '#/agents', sections: broken(() => fine) });
  app.router.go('#/settings');
  assert.equal(heading(), 'Settings');
  const state = part('.page-state-error');
  assert.match(state.textContent, /Could not load this page/);
  assert.doesNotMatch(state.textContent, /The host answered/);
  assert.ok(reported.length > 0);
  fine = true;
  pressable('Try again').click();
  await settle();
  assert.equal(part('.page-state-error'), null);
  assert.ok(part('.page-settings'));
  assert.equal(app.router.current().page, 'settings');
});

test('(−) the drawer catches any page that throws', () => {
  const store = createStore({ link: { state: 'online' }, snapshot: null, settings: {}, failed: {}, behind: null });
  const main = document.createElement('main');
  document.body.append(main);
  const render = () => {
    throw new Error('a page fault');
  };
  const pages = { any: { title: 'Any', render } };
  const speak = Object.assign(() => {}, { state: () => {} });
  createDrawer({ doc: document, pages, main, speak, ctx: { store }, retry: () => {} }).draw({ page: 'any' });
  assert.equal(main.querySelector('h1').textContent, 'Any');
  assert.match(main.querySelector('.page-state-error').textContent, /Something in nika went wrong/);
  assert.equal(reported.length, 1);
});

test('(−) sections that throw once the settings arrive show the error state too', async () => {
  let fine = false;
  await start({ hash: '#/settings', sections: broken(() => fine) });
  assert.match(part('.page-state-error').textContent, /Could not load this page/);
  assert.doesNotMatch(part('.page-settings').textContent, /Reading your/);
  fine = true;
  pressable('Try again').click();
  assert.equal(part('.page-state-error'), null);
  assert.ok(part('.set-panel'));
});

test('(+) a page drawn on a route change reads the new route from the store, and the heading keeps the focus', async () => {
  let seen = null;
  const sections = testSections.map((section, i) => {
    if (i !== 0) return section;
    return {
      ...section,
      render(ctx) {
        seen = ctx.store.get().route.page;
        return section.render(ctx);
      },
    };
  });
  // The section sees what the store holds while its page is drawn.
  const { app, win } = await start({ hash: '#/reports', sections });
  win.scrolled.length = 0;
  app.router.go('#/settings');
  assert.equal(seen, 'settings');
  assert.equal(focus.el, part('h1'));
  assert.deepEqual(win.scrolled, [[0, 0]]);
});

test('(−) a refused subscribe is said, and what is shown counts as last known', async () => {
  const answer = (op, _args, real) => (op === 'subscribe' ? Promise.reject({ code: 'internal' }) : real());
  await start({ hash: '#/agents', answer });
  assert.match(banner().textContent, /Live updates are not arriving\. What you see may be old\./);
  assert.match(pill().getAttribute('aria-label'), /, last known$/);
  assert.match(bell(), /, last known$/);
  assert.equal(part('[id="say"]').textContent, 'Live updates are not arriving');
});

test('(−) an agents event of another shape is reported and said; the next good one ends it', async () => {
  const { app, host } = await start({ hash: '#/agents' });
  assert.equal(banner(), null);
  const good = structuredClone(snapshot(app));
  host.push({ ev: 'agents', data: { groups: 'none' } });
  assert.equal(reported.length, 1);
  assert.ok(banner());
  assert.match(pill().getAttribute('aria-label'), /, last known$/);
  host.push({ ev: 'agents', data: good });
  assert.equal(banner(), null);
  assert.doesNotMatch(pill().getAttribute('aria-label'), /last known/);
});

test('(+) after a reconnect the counts stay last known until the new snapshot is there', async () => {
  let release = null;
  let hold = false;
  const answer = (op, _args, real) => {
    if (op !== 'snapshot.get' || !hold) return real();
    return new Promise((resolve) => {
      release = () => resolve(real());
    });
  };
  const { link } = await start({ hash: '#/agents', answer });
  link('offline');
  hold = true;
  link('online');
  await settle();
  assert.match(pill().getAttribute('aria-label'), /, last known$/);
  assert.match(bell(), /, last known$/);
  assert.equal(banner(), null);
  release();
  await settle();
  assert.doesNotMatch(pill().getAttribute('aria-label'), /last known/);
});

test('(+) text of the host loses the characters that are not seen', () => {
  const unseen = '\u00ad\u115f\u1160\u180e\u2061\u2062\u2063\u2064\u206a\u206f\u3164\uffa0\u{e0001}\u{e007f}';
  assert.equal(safeText(`a${unseen}b`), 'ab');
  assert.equal(safeText('👨\u200d👩\u200d👧 한글'), '👨\u200d👩\u200d👧 한글');
});

test('(+) the palette offers the themes other than the shown one', async () => {
  const { app } = await start();
  app.draft.set('ui.theme', 'light');
  part('.topbar-search').click();
  const offered = parts('.palette-label')
    .map((el) => el.textContent)
    .filter((label) => label.includes('theme'));
  assert.deepEqual(offered, ['Use the dark theme', 'Follow the system theme']);
});
