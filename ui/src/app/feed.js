// Keeps the store up to date with the shell's events and the host's answers. Whatever comes from the shell or the host
// is checked for its shape first; anything else changes nothing.
import { HostError, parseRoute, routeHref, unanswered } from '../shared/index.js';
import { createQueue } from './queue.js';

const LINK_STATES = ['connecting', 'online', 'offline', 'mismatch'];

const isObject = (value) => typeof value === 'object' && value !== null && !Array.isArray(value);
const isCount = (value) => Number.isSafeInteger(value) && value >= 0;
const isString = (value) => typeof value === 'string';
const listOf = (value, fits) => Array.isArray(value) && value.every(fits);
const orNull = (value, fits) => value === null || fits(value);

const isAgent = (agent) => isObject(agent) && isString(agent.status);
// A row without an id would count for the pill and not for the bell.
const isSession = (row) =>
  isObject(row) && isString(row.state) && isString(row.session) && row.session !== '' && orNull(row.agent, isAgent);
// The key is part of the address of the project's page.
const isKey = (key) => isString(key) && parseRoute(routeHref('projects', key)).known;

const isGroup = (group) =>
  isObject(group) && isKey(group.key) && [group.kind, group.name].every(isString) && Array.isArray(group.sessions);

const isSnapshot = (value) =>
  isObject(value) &&
  Array.isArray(value.groups) &&
  [value.hidden, value.skipped, value.more].every(isCount) &&
  [value.sessions_readable, value.transcripts_readable].every((flag) => typeof flag === 'boolean');

/**
 * `{ snapshot, missing }` of `value`, or null when its own shape is wrong. A group or a row with a wrong shape is left
 * out, and `missing` counts them.
 */
function snapshotOf(value) {
  if (!isSnapshot(value)) return null;
  const groups = value.groups.filter(isGroup).map((group) => {
    const sessions = group.sessions.filter(isSession);
    return sessions.length === group.sessions.length ? group : { ...group, sessions };
  });
  const rows = (list) => list.reduce((sum, group) => sum + group.sessions.length, 0);
  const missing = value.groups.length - groups.length + rows(value.groups.filter(isGroup)) - rows(groups);
  return { snapshot: missing ? { ...value, groups } : value, missing };
}

const isLink = ({ state, reason, agents }) => isString(state) && orNull(reason, isString) && orNull(agents, isCount);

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
  /** A snapshot that did not come: the one that is shown, if there is one, stays old. */
  function missed(op, error) {
    failures.refused(op, error);
    if (store.get().snapshot !== null) store.set({ behind: 'missed' });
  }

  /** Reads the snapshot once. An answer older than the link or an agents event changes nothing. */
  function readSnapshot() {
    const mine = life.generation;
    const seen = life.events;
    const dropped = life.drops;
    const current = () => !life.stopped && mine === life.generation && seen === life.events;
    return bridge.call('snapshot.get').then(
      (answer) => {
        if (!current()) return;
        const found = snapshotOf(answer);
        if (!found) return missed('snapshot.get');
        // An event that was dropped since this was asked for may be newer than the answer.
        const behind = life.deaf || dropped !== life.drops ? 'missed' : null;
        store.set(failures.answered('snapshot.get', { ...found, behind }));
      },
      (error) => {
        if (current()) missed('snapshot.get', error);
        throw error;
      },
    );
  }

  /**
   * Reads `op` once, true when its answer was stored; a refusal rejects, and one of another link changes
   * nothing. The settings are read in their turn among the saves.
   */
  function read(op) {
    const mine = life.generation;
    const current = () => !life.stopped && mine === life.generation;
    const ask = () => {
      if (!current()) return Promise.resolve();
      return bridge.call(op).then(
        (answer) => {
          if (!current()) return;
          const patch = isObject(answer) ? READS[op](answer) : null;
          if (!patch) return failures.refused(op);
          store.set(failures.answered(op, patch));
          return true;
        },
        (error) => {
          if (current()) failures.refused(op, error);
          throw error;
        },
      );
    };
    return op === 'settings.get' ? life.settings.run(ask) : ask();
  }

  async function load() {
    renew(life);
    const mine = life.generation;
    failures.clear();
    store.set({ behind: 'waiting' });
    // A refused subscribe leaves the events out; the reads go on.
    const deaf = await bridge.call('subscribe', { topics: ['agents'] }).then(
      () => false,
      () => true,
    );
    if (life.stopped || mine !== life.generation) return;
    life.deaf = deaf;
    if (deaf) store.set({ behind: 'missed' });
    readSnapshot().catch(() => {});
    for (const op of Object.keys(READS)) read(op).catch(() => {});
  }

  return { readSnapshot, read, load };
}

