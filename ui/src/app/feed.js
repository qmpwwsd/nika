// Keeps the store up to date with the shell's events and the host's answers. Whatever comes from the shell or the host
// is checked for its shape first; anything else changes nothing.
import { HostError, parseRoute } from '../shared/index.js';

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

/** The part of the store each read fills: its refusal is kept only while that part is empty. */
const PARTS = {
  'snapshot.get': 'snapshot',
  'settings.get': 'settings',
  'models.list': 'models',
  'modes.list': 'modes',
};

/** The store's `failed`, the codes of refused reads by op. */
function createFailures(store) {
  const without = (op) => {
    const { [op]: _gone, ...rest } = store.get().failed;
    return rest;
  };
  return {
    /** `patch` with the refusal of `op` taken away. */
    answered: (op, patch) => (op in store.get().failed ? { ...patch, failed: without(op) } : patch),
    refused(op, error) {
      if (store.get()[PARTS[op]] !== null) return;
      const code = error instanceof HostError ? error.code : 'internal';
      store.set({ failed: { ...store.get().failed, [op]: code } });
    },
    clear() {
      if (Object.keys(store.get().failed).length > 0) store.set({ failed: {} });
    },
  };
}

/**
 * The reads of the host. `life` counts one more `generation` for each link that comes or goes, and one more `events`
 * for each agents event taken: an answer asked for before is old.
 */
function createReads({ bridge, store, failures, life }) {
  /** Reads the snapshot once. An answer older than the link or an agents event changes nothing. */
  function readSnapshot() {
    const mine = life.generation;
    const seen = life.events;
    const current = () => !life.stopped && mine === life.generation && seen === life.events;
    return bridge.call('snapshot.get').then(
      (snapshot) => {
        if (!current()) return;
        if (isSnapshot(snapshot)) store.set(failures.answered('snapshot.get', { snapshot }));
        else failures.refused('snapshot.get');
      },
      (error) => {
        if (current()) failures.refused('snapshot.get', error);
        throw error;
      },
    );
  }

  /** Reads `op` once; a refusal rejects, and one of another link changes nothing. */
  function read(op) {
    const mine = life.generation;
    const current = () => !life.stopped && mine === life.generation;
    return bridge.call(op).then(
      (answer) => {
        if (!current()) return;
        const patch = isObject(answer) ? READS[op](answer) : null;
        if (patch) store.set(failures.answered(op, patch));
        else failures.refused(op);
      },
      (error) => {
        if (current()) failures.refused(op, error);
        throw error;
      },
    );
  }

  async function load() {
    life.generation += 1;
    const mine = life.generation;
    failures.clear();
    // A refused subscribe leaves the events out; the reads go on.
    await bridge.call('subscribe', { topics: ['agents'] }).catch(() => {});
    if (life.stopped || mine !== life.generation) return;
    readSnapshot().catch(() => {});
    for (const op of Object.keys(READS)) read(op).catch(() => {});
  }

  return { readSnapshot, read, load };
}

/** Takes a changed link: one that comes online reads again, one that goes makes what was asked for old. */
function followLink({ store, life, load }, { state, reason, agents }) {
  const last = store.get().link;
  if (last.state === state && last.reason === reason && last.agents === agents) return;
  const next = { link: { state, reason, agents } };
  if (last.state === state) {
    store.set(next);
  } else if (state === 'online') {
    store.set(next);
    load();
  } else {
    life.generation += 1;
    // The next host numbers its events from the start.
    store.set({ ...next, seq: -1 });
  }
}

/** Keeps `store` up to date, until `stop`. */
export function createFeed({ bridge, store, router }) {
  const life = { generation: 0, events: 0, stopped: false };
  const failures = createFailures(store);
  const { readSnapshot, read, load } = createReads({ bridge, store, failures, life });

  /** Reads the window's state. A refusal is the caller's. */
  function readShell() {
    return bridge.window('state').then((shell) => {
      if (!life.stopped && isShell(shell)) store.set({ shell });
    });
  }

  const handlers = {
    agents(data, seq) {
      const { link: now, seq: last } = store.get();
      if (now.state !== 'online' || seq <= last || !isSnapshot(data)) return;
      life.events += 1;
      store.set(failures.answered('snapshot.get', { snapshot: data, seq }));
    },
    'shell.link'(data) {
      if (isLink(data)) followLink({ store, life, load }, data);
    },
    'shell.go'({ href }) {
      if (parseRoute(href).known) router.go(href);
    },
    // The tray changed something the window's state holds.
    'shell.state'() {
      readShell().catch(() => {});
    },
  };

  const off = bridge.on(({ ev, seq, data }) => {
    if (!life.stopped && Object.hasOwn(handlers, ev)) handlers[ev](data, seq);
  });

  return {
    ready: off.ready,
    readSnapshot,
    readSettings: () => read('settings.get'),
    /** Saves `patch` and stores the settings the host answers with. A refusal, or another shape, rejects. */
    async saveSettings(patch) {
      const answer = await bridge.call('settings.set', { patch });
      if (life.stopped) return;
      const saved = isObject(answer) ? READS['settings.get'](answer) : null;
      if (!saved) throw new HostError('internal');
      store.set(saved);
    },
    /** Settles once the shell's state is stored, or the shell refused. */
    readShell,
    stop() {
      life.stopped = true;
      off();
    },
  };
}
