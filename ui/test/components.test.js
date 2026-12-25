// The button, switch, field and chip: what each is to a screen reader, and what components.css draws for the controls.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { button, chip, field, ICONS, toggle } from '../src/shared/index.js';
import { focus, installDom } from './fake-dom.js';
import { inBase, px, styleOf } from './sheet-rules.js';

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());

const byClass = (root, name) => root.all((n) => n.className.split(' ').includes(name));
/** The first icon inside the first element of class `name`, or null. */
const iconIn = (root, name) => byClass(root, name)[0]?.querySelector('.icon') ?? null;
const pathOf = (svg) => svg.children[0].getAttribute('d');

/** Mounts the node, so it can take focus. */
function mount(node) {
  document.body.replaceChildren(node);
  return node;
}

test('(+) a button is a button with its label, icon and click', () => {
  let clicks = 0;
  const el = button({ label: 'Start', icon: 'plus', onClick: () => clicks++ });
  assert.equal(el.tag, 'button');
  assert.equal(el.getAttribute('type'), 'button');
  assert.equal(el.accName, 'Start');
  assert.equal(el.querySelector('.icon').getAttribute('class'), 'icon icon-16');
  assert.equal(el.matches('.btn.btn-plain.btn-md'), true);
  el.click();
  assert.equal(clicks, 1);
  assert.equal(button({ label: 'x', kind: 'danger-fill', size: 'sm' }).matches('.btn-danger-fill.btn-sm'), true);
});

test('(+) an icon-only button is named by its label', () => {
  const el = button({ label: 'Close', icon: 'x', iconOnly: true });
  assert.equal(el.getAttribute('aria-label'), 'Close');
  assert.equal(el.matches('.btn-icon'), true);
  assert.equal(el.accName, '');
});

test('(−) a button without a label throws', () => {
  for (const label of [undefined, null, '', '   ']) {
    assert.throws(() => button({ label, icon: 'x', iconOnly: true }), /label/, String(label));
  }
  assert.throws(() => button({ label: 'x', iconOnly: true }), /icon/);
  assert.throws(() => button({ label: 'x', kind: 'loud' }), /kind/);
  assert.throws(() => button({ label: 'x', size: 'lg' }), /size/);
});

test('(−) a label with markup is text', () => {
  const el = button({ label: '<img onerror=x>' });
  assert.equal(el.accName, '<img onerror=x>');
  assert.equal(el.querySelector('img'), null);
});

test('(+) a disabled control says why in text', () => {
  let calls = 0;
  const made = [
    button({ label: 'Start', disabled: true, why: 'No project', onClick: () => calls++ }),
    toggle({ label: 'Auto', on: false, disabled: true, why: 'No project', onChange: () => calls++ }).el,
  ];
  for (const el of made) {
    mount(el);
    assert.equal(el.getAttribute('aria-disabled'), 'true');
    assert.equal(el.disabled, false, 'it stays focusable');
    el.focus();
    assert.equal(focus.el, el);
    const why = el.querySelector('.why');
    assert.equal(why.textContent, 'No project');
    assert.equal(el.getAttribute('aria-describedby'), why.getAttribute('id'));
    assert.equal(el.getAttribute('aria-label'), el.matches('.btn') ? 'Start' : 'Auto');
    // A browser turns Enter and Space on a button into a click, so the click is what must do nothing.
    el.click();
    for (const key of ['Enter', ' ']) el.fire('keydown', { key });
  }
  assert.equal(calls, 0);
  const ids = made.map((el) => el.getAttribute('aria-describedby'));
  assert.equal(new Set(ids).size, ids.length);
});

test('(+) a disabled control without a reason is disabled, and an enabled one has no why', () => {
  const off = button({ label: 'a', disabled: true });
  assert.equal(off.getAttribute('aria-disabled'), 'true');
  assert.equal(off.disabled, true);
  const on = button({ label: 'a', why: 'unused' });
  assert.equal(on.hasAttribute('aria-disabled'), false);
  assert.equal(on.querySelector('.why'), null);
});

const word = (el) => byClass(el, 'switch-word')[0].textContent;
const knob = (el) => iconIn(el, 'switch-knob');

test('(+) a switch says On or Off in words', () => {
  const seen = [];
  const { el } = toggle({ label: 'Auto', on: false, onChange: (on) => seen.push(on) });
  assert.equal(el.tag, 'button');
  assert.equal(el.getAttribute('role'), 'switch');
  assert.equal(el.getAttribute('aria-checked'), 'false');
  assert.equal(word(el), 'Off');
  assert.equal(el.getAttribute('aria-label'), 'Auto');
  el.click();
  assert.equal(el.getAttribute('aria-checked'), 'true');
  assert.equal(word(el), 'On');
  el.click();
  assert.deepEqual(seen, [true, false]);
  assert.equal(word(toggle({ label: 'Auto', on: true }).el), 'On');
});

