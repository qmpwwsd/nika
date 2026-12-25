// What a control shows when it is set from outside, how it is switched off with words, and the two controls of
// Settings: the select and the stepper.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { field, segmented, select, stepper, toggle } from '../src/shared/index.js';
import { focus, installDom } from './fake-dom.js';

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());

/** Mounts the node, so it can take focus. */
function mount(node) {
  document.body.replaceChildren(node);
  return node;
}

const radios = (el) => el.querySelectorAll('[role="radio"]');
const checked = (el) => radios(el).map((n) => n.getAttribute('aria-checked'));
const words = (el) => el.querySelector('.why')?.textContent ?? null;
const describedBy = (el) => (el.getAttribute('aria-describedby') ?? '').split(' ').filter(Boolean);

const OPTIONS = [
  { value: 'a', label: 'Alpha' },
  { value: 'b', label: 'Beta' },
];

test('(+) a toggle and a segmented control show a set value without telling, and keep the focus', () => {
  let calls = 0;
  const flip = toggle({ label: 'Auto', on: false, onChange: () => calls++ });
  mount(flip.el);
  flip.el.focus();
  flip.set(true);
  assert.equal(flip.el.getAttribute('aria-checked'), 'true');
  assert.equal(flip.el.querySelector('.switch-word').textContent, 'On');
  flip.set('yes');
  assert.equal(flip.el.getAttribute('aria-checked'), 'false');
  assert.equal(focus.el, flip.el);

  const group = segmented({ label: 'View', options: OPTIONS, value: 'a', onChange: () => calls++ });
  mount(group.el);
  radios(group.el)[0].focus();
  group.set('b');
  assert.deepEqual(checked(group.el), ['false', 'true']);
  assert.equal(focus.el, radios(group.el)[0]);
  group.set('z');
  assert.deepEqual(checked(group.el), ['false', 'false']);
  assert.equal(calls, 0);
});

test('(+) a field leaves its input alone when it already holds the text', () => {
  const made = field({ label: 'Name', value: 'ab' });
  let writes = 0;
  let held = made.target.value;
  Object.defineProperty(made.target, 'value', {
    get: () => held,
    set: (next) => {
      writes++;
      held = next;
    },
  });
  made.set('ab');
  assert.equal(writes, 0);
  made.set('abc');
  made.set(null);
  assert.deepEqual([writes, held], [2, '']);
});

/** Each control with a choice that must not happen while it is off. */
function controls(heard) {
  const flip = toggle({ label: 'A', on: false, onChange: heard });
  const group = segmented({ label: 'B', options: OPTIONS, value: 'a', onChange: heard });
  const list = select({ label: 'C', options: OPTIONS, value: 'a', onChange: heard });
  const step = stepper({ label: 'D', value: 3, min: 1, max: 8, onChange: heard });
  const text = field({ label: 'E', value: 'x', onInput: heard });
  return { flip, group, list, step, text };
}

/** Tries every way a user has to change one of `made`. */
function poke({ flip, group, list, step, text }) {
  flip.el.click();
  radios(group.el)[1].dispatchEvent({ type: 'click', bubbles: true });
  list.target.value = 'b';
  list.target.fire('change');
  step.target.fire('keydown', { key: 'ArrowUp' });
  for (const button of step.el.querySelectorAll('button')) button.dispatchEvent({ type: 'click', bubbles: true });
  text.target.value = 'y';
  text.target.fire('input');
}

test('(−) switched off with words, no control changes, and each says why', () => {
  let calls = 0;
  const made = controls(() => calls++);
  for (const [name, control] of Object.entries(made)) {
    mount(control.el);
    control.setOff('Not now');
    control.setOff('Not now');
    assert.equal(control.target.getAttribute('aria-disabled'), 'true', name);
    assert.equal(control.el.querySelectorAll('.why').length, 1, name);
    assert.equal(words(control.el), 'Not now', name);
    const why = control.el.querySelector('.why');
    assert.ok(describedBy(control.target).includes(why.getAttribute('id')), name);
  }
  poke(made);
  assert.equal(calls, 0);
  assert.equal(made.list.target.value, 'a', 'the choice is put back');
  assert.equal(made.flip.el.disabled, false, 'it stays focusable');
  assert.equal(made.step.target.textContent, '3');
  assert.equal(made.text.target.getAttribute('readonly'), '');
});

test('(+) switched on again, a control works and nothing of the reason stays', () => {
  let calls = 0;
  const made = controls(() => calls++);
  for (const [name, control] of Object.entries(made)) {
    mount(control.el);
    control.setOff('Not now');
    control.setOff(null);
    assert.equal(control.target.hasAttribute('aria-disabled'), false, name);
    assert.equal(control.el.querySelector('.why'), null, name);
    assert.equal(control.target.hasAttribute('aria-describedby'), false, name);
  }
  poke(made);
  assert.ok(calls >= 5);
  assert.equal(made.text.target.hasAttribute('readonly'), false);
});

