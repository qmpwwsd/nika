// Starts the page: its state, its routes and what it reads from the host.
import { createInbox } from '../entities/inbox/index.js';
import { stateView } from '../entities/session/index.js';
import { createDraft, guardLeaving } from '../features/settings-draft/index.js';
import { attachTooltips, createClock, createRouter, createStore, createTheme } from '../shared/index.js';
import { createFeed } from './feed.js';
import { createFrame } from './frame.js';

const initialState = (route) => ({
  route,
  link: { state: 'connecting', reason: null, agents: null },
  snapshot: null,
  seq: -1,
  settings: null,
  warnings: null,
  notices: null,
  models: null,
  modes: null,
  shell: null,
  read: new Set(),
  failed: {},
});

/**
 * The page over `bridge`, drawn into `doc`. It resolves once it listens to the shell: the host may answer later or
 * never. `storage` is the browser's store, or null; the theme's copy is kept in it. `actions` are what the shortcuts
 * run beside the frame's own. `sections` replace those of Settings, for a test.
 */
export async function boot({ bridge, doc, win, storage = null, fake = null, actions = {}, sections = null }) {
  const theme = createTheme({ doc, storage, bridge });
  // Before anything is drawn, so the page starts in the theme it had.
  theme.start();
  const router = createRouter({ win });
  const clock = createClock();
  const store = createStore(initialState(router.current()));
  const feed = createFeed({ bridge, store, router });
  // Before the frame, so it hears of a snapshot before what draws from it.
  const inbox = createInbox({ store, needsYou: (row) => stateView(row).status === 'attention' });
  // The draft lives as long as the window, and hears of new settings before what draws from it.
  const draft = createDraft(null);
  store.subscribe((state, prev) => {
    if (state.settings !== prev.settings) draft.rebase(state.settings);
  });
  const unguard = guardLeaving({ doc, router, draft });
  const { saveSettings, readSettings } = feed;
  const ctx = { store, bridge, router, clock, theme, inbox, draft, win, sections, saveSettings, readSettings };
  const frame = createFrame({ doc, win, ctx, retry: feed.readSnapshot, fake, actions });
  const untip = attachTooltips({ doc, win });
  router.subscribe((route) => store.set({ route }));
  store.subscribe((state, prev) => {
    if (state.settings !== prev.settings) theme.set(state.settings?.ui?.theme);
  });
  await feed.ready;
  feed.readShell();
  const stop = () => {
    feed.stop();
    unguard();
    frame.stop();
    inbox.stop();
    untip();
    router.stop();
    clock.stop();
    theme.stop();
  };
  return { store, router, clock, theme, draft, stop };
}