test('(−) a disabled switch does not change', () => {
  let calls = 0;
  for (const why of [null, 'Locked']) {
    const { el } = toggle({ label: 'Auto', on: true, disabled: true, why, onChange: () => calls++ });
    el.dispatchEvent({ type: 'click', bubbles: true });
    assert.equal(el.getAttribute('aria-checked'), 'true');
    assert.equal(word(el), 'On');
  }
  assert.equal(calls, 0);
});

test('(+) the switch knob shows check when on and x when off', () => {
  const { el } = toggle({ label: 'Auto', on: false });
  assert.equal(pathOf(knob(el)), ICONS.x);
  assert.equal(knob(el).getAttribute('class'), 'icon icon-14');
  el.click();
  assert.equal(pathOf(knob(el)), ICONS.check);
  assert.equal(byClass(el, 'switch-knob')[0].children.length, 1);
});

const errorParts = (made) => ({
  icon: iconIn(made.el, 'field-error'),
  words: byClass(made.el, 'field-error')[0] ?? null,
  input: made.el.querySelector('input'),
});

test('(+) a field has a label, a hint, a value and a length limit', () => {
  const seen = [];
  const made = field({ label: 'Name', hint: 'Short', value: 'nika', maxLength: 8, onInput: (v) => seen.push(v) });
  const input = made.el.querySelector('input');
  assert.equal(made.el.querySelector('label').getAttribute('for'), input.getAttribute('id'));
  assert.equal(made.el.querySelector('label').textContent, 'Name');
  assert.equal(input.getAttribute('maxlength'), '8');
  const hint = made.el.querySelector('.field-hint');
  assert.equal(hint.textContent, 'Short');
  assert.equal(input.getAttribute('aria-describedby'), hint.getAttribute('id'));
  assert.equal(made.value(), 'nika');
  input.value = 'next';
  input.fire('input');
  assert.deepEqual(seen, ['next']);
  assert.equal(made.value(), 'next');
  const other = field({ label: 'Name' }).el.querySelector('input');
  assert.notEqual(other.getAttribute('id'), input.getAttribute('id'));
});

test('(+) an error has an icon, words, aria-invalid and a description', () => {
  const made = field({ label: 'Name', hint: 'Short' });
  made.setError('Already used');
  const { icon: mark, words, input } = errorParts(made);
  assert.ok(mark);
  assert.equal(words.textContent, 'Already used');
  assert.equal(input.getAttribute('aria-invalid'), 'true');
  const ids = input.getAttribute('aria-describedby').split(' ');
  assert.deepEqual(ids, [made.el.querySelector('.field-hint').getAttribute('id'), words.getAttribute('id')]);
  made.setError('Still used');
  assert.equal(byClass(made.el, 'field-error').length, 1);
  assert.equal(byClass(made.el, 'field-error')[0].textContent, 'Still used');
  assert.equal(styleOf('.field-input[aria-invalid="true"]')['border-color'], 'var(--status-failed)');
  assert.equal(field({ label: 'x', error: 'Bad' }).el.querySelector('input').getAttribute('aria-invalid'), 'true');
});

test('(+) clearing the error removes all four', () => {
  const made = field({ label: 'Name' });
  made.setError('Bad');
  made.setError(null);
  const { icon: mark, words, input } = errorParts(made);
  assert.equal(mark, null);
  assert.equal(words, null);
  assert.equal(input.hasAttribute('aria-invalid'), false);
  assert.equal(input.hasAttribute('aria-describedby'), false);
});

const liveOf = (made) => made.el.querySelector('[aria-live="polite"]');

test('(+) an error is said by a polite region that was there before its words', () => {
  const made = field({ label: 'Name' });
  const live = liveOf(made);
  assert.ok(live);
  assert.equal(live.textContent, '');
  made.setError('Already used');
  assert.equal(liveOf(made), live);
  assert.equal(live.textContent, 'Already used');
  assert.equal(styleOf('.field-live:empty').position, 'absolute');
});

test('(−) the same words are not written again, so they are not said again', () => {
  const made = field({ label: 'Name' });
  made.setError('Bad');
  const words = liveOf(made).querySelector('span');
  made.setError('Bad');
  assert.equal(liveOf(made).querySelector('span'), words);
  made.setError('Worse');
  assert.equal(liveOf(made).textContent, 'Worse');
});

const STATUSES = [
  ['attention', 'alert', 'Needs you'],
  ['waiting', 'clock', 'Waiting'],
  ['working', 'activity', 'Working'],
  ['ended', 'stop', 'Ended'],
  ['failed', 'x', 'Failed'],
];

