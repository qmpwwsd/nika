// What the page counts and says about sessions, from a snapshot alone.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { FIXTURES } from '../dev/fixtures.gen.js';
import { badge, counts, statusWord, stateView } from '../src/entities/session/index.js';
import { chip } from '../src/shared/index.js';
import { installDom } from './fake-dom.js';

const BUSY = JSON.parse(FIXTURES['snapshot-busy.json']);
const WEB = 'a'.repeat(16);
const TIDE = 'b'.repeat(16);
const NOTES = 'c'.repeat(16);

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());

const row = (state, agent = null) => ({ state, agent });
const group = (key, kind, sessions) => ({ key, kind, name: key, sessions });
const snapshotOf = (...groups) => ({ ...BUSY, groups });
const statusOf = (...sessions) => counts(snapshotOf(group('g', 'project', sessions))).groups.get('g').status;

test('(+) counts of the busy snapshot', () => {
  const c = counts(BUSY);
  assert.deepEqual([c.needsYou, c.working, c.waiting, c.projects, c.workingProjects], [2, 5, 2, 3, 3]);
  assert.deepEqual(c.groups.get(WEB), { status: 'attention', live: 3, needsYou: 1 });
  assert.deepEqual(c.groups.get(TIDE), { status: 'attention', live: 3, needsYou: 1 });
  assert.deepEqual(c.groups.get(NOTES), { status: 'working', live: 3, needsYou: 0 });
});

test('(−) no snapshot has no counts', () => assert.equal(counts(null), null));

test('(+) a project row says failed, working and waiting', () => {
  assert.deepEqual(['failed', 'working', 'waiting'].map(statusWord), ['failed', 'working', 'waiting']);
});

test('(−) the counts say the other statuses, and an unknown one adds no word', () => {
  const none = ['attention', 'ended', 'unseen', 'no-such-status', 'constructor', undefined];
  assert.deepEqual(
    none.map(statusWord),
    none.map(() => ''),
  );
});

test('(+) sessions of a folder count; only projects count as projects', () => {
  const c = counts(snapshotOf(group('f', 'folder', [row('attention'), row('working'), row('waiting')])));
  assert.deepEqual([c.needsYou, c.working, c.waiting, c.projects, c.workingProjects], [1, 1, 1, 0, 0]);
  const idle = counts(snapshotOf(group('p', 'project', [row('waiting')])));
  assert.deepEqual([idle.projects, idle.workingProjects], [1, 0]);
});

test('(−) a failed agent counts as failed only', () => {
  const failed = { status: 'failed' };
  const c = counts(snapshotOf(group('p', 'project', [row('attention', failed), row('working', failed)])));
  assert.deepEqual([c.needsYou, c.working, c.waiting, c.workingProjects], [0, 0, 0, 0]);
  assert.deepEqual(c.groups.get('p'), { status: 'failed', live: 0, needsYou: 0 });
});

test('(+) a group has its highest status', () => {
  const failed = row('ended', { status: 'failed' });
  assert.equal(statusOf(row('ended'), row('waiting')), 'waiting');
  assert.equal(statusOf(row('waiting'), row('working')), 'working');
  assert.equal(statusOf(row('working'), failed), 'failed');
  assert.equal(statusOf(failed, row('attention')), 'attention');
  assert.equal(statusOf(), 'ended');
});

test('(+) badge', () => assert.deepEqual([0, 1, 99, 100].map(badge), ['', '1', '99', '99+']));

test('(+) each row state has a status, a label and an icon', () => {
  for (const state of ['attention', 'working', 'waiting', 'ended']) {
    const { status, label, icon } = stateView(row(state));
    assert.equal(status, state);
    // The words and the icon are the ones the chip of that status has.
    const drawn = chip({ status });
    assert.equal(drawn.textContent, label);
    const shape = (element) => element.querySelector('path').getAttribute('d');
    assert.equal(shape(drawn), shape(chip({ status, label, icon })));
  }
  assert.deepEqual(stateView(row('unseen')), { status: 'ended', label: 'Not seen yet', icon: 'eye' });
});

test('(−) a state nobody knows is Unknown and throws nothing', () => {
  for (const state of ['planet', 'toString', '__proto__']) {
    assert.deepEqual(stateView(row(state)), { status: 'ended', label: 'Unknown', icon: 'stop' }, state);
  }
});

test('(−) a failed agent wins over its row state', () => {
  for (const state of ['attention', 'working', 'ended', 'unseen']) {
    assert.deepEqual(stateView(row(state, { status: 'failed' })), { status: 'failed', label: 'Failed', icon: 'x' });
  }
  assert.equal(stateView(row('working', { status: 'working' })).status, 'working');
});
