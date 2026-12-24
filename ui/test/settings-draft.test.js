// One draft of the settings: what was changed, what is wrong with it, and what a save would send.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createDraft, known } from '../src/features/settings-draft/index.js';

const settings = () => ({
  ui: { theme: 'system', singleKeyShortcuts: true },
  permissionMode: 'default',
  limits: { maxAgents: 5 },
  rules: { localTemplate: null },
});

/** A draft and a count of what its subscribers heard. */
function made(doc = settings()) {
  const draft = createDraft(doc);
  const heard = { n: 0 };
  draft.subscribe(() => heard.n++);
  return { draft, heard, doc };
}

test('(+) a changed leaf is in the patch, with its group and nothing else', () => {
  const { draft, doc } = made();
  draft.set('ui.theme', 'dark');
  assert.equal(draft.get('ui.theme'), 'dark');
  assert.equal(draft.get('ui.singleKeyShortcuts'), true);
  assert.deepEqual(draft.changed(), ['ui.theme']);
  assert.deepEqual(draft.patch(), { ui: { theme: 'dark' } });
  draft.set('permissionMode', 'plan');
  assert.deepEqual(draft.patch(), { ui: { theme: 'dark' }, permissionMode: 'plan' });
  assert.equal(doc.ui.theme, 'system', 'the document it was given stays');
  assert.equal(doc.permissionMode, 'default');
});

test('(−) a change made back leaves nothing to save', () => {
  const { draft, heard } = made();
  draft.set('ui.theme', 'dark');
  draft.set('ui.theme', 'system');
  assert.deepEqual(draft.changed(), []);
  assert.deepEqual(draft.patch(), {});
  assert.equal(heard.n, 2);
  draft.set('ui.theme', 'system');
  draft.set('limits.maxAgents', 5);
  draft.discard();
  draft.setProblem('ui.theme', null);
  draft.rebase(settings());
  assert.equal(heard.n, 2, 'nothing that changes nothing is told');
});

test('(+) a problem makes a value changed, set clears it and discard drops all', () => {
  const { draft } = made();
  draft.set('limits.maxAgents', 5, 'Too many');
  assert.deepEqual(draft.changed(), ['limits.maxAgents'], 'a value with a problem counts as changed');
  assert.equal(draft.problemOf('limits.maxAgents'), 'Too many');
  assert.deepEqual(draft.problems(), ['limits.maxAgents']);
  draft.set('limits.maxAgents', 6);
  assert.equal(draft.problemOf('limits.maxAgents'), null);
  draft.setProblem('limits.maxAgents', 'Refused');
  assert.deepEqual(draft.patch(), { limits: { maxAgents: 6 } }, 'the patch holds a changed leaf, problem or not');
  draft.discard();
  assert.deepEqual([draft.changed(), draft.problems(), draft.patch()], [[], [], {}]);
  assert.equal(draft.get('limits.maxAgents'), 5);
});

test('(+) a problem of a value that was never changed is listed and can be cleared', () => {
  const { draft, heard } = made();
  draft.setProblem('permissionMode', 'Refused');
  assert.deepEqual(draft.changed(), ['permissionMode']);
  assert.deepEqual(draft.patch(), {});
  draft.setProblem('permissionMode', null);
  assert.deepEqual(draft.changed(), []);
  assert.equal(heard.n, 2);
});

test('(+) a newer document keeps the edits', () => {
  const { draft, heard } = made();
  draft.set('ui.theme', 'dark');
  const next = settings();
  next.limits.maxAgents = 7;
  draft.rebase(next);
  assert.deepEqual(draft.patch(), { ui: { theme: 'dark' } });
  assert.equal(draft.get('limits.maxAgents'), 7);
  assert.equal(heard.n, 2);
});

test('(−) a rebase drops an edit that is saved now, or whose key is gone, with its problem', () => {
  const { draft } = made();
  draft.set('ui.theme', 'dark', 'Odd');
  draft.set('limits.maxAgents', 8);
  draft.set('permissionMode', 'plan');
  const next = settings();
  next.ui.theme = 'dark';
  delete next.limits;
  draft.rebase(next);
  assert.deepEqual(draft.changed(), ['permissionMode']);
  assert.deepEqual(draft.problems(), []);
});

