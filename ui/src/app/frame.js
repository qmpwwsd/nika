// The fixed parts of the page around the current route: skip link, top bar, sidebar, main and the live region. It also
// draws the page state: the pages do not know whether the host is there.
import { frameState, snapshotState } from '../entities/host/index.js';
import { page as activity } from '../pages/activity/index.js';
import { page as agents } from '../pages/agents/index.js';
import { page as dashboard } from '../pages/dashboard/index.js';
import { page as notifications } from '../pages/notifications/index.js';
import { page as projects } from '../pages/projects/index.js';
import { page as reports } from '../pages/reports/index.js';
import { page as settings } from '../pages/settings/index.js';
import { page as workflows } from '../pages/workflows/index.js';
import { h, icon, ROUTES, routeHref, setChildren } from '../shared/index.js';
import { banner, pageState, stateText } from '../widgets/page-state/index.js';

/** The page of each route, in the order of the routes. */
export const PAGES = Object.freeze({
  dashboard,
  projects,
  agents,
  workflows,
  activity,
  reports,
  notifications,
  settings,
});

const FAILED = 'That did not work. Try again.';
const BANNER_ICONS = { offline: 'power', mismatch: 'refresh' };
const KINDS = { 'first-run': 'no-projects' };

/** What the button of each state does. */
const ACTIONS = {
  offline: ({ bridge }) => bridge.call('ping'),
  mismatch: ({ bridge }) => bridge.window('restart-host'),
  'first-run': ({ bridge }) => bridge.pickFolder(),
  unreadable: ({ retry }) => retry(),
};

/**
 * What to draw over `page`: `banner` is the lost link over old data, or null; `shown` is the state in the place of the
 * content, or 'ready'.
 */
function viewOf(store, page) {
  const state = frameState(store);
  const { link, snapshot } = store.get();
  const down = state === 'offline' || state === 'mismatch';
  const over = down && snapshot ? state : null;
  const under = over ? snapshotState(snapshot) : state;
  // Without any data a lost or a first link concerns every page.
  const everywhere = (down && !over) || (under === 'loading' && link.state === 'connecting');
  return { banner: over, shown: under !== 'ready' && (everywhere || page.sessions) ? under : 'ready' };
}

/** The words of a view that names the number of agents or a lost link; they change without the state changing. */
function wordsOf(view, detail) {
  const kind = view.banner ?? (view.shown === 'mismatch' ? view.shown : null);
  return kind ? stateText(kind, detail).words.join('') : '';
}

/** The nodes of main under `heading`, for `view`. */
function contentOf(view, heading, page, { ctx, detail, act }) {
  let top = null;
  if (view.banner) {
    const { title, words, action } = stateText(view.banner, detail);
    top = banner({
      kind: 'warn',
      icon: BANNER_ICONS[view.banner],
      text: `${title}. ${words.join('')}`,
      action: { label: action, onClick: act(view.banner), busy: false },
    });
  }
  const body =
    view.shown === 'ready'
      ? page.render(ctx)
      : pageState(KINDS[view.shown] ?? view.shown, { detail, onAction: act(view.shown) });
  return [top, heading, body];
}

/** Draws into `main` and says into `say`. `draw` returns the new heading, or null when nothing changed. */
function createDrawer({ doc, main, say, ctx, retry }) {
  let drawn = null;
  const act = (state) => () => {
    say.textContent = '';
    const run = new Promise((resolve) => resolve(ACTIONS[state]?.({ ...ctx, retry })));
    return run.catch(() => {
      say.textContent = FAILED;
    });
  };
  return function draw(route) {
    const page = PAGES[route.page];
    const view = viewOf(ctx.store, page);
    const detail = { agents: ctx.store.get().link.agents };
    const key = JSON.stringify([route.page, route.id, view.shown, view.banner, wordsOf(view, detail)]);
    if (key === drawn) return null;
    drawn = key;
    const held = doc.activeElement;
    const inside = Boolean(held) && main.contains(held);
    const heading = h('h1', { tabindex: '-1', text: page.title });
    setChildren(main, contentOf(view, heading, page, { ctx, detail, act }));
    // A state that has no banner of its own is said, as nothing else announces it.
    const lost = view.shown === 'offline' || view.shown === 'mismatch';
    say.textContent = lost ? stateText(view.shown, detail).title : '';
    // Focus stays where it is, unless what held it is gone.
    if (inside && !held.isConnected) heading.focus();
    return heading;
  };
}

/**
 * Draws the frame into `#app` and follows the router and the store. `retry` reads the snapshot again. `fake` adds a
 * ribbon that says the data is made up.
 */
export function createFrame({ doc, win, ctx, retry, fake = null }) {
  const { router, store } = ctx;
  const main = h('main', { id: 'main', tabindex: '-1' });
  // A button, not a link: the address is the page's route.
  const skip = h('button', { type: 'button', class: 'skip', text: 'Skip to content', onclick: () => main.focus() });
  // Plain links until the sidebar widget takes this place.
  const links = ROUTES.map((name) => h('a', { href: routeHref(name) }, icon(PAGES[name].icon), PAGES[name].title));
  const say = h('div', { id: 'say', class: 'visually-hidden', role: 'status', 'aria-live': 'polite' });
  const ribbon = fake && h('div', { class: 'ribbon' }, h('span', { text: fake.label }), fake.controls);
  const suffix = fake ? ` (${fake.label.toLowerCase()})` : '';
  const draw = createDrawer({ doc, main, say, ctx, retry });

  /** Draws `route`, marks its link and names it in the title; returns the new heading. */
  function show(route) {
    for (const [i, link] of links.entries()) {
      if (ROUTES[i] === route.page) link.setAttribute('aria-current', 'page');
      else link.removeAttribute('aria-current');
    }
    doc.title = `${PAGES[route.page].title} · nika${suffix}`;
    return draw(route);
  }

  const app = doc.getElementById('app');
  setChildren(app, skip, h('header', null), h('nav', { 'aria-label': 'Pages' }, links), main, say, ribbon);
  show(router.current());
  router.subscribe((route) => {
    show(route)?.focus();
    main.scrollTop = 0;
    win.scrollTo(0, 0);
  });
  store.subscribe(() => draw(router.current()));
}
