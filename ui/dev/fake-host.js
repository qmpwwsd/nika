// A stand-in for the shell and the host, over made-up data. It is a test tool: nothing of ui/src imports it, and it
// is never shipped. It answers `invoke` and sends events the way Tauri does.

export const SCENARIOS = ['busy', 'empty', 'many', 'offline', 'mismatch', 'loading'];

/** The time the fixtures are written at. */
const BASE = 1_700_000_000_000;
/** The keys of the fixtures that hold a time. */
const TIMES = new Set(['since', 'started_at', 'last_activity', 'at']);

const ONLINE = { state: 'online', reason: null, agents: null };
const LINKS = {
  offline: { state: 'offline', reason: 'no-host', agents: null },
  mismatch: { state: 'mismatch', reason: 'proto', agents: 3 },
};
const SNAPSHOTS = { empty: 'snapshot-empty.json', many: 'snapshot-many.json' };
const WINDOW_ACTIONS = ['state', 'minimize', 'close', 'zoom-in', 'zoom-out', 'zoom-reset'];
const SHELL_STATE = {
  version: '1.0.0',
  fake: true,
  login_item: null,
  zoom: 1,
  config_dir: '~/.config/nika',
  state_dir: '~/.local/state/nika',
};

const refuse = (code, reason) => Promise.reject(reason ? { code, reason } : { code });

export function createFakeHost({ fixtures, ops, now = Date.now, scenario = 'busy', awaits = false }) {
  const listeners = new Map();
  let current = SCENARIOS.includes(scenario) ? scenario : 'busy';
  let seq = 0;
  const saved = {};
  const link = () => LINKS[current] ?? ONLINE;

  const read = (name) =>
    JSON.parse(fixtures[name], (key, value) =>
      TIMES.has(key) && typeof value === 'number' ? value + now() - BASE : value,
    );

  /** The entry of `op` in the two lists the host answers; an event is none of them. */
  function entryOf(op) {
    const list = [ops.kernel, ops.host_wire].find((one) => Object.hasOwn(one, op));
    return list && !list[op].event ? list[op] : null;
  }

  /** Lays `patch` one level deep over `target`: a group is merged, any other value replaces. */
  function lay(target, patch) {
    for (const [key, value] of Object.entries(patch)) {
      target[key] = typeof value === 'object' && value !== null ? { ...target[key], ...value } : value;
    }
  }

  function settings(view) {
    if (awaits) lay(view.settings, read('settings-awaits.json'));
    lay(view.settings, saved);
    return view;
  }

  function hostCall(op, args) {
    if (current === 'loading') return new Promise(() => {});
    if (link().state !== 'online') return refuse('unavailable', link().reason);
    const entry = entryOf(op);
    if (!entry) return refuse('unsupported');
    if (op === 'ping') return Promise.resolve({});
    if (op === 'subscribe') return Promise.resolve({ topics: args?.topics ?? [] });
    if (op === 'snapshot.get') return Promise.resolve(read(SNAPSHOTS[current] ?? entry.fixture));
    // What was saved is remembered for the reads that follow.
    if (op === 'settings.set') lay(saved, args?.patch ?? {});
    const answer = read(entry.fixture);
    return Promise.resolve(op.startsWith('settings.') ? settings(answer) : answer);
  }

  function push({ ev, data, seq: given }) {
    seq = given ?? seq + 1;
    const payload = { ev, seq, data };
    for (const fn of listeners.get('host_event') ?? []) {
      fn({ event: 'host_event', payload: structuredClone(payload) });
    }
  }

  const tellLink = () => push({ ev: 'shell.link', data: link() });

  function invoke(command, args) {
    if (command === 'host_call') return hostCall(args.op, args.args);
    if (command === 'window') {
      if (!WINDOW_ACTIONS.includes(args.action)) return refuse('invalid');
      // The shell tells the link when the page first asks for the window's state.
      if (args.action === 'state') queueMicrotask(tellLink);
      return Promise.resolve({ ...SHELL_STATE });
    }
    if (['open_link', 'theme', 'pick_folder'].includes(command)) return Promise.resolve(null);
    return refuse('unsupported');
  }

  function listen(name, fn) {
    const set = listeners.get(name) ?? new Set();
    listeners.set(name, set.add(fn));
    return Promise.resolve(() => set.delete(fn));
  }

  /** Changes what the host holds. The page sees the link go and come, and loads again. */
  function change(name) {
    if (!SCENARIOS.includes(name)) return;
    current = name;
    push({ ev: 'shell.link', data: { state: 'connecting', reason: null, agents: null } });
    tellLink();
  }

  return { invoke, listen, push, scenario: change };
}
