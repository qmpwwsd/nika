// The fixed parts of the page around the current route: skip link, top bar, sidebar, main and the live region. It also
// draws the page state: the pages do not know whether the host is there.
import { frameState, snapshotState } from '../entities/host/index.js';
import { openPalette } from '../features/palette/index.js';
import { createShortcuts, hint, isMac, openShortcuts } from '../features/shortcuts/index.js';
import { page as activity } from '../pages/activity/index.js';
import { page as agents } from '../pages/agents/index.js';
import { page as dashboard } from '../pages/dashboard/index.js';
import { page as notifications } from '../pages/notifications/index.js';
import { page as projects } from '../pages/projects/index.js';
import { page as reports } from '../pages/reports/index.js';
import { page as settings } from '../pages/settings/index.js';
import { page as workflows } from '../pages/workflows/index.js';
import { h, routeHref, setChildren } from '../shared/index.js';
import { createBell } from '../widgets/bell/index.js';
import { banner, pageState, stateText } from '../widgets/page-state/index.js';
import { addProject, attempt, createPrefs, createSidebar } from '../widgets/sidebar/index.js';
import { createTopbar } from '../widgets/topbar/index.js';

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

const BANNER_ICONS = { offline: 'power', mismatch: 'refresh' };
const KINDS = { 'first-run': 'no-projects' };

/** What the button of each state does. */
const ACTIONS = {
  offline: ({ bridge }) => bridge.call('ping'),
  mismatch: ({ bridge }) => bridge.window('restart-host'),
  'first-run': addProject,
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
  const speak = (text) => {
    say.textContent = text;
  };
  const act = (state) => () => attempt(speak, () => ACTIONS[state]?.({ ...ctx, retry }));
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
    // A lost link is said here: a banner that arrives with its words already in it may not be read.
    const lost = view.banner ?? (view.shown === 'offline' || view.shown === 'mismatch' ? view.shown : null);
    say.textContent = lost ? stateText(lost, detail).title : '';
    // Focus stays where it is, unless what held it is gone.
    if (inside && !held.isConnected) heading.focus();
    return heading;
  };
}

/** What the shortcuts run; `toggle` shows or hides the sidebar, `speak` says a refusal. */
function actionsOf({ doc, win, ctx, speak, toggle }) {
  const { router, bridge, store } = ctx;
  const go = (page) => () => router.go(routeHref(page));
  const tell = (action) => () => attempt(speak, () => bridge.window(action));
  return {
    dashboard: go('dashboard'),
    settings: go('settings'),
    // The router has no way back of its own.
    back: () => win.history.back(),
    sidebar: toggle,
    theme: (theme) => attempt(speak, () => ctx.saveSettings({ ui: { theme } })),
    'zoom-in': tell('zoom-in'),
    'zoom-out': tell('zoom-out'),
    'zoom-reset': tell('zoom-reset'),
    close: tell('close'),
    // A key press names no opener: the focus goes back to what had it.
    shortcuts: (opener = doc.activeElement) => openShortcuts({ doc, store, router, opener }),
  };
}

/** The command palette as an action: `open(opener)` shows it over `actions`, `close()` takes away the one shown. */
function paletteOf({ doc, ctx, actions }) {
  const { store, router } = ctx;
  let shown = null;
  return {
    // A key press names no opener: the focus goes back to what had it.
    open(opener = doc.activeElement) {
      shown = openPalette({ doc, store, router, actions: actions(), opener });
    },
    close: () => shown?.close(),
  };
}

/**
 * The top bar and the sidebar, with the one place for the choices the host has not saved yet: the sidebar shows them
 * and `main` takes its width from them. The keys run the same actions; `more` are further ones.
 */
function createChrome({ doc, ctx, win, main, say, more }) {
  const { store } = ctx;
  const speak = (text) => {
    say.textContent = text;
  };
  const prefs = createPrefs({ save: ctx.saveSettings, say: speak });
  const palette = paletteOf({ doc, ctx, actions: () => actions });
  const base = actionsOf({ doc, win, ctx, speak, toggle: () => sidebar.toggle() });
  const actions = { ...base, palette: palette.open, ...more };
  const sidebar = createSidebar({ ...ctx, win, prefs, say: speak, onShortcuts: actions.shortcuts });
  // The button names itself as the opener: a click does not focus it in every webview.
  const onSearch = () => actions.palette(topbar.el.querySelector('.topbar-search'));
  const bell = createBell({ ...ctx, doc, win });
  const topbar = createTopbar({
    store,
    bell: bell.el,
    onSearch: typeof actions.palette === 'function' ? onSearch : null,
    searchHint: hint('palette', { mac: isMac(win.navigator) }),
    onGone: () => main.querySelector('h1')?.focus(),
  });
  const unkey = createShortcuts({ doc, win, store, actions });
  const widen = () => {
    main.className = prefs.of(store.get().settings?.ui).pageWidth === 'full' ? 'full' : 'compact';
  };
  widen();
  prefs.subscribe(widen);
  const off = store.subscribe(widen);
  const stop = () => {
    palette.close();
    unkey();
    off();
    bell.stop();
    topbar.stop();
    sidebar.stop();
    prefs.stop();
  };
  return { header: topbar.el, side: sidebar.el, stop };
}

/**
 * Draws the frame into `#app` and follows the router and the store. `retry` reads the snapshot again. `fake` adds a
 * ribbon that says the data is made up. `actions` are what the shortcuts run beside the frame's own.
 */
export function createFrame({ doc, win, ctx, retry, fake = null, actions = {} }) {
  const { router, store } = ctx;
  const main = h('main', { id: 'main', tabindex: '-1' });
  // A button, not a link: the address is the page's route.
  const skip = h('button', { type: 'button', class: 'skip', text: 'Skip to content', onclick: () => main.focus() });
  const say = h('div', { id: 'say', class: 'visually-hidden', role: 'status', 'aria-live': 'polite' });
  const ribbon = fake && h('div', { class: 'ribbon' }, h('span', { text: fake.label }), fake.controls);
  const suffix = fake ? ` (${fake.label.toLowerCase()})` : '';
  const draw = createDrawer({ doc, main, say, ctx, retry });
  const chrome = createChrome({ doc, ctx, win, main, say, more: actions });

  /** Draws `route` and names it in the title; returns the new heading. */
  function show(route) {
    doc.title = `${PAGES[route.page].title} · nika${suffix}`;
    return draw(route);
  }

  const app = doc.getElementById('app');
  // The order of the tab key follows the screen: the sidebar stands left of the header.
  setChildren(app, skip, chrome.side, chrome.header, main, say, ribbon);
  show(router.current());
  router.subscribe((route) => {
    show(route)?.focus();
    main.scrollTop = 0;
    win.scrollTo(0, 0);
  });
  store.subscribe(() => draw(router.current()));
  return { stop: chrome.stop };
}