test('(+) each status chip has its colour, icon and label', () => {
  for (const [status, mark, label] of STATUSES) {
    const el = chip({ status });
    assert.equal(el.matches(`.chip.chip-${status}`), true);
    assert.equal(pathOf(el.querySelector('.icon')), ICONS[mark], status);
    assert.equal(el.accName, label);
    assert.deepEqual(styleOf(`.chip-${status}`), {
      color: `var(--status-${status})`,
      background: `var(--status-${status}-bg)`,
    });
  }
  const own = chip({ status: 'working', label: 'Running', icon: 'zap' });
  assert.equal(own.accName, 'Running');
  assert.equal(pathOf(own.querySelector('.icon')), ICONS.zap);
});

test('(−) a chip of an unknown status throws', () => {
  for (const status of ['idle', 'constructor', undefined]) assert.throws(() => chip({ status }), /status/);
});

test('(+) controls are at least 24 px high in the sheet', () => {
  for (const selector of ['.btn', '.btn-face', '.btn-sm .btn-face', '.switch', '.segment', '.tab', '.field-input']) {
    assert.ok(px(styleOf(selector)['min-height']) >= 24, selector);
  }
  const square = styleOf('.btn-icon .btn-face');
  assert.deepEqual([px(square['min-width']), px(square['min-height'])], [32, 32]);
});

const KINDS = ['plain', 'primary', 'danger', 'danger-fill', 'quiet'];
const ON = ':not([aria-disabled="true"])';

test('(+) the base fills, the error, the reason and the backdrop are pinned', () => {
  const pinned = [
    ['.btn-primary > .btn-face', { background: 'var(--accent-fill)', color: 'var(--on-accent)' }],
    ['.btn-danger > .btn-face', { 'border-color': 'var(--status-failed)', color: 'var(--status-failed)' }],
    ['.btn-plain > .btn-face', { 'border-color': 'var(--border)', background: 'var(--surface-raised)' }],
    ['.field-error', { color: 'var(--status-failed)' }],
    ['.why', { color: 'var(--text-muted)' }],
    ['.dialog::backdrop', { background: 'var(--scrim)' }],
  ];
  for (const [selector, expected] of pinned) {
    const found = styleOf(selector);
    for (const [property, value] of Object.entries(expected)) assert.equal(found[property], value, selector);
  }
});

test('(+) every button kind has hover, active, focus and disabled rules', () => {
  for (const kind of KINDS) {
    for (const state of [':hover', ':active']) {
      const found = styleOf(`.btn-${kind}${ON}${state} > .btn-face`);
      assert.ok(Object.keys(found).length > 0, `${kind} ${state}`);
    }
  }
  // Focus is the ring of base.css, which css.test.js keeps from being taken away; disabled is one rule for every kind.
  assert.ok(inBase(':focus-visible'));
  assert.equal(styleOf('.btn[aria-disabled="true"] > .btn-face').opacity, '0.45');
  assert.equal(styleOf('.switch[aria-disabled="true"] > .switch-face').opacity, '0.45');
  assert.equal(styleOf('.segment[aria-disabled="true"]').opacity, '0.45');
  assert.equal(styleOf('.btn-danger-fill > .btn-face').background, 'var(--danger-fill)');
  assert.equal(styleOf('.btn-danger-fill > .btn-face').color, 'var(--on-danger)');
  assert.equal(styleOf(`.btn-danger-fill${ON}:hover > .btn-face`).background, 'var(--danger-fill-hover)');
});

test('(+) the switch is drawn as the plan says', () => {
  const track = styleOf('.switch-track');
  assert.deepEqual([px(track.width), px(track.height)], [40, 22]);
  assert.equal(track.background, 'var(--surface-input)');
  assert.equal(track.border, '1px solid var(--border-control)');
  const off = styleOf('.switch-knob');
  assert.deepEqual([px(off.width), px(off.height)], [18, 18]);
  assert.equal(off.background, 'var(--border-control)');
  assert.equal(off.color, 'var(--surface-input)');
  assert.equal(styleOf('.switch[aria-checked="true"] .switch-track').background, 'var(--accent-fill)');
  const on = styleOf('.switch[aria-checked="true"] .switch-knob');
  assert.equal(on.background, 'var(--on-accent)');
  assert.equal(on.color, 'var(--accent-fill)');
});

test('(+) icons are drawn with a line, not filled', () => {
  const found = styleOf('.icon');
  assert.equal(found.fill, 'none');
  assert.equal(found.stroke, 'currentColor');
  assert.equal(found['stroke-width'], '1.9');
  assert.equal(found['stroke-linecap'], 'round');
  for (const size of [14, 16, 20, 24]) assert.equal(px(styleOf(`.icon-${size}`).width), size);
});
