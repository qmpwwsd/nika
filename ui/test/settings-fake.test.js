// The fake host refuses the values of the last five sections that the real host refuses, with its words.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createFakeHost } from '../dev/fake-host.js';
import { FIXTURES } from '../dev/fixtures.gen.js';

const OPS = JSON.parse(FIXTURES['ops.json']);
const host = () => createFakeHost({ fixtures: FIXTURES, ops: OPS });
const save = (on, patch) => on.invoke('host_call', { op: 'settings.set', args: { patch } });

const PCT = ['compaction.pct', 'must be an integer from 20 to 95'];
const DAYS = ['attachments.keepDays', 'must be an integer from 1 to 30'];
const PREFIX = ['remoteControl.prefix', 'must be empty or a prefix of a-z, 0-9 and -'];
const ENGINE = ['terminal.engine', 'must be xterm or ghostty'];
const THEME = ['terminal.theme', 'unknown theme'];

const REFUSED = [
  [{ compaction: { pct: 19 } }, PCT],
  [{ compaction: { pct: 96 } }, PCT],
  [{ compaction: { pct: 80.5 } }, PCT],
  [{ compaction: { pct: '80' } }, PCT],
  [{ attachments: { keepDays: 0 } }, DAYS],
  [{ attachments: { keepDays: 31 } }, DAYS],
  [{ remoteControl: { prefix: 'Ab' } }, PREFIX],
  [{ remoteControl: { prefix: 'a b' } }, PREFIX],
  [{ remoteControl: { prefix: 'a_b' } }, PREFIX],
  [{ remoteControl: { prefix: '-a' } }, PREFIX],
  [{ remoteControl: { prefix: 'a'.repeat(21) } }, PREFIX],
  [{ remoteControl: { prefix: null } }, PREFIX],
  [{ terminal: { engine: 'vim' } }, ENGINE],
  [{ terminal: { theme: 'solarized' } }, THEME],
  // The host names the first in the order of its keys.
  [{ terminal: { theme: 'x' }, compaction: { pct: 1 } }, PCT],
];

const TAKEN = [
  { compaction: { pct: 20 } },
  { compaction: { pct: 45 } },
  { compaction: { pct: 95 } },
  { attachments: { keepDays: 1 } },
  { attachments: { keepDays: 30 } },
  { remoteControl: { prefix: '' } },
  { remoteControl: { prefix: `a-${'1'.repeat(18)}` } },
  { remoteControl: { prefix: 'a-' } },
  { terminal: { engine: 'ghostty' } },
  ...[
    'nika',
    'catppuccin-latte',
    'catppuccin-frappe',
    'catppuccin-macchiato',
    'catppuccin-mocha',
    'tokyo-night-night',
    'tokyo-night-storm',
    'tokyo-night-moon',
    'tokyo-night-day',
  ].map((theme) => ({ terminal: { theme } })),
];

test('(−) a value the host refuses is refused with its words', async () => {
  for (const [patch, [field, why]] of REFUSED) {
    await assert.rejects(save(host(), patch), { code: 'invalid', detail: { field, why } }, JSON.stringify(patch));
  }
});

test('(+) a value at the edge of the host rules is saved', async () => {
  for (const patch of TAKEN) {
    const { settings } = await save(host(), patch);
    for (const [group, keys] of Object.entries(patch)) {
      for (const [key, value] of Object.entries(keys)) assert.equal(settings[group][key], value, `${group}.${key}`);
    }
  }
});
