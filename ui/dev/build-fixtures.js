// Writes the generated fixtures: the two snapshots with many rows, then fixtures.gen.js, which holds every fixture and
// ops.json as strings. The page cannot read them with fetch: its CSP allows no such request.
//   node ui/dev/build-fixtures.js
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const DEV = path.dirname(fileURLToPath(import.meta.url));
/** The time the fixtures are written at; the fake host moves their times to the present. */
const BASE = 1_700_000_000_000;
const MINUTE = 60_000;

/** A number of two digits only, so that no fixture id looks like a real one. */
const twoDigits = (n, length) => n.toString(2).padStart(length, '0').replaceAll('0', '2');
const sessionId = (n) => `11111111-1111-4111-8111-${twoDigits(n, 12)}`;

const MODELS = {
  fable: { id: 'claude-fable-5-2', label: 'Fable 5.2' },
  opus: { id: 'claude-opus-5-6', label: 'Opus 5.6' },
  sonnet: { id: 'claude-sonnet-5-6', label: 'Sonnet 5.6' },
  haiku: { id: 'claude-haiku-5-5', label: 'Haiku 5.5' },
};

function context(tokens, nikaStarted) {
  const window = 1_000_000;
  return {
    tokens,
    window,
    pct: Math.round((tokens / window) * 1000) / 10,
    compact_at: nikaStarted ? 320_000 : null,
    compaction: nikaStarted ? 'on' : 'none',
  };
}

// The host never marks an agent it started as `attention`, so those rows are sessions without an agent.
const STATUS = { working: 'working', waiting: 'waiting', ended: 'ended' };

/** One `SessionRow`. `spec.status` makes it an agent nika started, of the project `key`. */
function row(n, key, spec) {
  const { name, state, model = 'sonnet', attention = null, title = null, age = 5 } = spec;
  const agent = spec.agent ?? state !== 'attention';
  const status = spec.status ?? STATUS[state];
  const at = BASE - age * MINUTE;
  return {
    session: sessionId(n),
    agent: agent
      ? {
          id: twoDigits(n, 16),
          project: key,
          name: `agent-${n}`,
          model: MODELS[model].id,
          status,
          reason: status === 'failed' ? 'exit:3' : 'hook',
          since: at,
        }
      : null,
    state,
    attention,
    unverified: false,
    name,
    title,
    model: MODELS[model],
    context: context(20_000 + (n % 30) * 9_000, agent),
    cwd: `~/w/${spec.folder}`,
    worktree: null,
    branch: 'master',
    version: '2.1.332',
    started_at: at - 30 * MINUTE,
    last_activity: at,
    last_prompt: null,
    last_turn: { by: state === 'working' ? 'user' : 'assistant', at },
    bridge_url: null,
    report: null,
    subagents: [],
    subagents_more: 0,
    terminals: spec.terminals ?? 0,
  };
}

/** One project group; its rows are numbered from `first`. */
function group(key, name, folder, first, specs) {
  return {
    key,
    kind: 'project',
    name,
    dir: `~/w/${folder}`,
    hidden: 0,
    sessions: specs.map((spec, i) => row(first + i, key, { folder, ...spec })),
  };
}

const snapshot = (groups) => ({
  groups,
  hidden: 0,
  skipped: 0,
  more: 0,
  sessions_readable: true,
  transcripts_readable: true,
});

const PERMISSION = 'permission prompt';

function busySnapshot() {
  return snapshot([
    group('a'.repeat(16), 'web-shop', 'web-shop', 1, [
      { name: 'orchestrator', state: 'working', model: 'fable', title: 'Ship the new checkout', age: 0 },
      { name: 'checkout-form', state: 'working', age: 2, terminals: 1 },
      { name: 'payment-review', state: 'attention', model: 'opus', attention: PERMISSION, age: 8 },
      { name: 'cart-bug', state: 'ended', age: 200 },
    ]),
    group('b'.repeat(16), 'tide-api', 'tide-api', 5, [
      { name: 'rate-limits', state: 'working', age: 1 },
      { name: 'schema', state: 'attention', attention: 'question', age: 12 },
      { name: 'docs', state: 'waiting', model: 'haiku', age: 45 },
      { name: 'load-test', state: 'ended', status: 'failed', age: 1500 },
    ]),
    group('c'.repeat(16), 'notes', 'notes', 9, [
      { name: 'search', state: 'working', agent: false, age: 3 },
      { name: 'sync', state: 'working', agent: false, model: 'opus', age: 6 },
      { name: 'ideas', state: 'waiting', agent: false, age: 4000 },
    ]),
  ]);
}

