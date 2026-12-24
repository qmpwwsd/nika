// Models & effort: the list of models, a saved id that is not in it, and a custom id.
import assert from 'node:assert/strict';
import { after, before, beforeEach, test } from 'node:test';
import { models } from '../src/pages/settings/models.js';
import { installDom } from './fake-dom.js';
import { choose, clear, draw, hintOf, MODELS, optionsOf, rowOf, selectOf } from './settings-section.js';

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());
beforeEach(clear);

const BAD = 'Letters, digits and . _ - [ ] only, 64 at most.';
const UNREAD = 'The list of models could not be read.';

const input = (row) => row.el.querySelector('input');
const problem = (row) => row.el.querySelector('.set-problem')?.textContent ?? null;
const custom = (row) => selectOf(row).querySelectorAll('option').at(-1).getAttribute('value');
const chooseCustom = (row) => choose(row, custom(row));
function type(row, text) {
  input(row).value = text;
  input(row).fire('input');
}

test('(+) the options are grouped Latest, Aliases, Older, each with its context size, and Custom last', () => {
  const made = draw(models, { state: { models: [...MODELS].reverse() } });
  const row = rowOf(made, 'Builder');
  const groups = selectOf(row).querySelectorAll('optgroup');
  assert.deepEqual(
    groups.map((el) => el.getAttribute('label')),
    ['Latest', 'Aliases', 'Older'],
  );
  assert.equal(groups[0].querySelectorAll('option')[0].textContent, 'Haiku 5.5 · 1M');
  assert.equal(groups[2].querySelectorAll('option')[0].textContent, 'Haiku 4.5 · 200K');
  assert.equal(optionsOf(row).at(-1), 'Custom');
  assert.equal(selectOf(row).value, 'claude-sonnet-5-6');
  choose(row, 'best');
  assert.equal(made.draft.get('models.builder'), 'best');
});

test('(−) a model without a label or a size shows its id, and hidden characters are taken out', () => {
  const list = [
    { id: 'bare' },
    { id: 'x', label: 'a\u202eb\nc', group: 'latest', window: '1M' },
    { id: 'odd', group: 'constructor' },
  ];
  const made = draw(models, { state: { models: list } });
  const row = rowOf(made, 'Scout');
  assert.deepEqual(optionsOf(row), ['claude-haiku-5-5 (not in the list)', 'abc', 'bare', 'odd', 'Custom']);
  assert.deepEqual(
    selectOf(row)
      .querySelectorAll('optgroup')
      .map((el) => el.getAttribute('label')),
    ['Latest'],
  );
});

test('(+) a saved model that is not listed stays selected', () => {
  const made = draw(models, { patch: { models: { orchestrator: 'my-model' } } });
  const row = rowOf(made, 'Orchestrator');
  assert.equal(optionsOf(row)[0], 'my-model (not in the list)');
  assert.equal(selectOf(row).value, 'my-model');
  assert.equal(input(row), null);
  choose(row, 'best');
  assert.equal(optionsOf(row)[0], 'my-model (not in the list)');
  choose(row, 'my-model');
  assert.deepEqual(made.draft.changed(), []);
});

test('(+) without a list the saved id shows; a list that arrives keeps the edit, the element and the focus', () => {
  const made = draw(models, { state: { models: null } });
  const row = rowOf(made, 'Builder');
  assert.deepEqual(optionsOf(row), ['claude-sonnet-5-6', 'Custom']);
  assert.equal(hintOf(row).includes(UNREAD), false);
  made.draft.set('models.builder', 'best');
  const el = selectOf(row);
  el.focus();
  made.store.set({ models: MODELS });
  assert.equal(selectOf(row), el);
  assert.equal(document.activeElement, el);
  assert.equal(el.value, 'best');
  assert.equal(optionsOf(row).includes('Fable 5.2 · 1M'), true);
});

test('(−) a refused read of the list says so, and only then', () => {
  const made = draw(models, { state: { models: null } });
  const row = rowOf(made, 'Scout');
  assert.equal(hintOf(row), 'Finds files and facts');
  made.store.set({ failed: { 'models.list': 'internal' } });
  assert.equal(hintOf(row), `Finds files and facts. ${UNREAD}`);
  assert.equal(selectOf(row).value, 'claude-haiku-5-5');
  made.store.set({ failed: {}, models: MODELS });
  assert.equal(hintOf(row), 'Finds files and facts');
});

