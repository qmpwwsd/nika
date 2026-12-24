// Starts the page: its state, its routes and what it reads from the host. Whatever comes from the shell or the host
// is checked for its shape first; anything else changes nothing.
import { createInbox } from '../entities/inbox/index.js';
import { stateView } from '../entities/session/index.js';
import {
  attachTooltips,
  createClock,
  createRouter,
  createStore,
  createTheme,
  HostError,
  parseRoute,
} from '../shared/index.js';
import { createFrame } from './frame.js';

const LINK_STATES = ['connecting', 'online', 'offline', 'mismatch'];

const isObject = (value) => typeof value === 'object' && value !== null && !Array.isArray(value);
const isCount = (value) => Number.isSafeInteger(value) && value >= 0;
const isString = (value) => typeof value === 'string';
const listOf = (value, fits) => Array.isArray(value) && value.every(fits);
const orNull = (value, fits) => value === null || fits(value);

const isAgent = (agent) => isObject(agent) && isString(agent.status);
const isSession = (session) => isObject(session) && isString(session.state) && orNull(session.agent, isAgent);

const isGroup = (group) =>
  isObject(group) && [group.key, group.kind, group.name].every(isString) && listOf(group.sessions, isSession);

const isSnapshot = (value) =>
  isObject(value) &&
  listOf(value.groups, isGroup) &&
  [value.hidden, value.skipped, value.more].every(isCount) &&
  [value.sessions_readable, value.transcripts_readable].every((flag) => typeof flag === 'boolean');

const isLink = ({ state, reason, agents }) =>
  LINK_STATES.includes(state) && orNull(reason, isString) && orNull(agents, isCount);

const isShell = (value) =>
  isObject(value) &&
  isString(value.version) &&
  typeof value.fake === 'boolean' &&
  Number.isFinite(value.zoom) &&
  orNull(value.login_item, (flag) => typeof flag === 'boolean') &&
  orNull(value.config_dir, isString) &&
  orNull(value.state_dir, isString);

/** What each read puts into the store, or null when its answer has another shape. */
const READS = {
  'settings.get': ({ settings, warnings, notices }) =>
    isObject(settings) && listOf(warnings, isString) && listOf(notices, isString)
      ? { settings, warnings, notices }
      : null,
  'models.list': ({ models }) => (listOf(models, (model) => isObject(model) && isString(model.id)) ? { models } : null),
  'modes.list': ({ modes }) => (listOf(modes, isString) ? { modes } : null),
};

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
});

/** Keeps the store up to date with the shell's events and the host's answers, until `stop`. */
function createFeed({ bridge, store, router }) {
  // One more for each link that comes or goes, and for each agents event taken: an answer asked for before is old.
  let generation = 0;
  let events = 0;
  let stopped = false;

  /** Reads the snapshot once. An answer older than the link or an agents event changes nothing. */
  function readSnapshot() {
    const mine = generation;
    const seen = events;
    return bridge.call('snapshot.get').then((snapshot) => {
      if (!stopped && mine === generation && seen === events && isSnapshot(snapshot)) store.set({ snapshot });
    });
  }

  async function load() {
    generation += 1;
    const mine = generation;
    const wanted = () => !stopped && mine === generation;
    const read = (op, accept, args) =>
      bridge.call(op, args).then(
        (answer) => {
          if (wanted()) accept(answer);
        },
        // A refused read leaves its part as it was.
        () => {},
      );

    await read('subscribe', () => {}, { topics: ['agents'] });
    if (!wanted()) return;
    // A refused read leaves the snapshot as it was.
    readSnapshot().catch(() => {});
    for (const [op, patchOf] of Object.entries(READS)) {
      read(op, (answer) => {
        const patch = isObject(answer) ? patchOf(answer) : null;
        if (patch) store.set(patch);
      });
    }
  }

  function link({ state, reason, agents }) {
    const last = store.get().link;
    if (last.state === state && last.reason === reason && last.agents === agents) return;
    const next = { link: { state, reason, agents } };
    if (last.state === state) {
      store.set(next);
    } else if (state === 'online') {
      store.set(next);
      load();
    } else {
      generation += 1;
      // The next host numbers its events from the start.
      store.set({ ...next, seq: -1 });
    }
  }

  const handlers = {
    agents(data, seq) {
      const { link: now, seq: last } = store.get();
      if (now.state !== 'online' || seq <= last || !isSnapshot(data)) return;
      events += 1;
      store.set({ snapshot: data, seq });
    },
    'shell.link'(data) {
      if (isLink(data)) link(data);
    },
    'shell.go'({ href }) {
      if (parseRoute(href).known) router.go(href);
    },
  };

  const off = bridge.on(({ ev, seq, data }) => {
    if (!stopped && Object.hasOwn(handlers, ev)) handlers[ev](data, seq);
  });

  return {
    ready: off.ready,
    readSnapshot,
    /** Saves `patch` and stores the settings the host answers with. A refusal, or another shape, rejects. */
    async saveSettings(patch) {
      const answer = await bridge.call('settings.set', { patch });
      if (stopped) return;
      const saved = isObject(answer) ? READS['settings.get'](answer) : null;
      if (!saved) throw new HostError('internal');
      store.set(saved);
    },
    readShell() {
      bridge.window('state').then(
        (shell) => {
          if (!stopped && isShell(shell)) store.set({ shell });
        },
        () => {},
      );
    },
    stop() {
      stopped = true;
      off();
    },
  };
}

/**
 * The page over `bridge`, drawn into `doc`. It resolves once it listens to the shell: the host may answer later or
 * never. `storage` is the browser's store, or null; the theme's copy is kept in it. `actions` are what the shortcuts
 * run beside the frame's own.
 */
export async function boot({ bridge, doc, win, storage = null, fake = null, actions = {} }) {
  const theme = createTheme({ doc, storage, bridge });
  // Before anything is drawn, so the page starts in the theme it had.
  theme.start();
  const router = createRouter({ win });
  const clock = createClock();
  const store = createStore(initialState(router.current()));
  const feed = createFeed({ bridge, store, router });
  // Before the frame, so it hears of a snapshot before what draws from it.
  const inbox = createInbox({ store, needsYou: (row) => stateView(row).status === 'attention' });
  const ctx = { store, bridge, router, clock, theme, inbox, saveSettings: feed.saveSettings };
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
    frame.stop();
    inbox.stop();
    untip();
    router.stop();
    clock.stop();
    theme.stop();
  };
  return { store, router, clock, theme, stop };
}
