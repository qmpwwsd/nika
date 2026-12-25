// A choice of one in a row, and the one-tab-stop keys it shares with the tab list.
import { h } from '../dom.js';
import { icon } from '../icon.js';
import { needLabel, offable } from './button.js';

/**
 * Makes `items` one tab stop with arrows, Home and End, wrapping at the ends. `choose(i)` marks item `i` as chosen
 * (-1 for none) and `onChoose(i)` hears of a choice of the user. A disabled item does nothing.
 */
export function roving(items, { keys: [back, forward], attribute, chosen, onChoose }) {
  let current = -1;

  function choose(index) {
    current = index;
    for (const [i, item] of items.entries()) {
      item.setAttribute(attribute, String(i === index));
      // With nothing chosen the first item keeps the tab stop.
      item.setAttribute('tabindex', i === Math.max(index, 0) ? '0' : '-1');
    }
  }

  function pick(index) {
    if (items[index].getAttribute('aria-disabled') === 'true' || index === current) return;
    choose(index);
    onChoose(index);
  }

  function move(from, key) {
    const step = { [back]: from - 1, [forward]: from + 1, Home: 0, End: items.length - 1 };
    return Object.hasOwn(step, key) ? (step[key] + items.length) % items.length : null;
  }

  for (const [i, item] of items.entries()) {
    item.addEventListener('click', () => pick(i));
    item.addEventListener('keydown', (event) => {
      if (event.altKey || event.ctrlKey || event.metaKey) return;
      const to = move(i, event.key);
      if (to === null || item.getAttribute('aria-disabled') === 'true') return;
      event.preventDefault();
      items[to].focus();
      pick(to);
    });
  }
  choose(chosen);
  return choose;
}

/**
 * `{ el, target, set(value), setOff(why) }`; `set` shows a value without telling `onChange`, and a value that is no
 * option leaves none chosen.
 */
export function segmented({ label, options, value, onChange = null, disabled = false }) {
  needLabel(label);
  const items = options.map((option) => {
    needLabel(option.label);
    return h(
      'button',
      { class: 'segment', type: 'button', role: 'radio' },
      option.icon && icon(option.icon),
      h('span', { class: 'segment-label' }, option.label),
    );
  });
  const indexOf = (chosen) => options.findIndex((option) => option.value === chosen);
  const choose = roving(items, {
    keys: ['ArrowLeft', 'ArrowRight'],
    attribute: 'aria-checked',
    chosen: indexOf(value),
    onChoose: (i) => onChange?.(options[i].value),
  });
  const el = h('div', { class: 'segmented', role: 'radiogroup', 'aria-label': label }, items);

  /** Off without a reason, a choice leaves the tab order; with one it stays and the group says why. */
  function mark(off, hard) {
    for (const item of items) {
      item.disabled = off && hard;
      if (off) item.setAttribute('aria-disabled', 'true');
      else item.removeAttribute('aria-disabled');
    }
  }
  mark(disabled, true);
  const reason = offable(el, { label });
  const setOff = (why) => {
    reason(why);
    mark(Boolean(why), false);
  };
  return { el, target: el, set: (chosen) => choose(indexOf(chosen)), setOff };
}
