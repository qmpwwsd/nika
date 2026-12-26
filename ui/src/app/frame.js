// The fixed parts of the page around the current route: skip link, top bar, sidebar, main and the live region. What
// main holds is drawn by drawer.js: the pages do not know whether the host is there.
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
import { attempt, createPrefs, createSidebar } from '../widgets/sidebar/index.js';
import { createTopbar } from '../widgets/topbar/index.js';
import { createDrawer } from './drawer.js';
import { createSpeaker } from './speaker.js';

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
    theme: (theme) => {
      // An unsaved theme of the draft is shown over the saved one, and the next Save sends it: the pick replaces it.
      if (ctx.draft.changed().includes('ui.theme')) ctx.draft.set('ui.theme', theme);
      return attempt(speak, () => ctx.saveSettings({ ui: { theme } }));
    },
    'zoom-in': tell('zoom-in'),
    'zoom-out': tell('zoom-out'),
    'zoom-reset': tell('zoom-reset'),
    close: tell('close'),
    quit: tell('quit'),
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
      // An unsaved theme of the draft is the one on screen.
      const theme = ctx.draft.get('ui.theme');
      shown = openPalette({ doc, store, router, actions: actions(), opener, shown: theme });
    },
    close: () => shown?.close(),
  };
}

/**
 * The top bar and the sidebar, with the one place for the choices the host has not saved yet: the sidebar shows them
 * and `main` takes its width from them. The keys run the same actions; `more` are further ones.
 */
function createChrome({ doc, ctx, win, main, speak, more }) {
  const { store } = ctx;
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
    const width = prefs.of(store.get().settings?.ui).pageWidth === 'full' ? 'full' : 'compact';
    // The row height is the saved one: it has no button here, so no choice waits for the host.
    const rows = store.get().settings?.ui?.density === 'compact' ? ' compact-rows' : '';
    main.className = `${width}${rows}`;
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
 * Draws the frame into `#app` and follows the router and the store. `retry` reads the refused read again. `fake` adds a
 * ribbon that says the data is made up. `actions` are what the shortcuts run beside the frame's own.
 */
export function createFrame({ doc, win, ctx, retry, fake = null, actions = {} }) {
  const { router, store } = ctx;
  const main = h('main', { id: 'main', tabindex: '-1' });
  // A button, not a link: the address is the page's route.
  const skip = h('button', { type: 'button', class: 'skip', text: 'Skip to content', onclick: () => main.focus() });
  // Not atomic: of its two places only the new words are read.
  const say = h('div', { id: 'say', role: 'status', 'aria-live': 'polite', 'aria-atomic': 'false' });
  const speak = createSpeaker({ doc, region: say });
  const ribbon = fake && h('div', { class: 'ribbon' }, h('span', { text: fake.label }), fake.controls);
  const suffix = fake ? ` (${fake.label.toLowerCase()})` : '';
  const drawer = createDrawer({ doc, pages: PAGES, main, speak, ctx, retry });
  const chrome = createChrome({ doc, ctx, win, main, speak, more: actions });

  /** Draws `route` and names it in the title; returns the new heading. */
  function show(route) {
    doc.title = `${PAGES[route.page].title} · nika${suffix}`;
    return drawer.draw(route);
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
  // A new route is drawn by the router's listener alone, which then gives its heading the focus.
  store.subscribe((state, prev) => {
    if (state.route === prev.route) drawer.draw(router.current());
  });
  return {
    stop() {
      chrome.stop();
      drawer.stop();
    },
  };
}