test('(−) without settings nothing is known or read, and earlier edits stay', () => {
  const { draft, heard } = made();
  draft.set('ui.theme', 'dark');
  draft.rebase(null);
  assert.equal(draft.get('ui.theme'), undefined);
  assert.equal(draft.known('ui.theme'), false);
  assert.deepEqual(draft.changed(), ['ui.theme']);
  draft.set('permissionMode', 'plan');
  assert.deepEqual(draft.patch(), { ui: { theme: 'dark' } });
  draft.rebase(settings());
  assert.equal(draft.get('ui.theme'), 'dark');
  assert.equal(heard.n, 3);
  const early = createDraft();
  assert.equal(early.get('ui.theme'), undefined);
  assert.equal(early.known('ui.theme'), false);
});

test('(+) known says whether the document has the key', () => {
  const doc = settings();
  for (const path of ['ui.theme', 'rules.localTemplate', 'permissionMode']) assert.equal(known(doc, path), true, path);
  assert.equal(made().draft.known('ui.theme'), true);
});

test('(−) a missing key, a bare group, a wrong type or a reserved name is never known', () => {
  const doc = { ...settings(), limits: 3, ...JSON.parse('{"__proto__": {"x": 1}}') };
  const paths = ['ui.zz', 'zz.zz', 'ui', 'limits.maxAgents', 'permissionMode.x', 'ui.theme.x', '', '.', 'ui.'];
  paths.push('__proto__.x', 'constructor.y', 'constructor', 'toString', 'ui.__proto__', 'ui.constructor');
  for (const path of paths) assert.equal(known(doc, path), false, path);
  assert.equal(known(null, 'ui.theme'), false);
  assert.equal(known(undefined, 'ui.theme'), false);
});

test('(−) a reserved path never lands in the patch or in a prototype', () => {
  const { draft, heard } = made(JSON.parse('{"__proto__": {"x": 1}, "constructor": {"y": 1}}'));
  draft.set('__proto__.x', 2);
  draft.set('constructor.y', 2);
  draft.setProblem('constructor.y', 'no');
  assert.deepEqual(draft.patch(), {});
  assert.deepEqual(draft.changed(), []);
  assert.equal(heard.n, 0);
  assert.equal({}.x, undefined);
});

test('(+) while a save is out a value equal to the saved one stays, and is compared after the answer', () => {
  const { draft, doc, heard } = made();
  draft.set('ui.theme', 'dark');
  const done = draft.hold();
  draft.set('ui.theme', 'system');
  draft.set('limits.maxAgents', 5);
  assert.deepEqual(draft.changed(), ['ui.theme', 'limits.maxAgents']);
  const next = settings();
  next.ui.theme = 'dark';
  draft.rebase(next);
  const before = heard.n;
  done();
  assert.equal(draft.get('ui.theme'), 'system');
  assert.deepEqual(draft.patch(), { ui: { theme: 'system' } });
  assert.deepEqual(draft.changed(), ['ui.theme']);
  assert.ok(heard.n > before);
  assert.equal(doc.ui.theme, 'system');
});

test('(−) after a refused save no edit is left that equals the document', () => {
  const { draft } = made();
  draft.set('ui.theme', 'dark');
  const done = draft.hold();
  draft.set('ui.theme', 'system');
  done();
  assert.deepEqual(draft.changed(), []);
  draft.set('limits.maxAgents', 5);
  assert.deepEqual(draft.changed(), []);
});

test('(+) the draft says a save is out, and its subscribers hear when it starts and ends', () => {
  const draft = createDraft({ limits: { maxAgents: 5 } });
  const heard = [];
  draft.subscribe(() => heard.push(draft.saving()));
  assert.equal(draft.saving(), false);
  const done = draft.hold();
  assert.equal(draft.saving(), true);
  done();
  assert.equal(draft.saving(), false);
  assert.deepEqual(heard, [true, false]);
});

test('(+) a subscriber may stop while it is told, and the others still hear', () => {
  const draft = createDraft(settings());
  const seen = [];
  const stop = draft.subscribe(() => {
    seen.push('a');
    stop();
  });
  draft.subscribe(() => seen.push('b'));
  draft.set('ui.theme', 'dark');
  draft.set('ui.theme', 'light');
  assert.deepEqual(seen, ['a', 'b', 'b']);
});