test('(+) switching on lifts a disabling given at the start', () => {
  const flip = toggle({ label: 'A', on: true, disabled: true });
  const group = segmented({ label: 'B', options: OPTIONS, value: 'a', disabled: true });
  flip.setOff(null);
  group.setOff(null);
  assert.equal(flip.el.disabled, false);
  assert.deepEqual(
    radios(group.el).map((n) => n.disabled),
    [false, false],
  );
});

test('(+) an error of a field stays described through off and on', () => {
  const made = field({ label: 'Name', hint: 'Short', error: 'Bad' });
  mount(made.el);
  const before = describedBy(made.target);
  made.setOff('Not now');
  made.setOff(null);
  assert.deepEqual(describedBy(made.target), before);
  assert.equal(before.length, 2);
});

const MODELS = [
  { value: 'x', label: 'Loose' },
  { value: 'o', label: 'Opus', group: 'Latest' },
  { value: 'best', label: 'Best', group: 'Aliases' },
  { value: 's', label: 'Sonnet', group: 'Latest' },
  { value: 200000, label: '200K' },
];

test('(+) a select names itself, groups in order of appearance and gives back the value with its type', () => {
  const heard = [];
  const made = select({ label: 'Model', options: MODELS, value: 'best', onChange: (v) => heard.push(v) });
  assert.equal(made.target.tag, 'select');
  assert.equal(made.target.getAttribute('aria-label'), 'Model');
  assert.equal(made.target.value, 'best');
  const groups = made.target.children.filter((n) => n.tag === 'optgroup');
  assert.deepEqual(
    groups.map((g) => g.getAttribute('label')),
    ['Latest', 'Aliases'],
  );
  assert.deepEqual(
    groups[0].children.map((o) => [o.getAttribute('value'), o.textContent]),
    [
      ['o', 'Opus'],
      ['s', 'Sonnet'],
    ],
  );
  assert.deepEqual(
    made.target.children.map((n) => n.tag),
    ['option', 'optgroup', 'optgroup', 'option'],
  );
  made.target.value = '200000';
  made.target.fire('change');
  assert.deepEqual(heard, [200000]);
});

test('(+) a select takes new options, keeps its element, value and focus, and gives back the new types', () => {
  const heard = [];
  const made = select({
    label: 'N',
    options: [{ value: 'b', label: 'Beta' }],
    value: 'b',
    onChange: (v) => heard.push(v),
  });
  mount(made.el);
  made.target.focus();
  made.setOptions([...OPTIONS, { value: 3, label: 'Three' }]);
  assert.equal(made.target.value, 'b');
  assert.equal(focus.el, made.target);
  assert.deepEqual(
    made.target.querySelectorAll('option').map((el) => el.textContent),
    ['Alpha', 'Beta', 'Three'],
  );
  made.target.value = '3';
  made.target.fire('change');
  assert.deepEqual(heard, [3]);
});

test('(−) new options without the value leave none chosen', () => {
  const made = select({ label: 'N', options: OPTIONS, value: 'b' });
  made.setOptions([OPTIONS[0]]);
  assert.equal(made.target.value, '');
});

test('(−) a select value that is no option leaves none chosen, and labels are text', () => {
  const made = select({ label: 'Model', options: [{ value: 'a', label: '<b>\u202ex', group: '<i>' }], value: 'z' });
  assert.equal(made.target.value, '');
  made.set('a');
  assert.equal(made.target.value, 'a');
  made.set(undefined);
  assert.equal(made.target.value, '');
  assert.equal(made.target.querySelector('option').textContent, '<b>x');
  assert.equal(made.target.querySelector('optgroup').getAttribute('label'), '<i>');
  assert.equal(made.el.querySelector('b'), null);
});

const value = (made) => ['aria-valuenow', 'aria-valuetext'].map((name) => made.target.getAttribute(name));
const key = (made, name, extra = {}) => made.target.fire('keydown', { key: name, ...extra }).defaultPrevented;

