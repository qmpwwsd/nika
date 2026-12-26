// A stand-in for the shell and the host, over made-up data. It is a test tool: nothing of ui/src imports it, and it
// is never shipped. It answers `invoke` and sends events the way Tauri does.

export const SCENARIOS = [
  'busy',
  'empty',
  'many',
  'offline',
  'not-nika',
  'no-program',
  'mismatch',
  'notices',
  'loading',
];

/** The time the fixtures are written at. */
const BASE = 1_700_000_000_000;
/** The keys of the fixtures that hold a time. */
const TIMES = new Set(['since', 'started_at', 'last_activity', 'at']);

const ONLINE = { state: 'online', reason: null, agents: null };
const offline = (reason) => ({ state: 'offline', reason, agents: null });
/** What a first start after moving from the old nika would tell, until `notices.seen`. */
const MOVED = {
  notices: ['nika moved your settings to the new format. A copy of the old file is in its state folder.'],
  warnings: ['A setting that nika does not know was left out.'],
};
const LINKS = {
  offline: offline('not-running'),
  'not-nika': offline('not-nika'),
  'no-program': offline('no-program'),
  mismatch: { state: 'mismatch', reason: 'proto', agents: 3 },
};
const SNAPSHOTS = { empty: 'snapshot-empty.json', many: 'snapshot-many.json' };
const WINDOW_ACTIONS = ['state', 'minimize', 'close', 'zoom-in', 'zoom-out', 'zoom-reset'];
const SHELL_STATE = {
  version: '1.0.0',
  fake: true,
  login_item: null,
  login_error: false,
  zoom: 1,
  config_dir: '~/.config/nika',
  state_dir: '~/.local/state/nika',
};

const refuse = (code, reason) => Promise.reject(reason ? { code, reason } : { code });
const isObject = (value) => typeof value === 'object' && value !== null && !Array.isArray(value);

/** Lays `patch` one level deep over `target`: a group is merged, any other value replaces. */
function lay(target, patch) {
  for (const [key, value] of Object.entries(patch)) {
    target[key] = typeof value === 'object' && value !== null ? { ...target[key], ...value } : value;
  }
}

const within = (low, high) => (value) => Number.isInteger(value) && value >= low && value <= high;
const oneOf =
  (...names) =>
  (value) =>
    names.includes(value);
const bool = oneOf(true, false);
const NOT_A_BOOL = 'must be true or false';

/** The values the host checks, in the order of its keys, with its words: copies of `schema.rs`. */
const VALUES = [
  [
    'remoteControl',
    'prefix',
    (value) => typeof value === 'string' && /^([a-z0-9][a-z0-9-]{0,19})?$/.test(value),
    'must be empty or a prefix of a-z, 0-9 and -',
  ],
  ['limits', 'maxAgents', within(1, 8), 'must be an integer from 1 to 8'],
  ['ui', 'pageWidth', oneOf('full', 'compact'), 'must be full or compact'],
  ['ui', 'density', oneOf('comfortable', 'compact'), 'must be comfortable or compact'],
  ['ui', 'sessionView', oneOf('chat', 'split', 'terminal'), 'must be chat, split or terminal'],
  ['compaction', 'pct', within(20, 95), 'must be an integer from 20 to 95'],
  ['attachments', 'keepDays', within(1, 30), 'must be an integer from 1 to 30'],
  ['terminal', 'engine', oneOf('xterm', 'ghostty'), 'must be xterm or ghostty'],
  [
    'terminal',
    'theme',
    oneOf(
      'nika',
      'catppuccin-latte',
      'catppuccin-frappe',
      'catppuccin-macchiato',
      'catppuccin-mocha',
      'tokyo-night-night',
      'tokyo-night-storm',
      'tokyo-night-moon',
      'tokyo-night-day',
    ),
    'unknown theme',
  ],
  ['host', 'afterRestart', oneOf('ask', 'resume', 'nothing'), 'must be ask, resume or nothing'],
  ['notifications', 'needsYou', bool, NOT_A_BOOL],
  ['notifications', 'workflowFailed', bool, NOT_A_BOOL],
];

/** Why the host would refuse `patch` over the settings `doc`, or null. */
function faultOf(patch, doc) {
  if (!isObject(patch)) return { code: 'invalid' };
  const invalid = (field, why) => ({ code: 'invalid', detail: { field, why } });
  const groups = Object.entries(patch);
  if (groups.some(([key]) => key === 'defaults' || !Object.hasOwn(doc, key))) {
    return invalid('patch', 'unknown or read-only key');
  }
  for (const [key, value] of groups) {
    if (!isObject(doc[key])) continue;
    if (!isObject(value)) return invalid(key, 'must be an object');
    if (Object.keys(value).some((sub) => !Object.hasOwn(doc[key], sub))) return invalid(key, 'unknown key');
  }
  const bad = VALUES.find(([group, key, holds]) => patch[group]?.[key] !== undefined && !holds(patch[group][key]));
  return bad ? invalid(`${bad[0]}.${bad[1]}`, bad[3]) : null;
}

export function createFakeHost({ fixtures, ops, now = Date.now, scenario = 'busy', awaits = false }) {
  const listeners = new Map();
  let current = SCENARIOS.includes(scenario) ? scenario : 'busy';
  let seq = 0;
  const saved = {};
  let nextFault = null;
  let seen = false;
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

  /** The settings view of the fixtures, with the keys the host lacks when `awaits`. */
  function known(view) {
    if (awaits) lay(view.settings, read('settings-awaits.json'));
    return view;
  }

  function settings(view) {
    lay(known(view).settings, saved);
    // What `notices.seen` ended is told no more.
    if (seen) return { ...view, warnings: [], notices: [] };
    return current === 'notices' ? { ...view, ...MOVED } : view;
  }

  /** `settings.set`: all of the patch is remembered, or none of it. */
  function save(patch, entry) {
    const fault = nextFault ?? faultOf(patch, known(read(entry.fixture)).settings);
    nextFault = null;
    if (fault) return Promise.reject(fault);
    lay(saved, patch);
    return Promise.resolve(settings(read(entry.fixture)));
  }

  function hostCall(op, args) {
    if (current === 'loading') return new Promise(() => {});
    if (link().state !== 'online') return refuse('unavailable', link().reason);
    const entry = entryOf(op);
    if (!entry) return refuse('unsupported');
    if (op === 'ping') return Promise.resolve({});
    if (op === 'notices.seen') {
      seen = true;
      return Promise.resolve({});
    }
    if (op === 'subscribe') return Promise.resolve({ topics: args?.topics ?? [] });
    if (op === 'snapshot.get') return Promise.resolve(read(SNAPSHOTS[current] ?? entry.fixture));
    // What was saved is remembered for the reads that follow.
    if (op === 'settings.set') return save(args?.patch, entry);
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

  /** For a test: the next `settings.set` is refused with `error` and saves nothing. */
  function refuseNextSave(error) {
    nextFault = error;
  }

  return { invoke, listen, push, scenario: change, refuseNextSave };
}