test('(+) Custom opens a field with the value the row had, and takes the focus', () => {
  const made = draw(models);
  const row = rowOf(made, 'Reasoner');
  chooseCustom(row);
  assert.equal(input(row).value, 'claude-opus-5-6');
  assert.equal(document.activeElement, input(row));
  assert.deepEqual(made.draft.changed(), []);
  for (const good of ['my-model', 'a.b_c-d[1m]', 'x'.repeat(64)]) {
    type(row, good);
    assert.equal(made.draft.get('models.reasoner'), good);
    assert.equal(problem(row), null, good);
    assert.equal(selectOf(row).value, custom(row));
  }
});

test('(−) a custom id with a space or a slash has an error and is not saved', () => {
  const made = draw(models);
  const row = rowOf(made, 'Reasoner');
  chooseCustom(row);
  for (const bad of ['a b', 'a/b', '', '-a', 'x'.repeat(65)]) {
    type(row, bad);
    assert.equal(problem(row), BAD, JSON.stringify(bad));
    assert.deepEqual(made.draft.problems(), ['models.reasoner']);
    assert.equal(input(row).getAttribute('aria-invalid'), 'true');
    assert.equal(selectOf(row).getAttribute('aria-invalid'), null);
  }
  row.focus();
  assert.equal(document.activeElement, input(row));
});

test('(+) a listed model takes the field and its problem away', () => {
  const made = draw(models);
  const row = rowOf(made, 'Builder');
  chooseCustom(row);
  type(row, 'a b');
  choose(row, 'best');
  assert.equal(input(row), null);
  assert.equal(problem(row), null);
  assert.deepEqual(made.draft.problems(), []);
  assert.equal(made.draft.get('models.builder'), 'best');
});

/** The marks of Custom chosen again, after a bad id was left by `leave`. */
function marksAfter(leave) {
  const made = draw(models);
  const row = rowOf(made, 'Builder');
  chooseCustom(row);
  type(row, 'a b');
  leave(made, row);
  chooseCustom(row);
  return [input(row).getAttribute('aria-invalid'), input(row).getAttribute('aria-describedby')];
}

test('(−) Custom chosen again after a bad id and a listed model is not marked as invalid', () => {
  assert.deepEqual(
    marksAfter((_made, row) => choose(row, 'best')),
    [null, null],
  );
});

test('(−) Custom chosen again after a bad id and Discard is not marked as invalid', () => {
  assert.deepEqual(
    marksAfter((made) => made.draft.discard()),
    [null, null],
  );
});

test('(−) a pasted id that is too long is not cut: it shows the problem', () => {
  const made = draw(models);
  const row = rowOf(made, 'Builder');
  chooseCustom(row);
  // A browser cuts a paste to maxlength without a word, so the field has none.
  assert.equal(input(row).getAttribute('maxlength'), null);
  type(row, 'x'.repeat(65));
  assert.equal(problem(row), BAD);
  assert.deepEqual(made.draft.problems(), ['models.builder']);
});

test('(+) typing the saved id back keeps the field; Discard brings the saved choice back', () => {
  const made = draw(models);
  const row = rowOf(made, 'Builder');
  chooseCustom(row);
  type(row, 'mine');
  type(row, 'claude-sonnet-5-6');
  assert.deepEqual(made.draft.changed(), []);
  assert.notEqual(input(row), null);
  type(row, 'a b');
  made.draft.discard();
  assert.equal(input(row), null);
  assert.equal(problem(row), null);
  assert.equal(selectOf(row).value, 'claude-sonnet-5-6');
});

test('(+) a row drawn again over a custom edit shows the field, over a saved custom id it does not', () => {
  const made = draw(models);
  made.draft.set('models.scout', 'mine');
  const again = models.render({ draft: made.draft, store: made.store });
  const row = rowOf(again, 'Scout');
  assert.equal(input(row).value, 'mine');
  for (const one of again.rows) one.stop();

  made.draft.rebase({ ...made.doc, models: { ...made.doc.models, scout: 'mine' } });
  const saved = models.render({ draft: made.draft, store: made.store });
  assert.equal(input(rowOf(saved, 'Scout')), null);
  for (const one of saved.rows) one.stop();
});