test('(+) a stepper is one tab stop with a value, and arrows, Home and End move it', () => {
  const heard = [];
  const made = stepper({
    label: 'Pct',
    value: 60,
    min: 50,
    max: 95,
    step: 5,
    unit: ' %',
    onChange: (v) => heard.push(v),
  });
  assert.equal(made.target.getAttribute('role'), 'spinbutton');
  assert.equal(made.target.getAttribute('tabindex'), '0');
  assert.equal(made.target.getAttribute('aria-label'), 'Pct');
  assert.deepEqual(
    [made.target.getAttribute('aria-valuemin'), made.target.getAttribute('aria-valuemax')],
    ['50', '95'],
  );
  assert.deepEqual(value(made), ['60', '60 %']);
  const buttons = made.el.querySelectorAll('button');
  assert.deepEqual(
    buttons.map((b) => [b.getAttribute('aria-label'), b.tabIndex]),
    [
      ['Decrease Pct', -1],
      ['Increase Pct', -1],
    ],
  );
  assert.equal(key(made, 'ArrowUp'), true);
  key(made, 'ArrowDown');
  key(made, 'End');
  key(made, 'Home');
  buttons[1].click();
  assert.deepEqual(heard, [65, 60, 95, 50, 55]);
  assert.equal(made.target.textContent, '55 %');
});

test('(−) a stepper stops at its ends and leaves other keys alone', () => {
  const heard = [];
  const made = stepper({ label: 'N', value: 8, min: 1, max: 8, onChange: (v) => heard.push(v) });
  const [down, up] = made.el.querySelectorAll('button');
  assert.deepEqual([down.disabled, up.disabled], [false, true]);
  key(made, 'ArrowUp');
  key(made, 'End');
  made.set(1);
  assert.deepEqual([down.disabled, up.disabled], [true, false]);
  key(made, 'ArrowDown');
  key(made, 'Home');
  assert.equal(key(made, 'ArrowLeft'), false);
  assert.equal(key(made, 'ArrowUp', { metaKey: true }), false);
  assert.deepEqual(heard, []);
});

test('(+) a value off the steps is shown as it is and a step goes to the next one that way', () => {
  const made = stepper({ label: 'N', value: 47, min: 50, max: 95, step: 5 });
  assert.deepEqual(value(made), ['47', '47']);
  key(made, 'ArrowDown');
  assert.deepEqual(value(made), ['47', '47'], 'below the minimum there is no step down');
  key(made, 'ArrowUp');
  assert.deepEqual(value(made), ['50', '50']);
  made.set(62);
  key(made, 'ArrowUp');
  assert.equal(made.target.textContent, '65');
  made.set(62);
  key(made, 'ArrowDown');
  assert.equal(made.target.textContent, '60');
  made.set(99);
  key(made, 'ArrowUp');
  assert.equal(made.target.textContent, '99');
  key(made, 'ArrowDown');
  assert.equal(made.target.textContent, '95');
});

test('(+) a stepper says its value in the words it is given, drawn and read out', () => {
  const format = (v) => (v === 45 ? '45 % (saved)' : `${v} %`);
  const made = stepper({ label: 'P', value: 45, min: 50, max: 95, step: 5, format });
  assert.equal(made.target.textContent, '45 % (saved)');
  assert.equal(made.target.getAttribute('aria-valuetext'), '45 % (saved)');
  assert.equal(made.target.getAttribute('aria-valuenow'), '45');
  made.setOff('Off for now');
  assert.equal(made.target.textContent, '45 % (saved)');
  made.setOff(null);
  key(made, 'ArrowUp');
  assert.equal(made.target.getAttribute('aria-valuetext'), '50 %');
});

const ends = (made) => ['aria-valuemin', 'aria-valuemax'].map((name) => made.target.getAttribute(name));

test('(+) a value below or above the range is the bound that says so', () => {
  const made = stepper({ label: 'P', value: 45, min: 50, max: 95, step: 5 });
  assert.deepEqual(ends(made), ['45', '95']);
  made.set(99);
  assert.deepEqual(ends(made), ['50', '99']);
});

test('(−) back inside the range the bounds are the real ones, and they move nothing', () => {
  const made = stepper({ label: 'P', value: 45, min: 50, max: 95, step: 5 });
  key(made, 'ArrowDown');
  assert.equal(made.target.textContent, '45', 'the bound said is not a step');
  key(made, 'ArrowUp');
  assert.deepEqual(ends(made), ['50', '95']);
  key(made, 'Home');
  assert.equal(made.target.textContent, '50');
  made.set(99);
  made.set(null);
  assert.deepEqual(ends(made), ['50', '95']);
});

test('(−) a stepper value that is no number shows empty, and a step starts at an end', () => {
  for (const wrong of [undefined, null, '5', Number.NaN]) {
    const made = stepper({ label: 'N', value: wrong, min: 1, max: 8 });
    assert.equal(made.target.textContent, '', String(wrong));
    assert.deepEqual(value(made), [null, null]);
    key(made, 'ArrowUp');
    assert.equal(made.target.textContent, '1');
  }
});