/** A name with markup and a right-to-left mark, 300 characters long: the page has to show it as text. */
const HOSTILE = `<img src=x onerror=x><b>bold</b>\u202e`.padEnd(300, 'long ');

const OTHERS = [
  ['tide-api', 'tide-api'],
  [HOSTILE, 'hostile'],
  ['notes', 'notes'],
  ['atlas', 'atlas'],
  ['billing', 'billing'],
  ['relay', 'relay'],
  ['harbor', 'harbor'],
  ['ledger', 'ledger'],
  ['meadow', 'meadow'],
  ['orbit', 'orbit'],
  ['quartz', 'quartz'],
];

function manySnapshot() {
  const workers = Array.from({ length: 120 }, (_, i) => ({ name: `worker-${i + 1}`, state: 'working', age: i }));
  const others = OTHERS.map(([name, folder], i) => {
    const key = 'bcdefghijkl'[i].repeat(16);
    const specs = [{ name: 'main', state: i % 3 === 0 ? 'attention' : 'waiting', attention: null, age: i + 1 }];
    if (specs[0].state === 'attention') specs[0].attention = PERMISSION;
    return group(key, name, folder, 200 + i, specs);
  });
  return snapshot([group('a'.repeat(16), 'web-shop', 'web-shop', 1, workers), ...others]);
}

// Everything outside printable ASCII is written as a JSON escape, so that no hidden character stands in a file.
const escapeUnit = (unit) => `\\u${unit.charCodeAt(0).toString(16).padStart(4, '0')}`;
// `pct` is a float in the kernel, which writes a whole one as `11.0`; JavaScript would write `11`.
const asFloats = (json) => json.replace(/("pct": \d+)(?=,?\n)/g, '$1.0');
const toJson = (value) => `${asFloats(JSON.stringify(value, null, 2)).replace(/[^\x20-\x7e\n]/g, escapeUnit)}\n`;

const literal = (text) => `'${text.replaceAll('\\', '\\\\').replaceAll("'", "\\'").replaceAll('\n', '\\n')}'`;

/** One entry of the generated object as Biome formats it: a value that does not fit in 120 columns gets its own line. */
function entry(name, text) {
  const line = `  ${literal(name)}: ${literal(text)},`;
  return line.length <= 120 ? `${line}\n` : `  ${literal(name)}:\n    ${literal(text)},\n`;
}

/** The generated files as `{ <path under ui/dev>: text }`, from the other fixtures and ops.json under `dir`. */
export function render(dir = DEV) {
  const snapshots = {
    'snapshot-busy.json': toJson(busySnapshot()),
    'snapshot-many.json': toJson(manySnapshot()),
  };
  const read = (file) => fs.readFileSync(path.join(dir, file), 'utf8');
  const names = new Set([...fs.readdirSync(path.join(dir, 'fixtures')), ...Object.keys(snapshots)]);
  const entries = [...names].sort().map((name) => [name, snapshots[name] ?? read(path.join('fixtures', name))]);
  entries.push(['ops.json', read('ops.json')]);
  const body = entries.map(([name, text]) => entry(name, text)).join('');
  return {
    ...Object.fromEntries(Object.entries(snapshots).map(([name, text]) => [`fixtures/${name}`, text])),
    'fixtures.gen.js': `// Written by build-fixtures.js; do not edit.\nexport const FIXTURES = {\n${body}};\n`,
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  for (const [file, text] of Object.entries(render())) fs.writeFileSync(path.join(DEV, file), text);
}