/** What was asked for over the link until now is old, and nothing new waits for it. */
function renew(life) {
  life.generation += 1;
  life.deaf = false;
  life.settings.reset();
}

/**
 * Saves the settings, in their turn among the reads of them. A save that nobody answered may still have been made, so
 * they are read again.
 */
function createSaves({ bridge, store, life, read }) {
  const reread = () => {
    if (!life.stopped) read('settings.get').catch(() => {});
  };

  /** A save the host of another link made: it counts once the settings of the host there is now are read. */
  async function readBack() {
    const stored = await read('settings.get').catch(() => false);
    if (!stored && !life.stopped) throw new HostError('unavailable', 'unread');
  }

  /** Saves `patch` and stores the settings the host answers with. A refusal, or another shape, rejects. */
  return function saveSettings(patch) {
    const mine = life.generation;
    const old = () => mine !== life.generation;
    const send = async () => {
      // A save that waited is never sent to another host than the one it was meant for.
      if (old()) throw new HostError('unavailable', 'closed');
      const answer = await bridge.call('settings.set', { patch });
      if (life.stopped) return;
      // The host of another link has saved it; what the page holds comes from the host there is now.
      if (old()) return 'elsewhere';
      const saved = isObject(answer) ? READS['settings.get'](answer) : null;
      if (!saved) throw new HostError('internal');
      store.set(saved);
    };
    return life.settings.run(send).then(
      // Outside the queued call: the read takes its own turn in that queue.
      (where) => (where === 'elsewhere' ? readBack() : undefined),
      (error) => {
        if (unanswered(error)) reread();
        throw error;
      },
    );
  };
}

/**
 * Tells the host that the notes of a migration have been shown, in the queue of the settings, so that a read asked for
 * before cannot bring them back. They go from the store when the host answers; a refusal rejects.
 */
function createNotices({ bridge, store, life, read }) {
  const reread = () => {
    if (!life.stopped) read('settings.get').catch(() => {});
  };

  return function seeNotices() {
    const mine = life.generation;
    const send = () => {
      if (mine !== life.generation) throw new HostError('unavailable', 'closed');
      return bridge.call('notices.seen', {});
    };
    return life.settings.run(send).then(
      () => {
        if (life.stopped) return;
        if (mine === life.generation) store.set({ notices: [] });
        reread();
      },
      (error) => {
        if (unanswered(error)) reread();
        throw error;
      },
    );
  };
}

/** Takes a changed link: one that comes online reads again, one that goes makes what was asked for old. */
function followLink({ store, life, load }, told) {
  const { reason, agents } = told;
  // A state the page does not know is never read as fine.
  const known = LINK_STATES.includes(told.state);
  const state = known ? told.state : 'offline';
  const last = store.get().link;
  const shown = known ? reason : null;
  if (last.state === state && last.reason === shown && last.agents === agents) return;
  const next = { link: { state, reason: shown, agents } };
  if (last.state === state) {
    store.set(next);
  } else if (state === 'online') {
    store.set(next);
    load();
  } else {
    renew(life);
    // The next host numbers its events from the start.
    store.set({ ...next, seq: -1, behind: 'waiting' });
  }
}

/** Keeps `store` up to date, until `stop`. */
export function createFeed({ bridge, store, router }) {
  // `deaf`: the host refused to send the events of this link. `drops`: the events of a wrong shape.
  const life = { generation: 0, events: 0, drops: 0, stopped: false, deaf: false, settings: createQueue() };
  const failures = createFailures(store);
  const { readSnapshot, read, load } = createReads({ bridge, store, failures, life });

  let asked = 0;
  let stored = 0;
  /** Reads the window's state. A refusal is the caller's; an answer older than the one kept changes nothing. */
  function readShell() {
    asked += 1;
    const mine = asked;
    return bridge.window('state').then((shell) => {
      if (life.stopped || mine < stored || !isShell(shell)) return;
      stored = mine;
      store.set({ shell });
    });
  }

  const handlers = {
    agents(data, seq) {
      const { link: now, seq: last } = store.get();
      if (now.state !== 'online' || seq <= last) return;
      const found = snapshotOf(data);
      if (!found) {
        globalThis.reportError?.(new Error('agents event: unknown shape'));
        life.drops += 1;
        store.set({ behind: 'missed' });
        return;
      }
      life.events += 1;
      store.set(failures.answered('snapshot.get', { ...found, seq, behind: null }));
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
    saveSettings: createSaves({ bridge, store, life, read }),
    seeNotices: createNotices({ bridge, store, life, read }),
    /** Settles once the shell's state is stored, or the shell refused. */
    readShell,
    stop() {
      life.stopped = true;
      off();
    },
  };
}
