// A number that moves in steps between two ends: one tab stop with the keys, and two buttons for the pointer.
import { h } from '../dom.js';
import { isOff, needLabel, offable } from './button.js';

/** A pointer button beside the number; the keys do not stop on it. */
function stepButton(name, sign, onClick) {
  const el = h(
    'button',
    { class: 'step', type: 'button', tabindex: '-1', 'aria-label': name },
    h('span', { 'aria-hidden': 'true' }, sign),
  );
  el.addEventListener('click', onClick);
  return el;
}

/** Writes `value`, in the words `format` gives it, into the spin button. */
function showNumber(spin, value, format) {
  const text = Number.isFinite(value) ? format(value) : '';
  spin.textContent = text;
  if (text) {
    spin.setAttribute('aria-valuenow', String(value));
    spin.setAttribute('aria-valuetext', text);
  } else {
    spin.removeAttribute('aria-valuenow');
    spin.removeAttribute('aria-valuetext');
  }
}

/** The step after `value` in `direction`, or null when there is none that way. */
function nextStep(value, direction, { min, max, step }) {
  if (!Number.isFinite(value)) return direction > 0 ? min : max;
  const at = (value - min) / step;
  const count = direction > 0 ? Math.floor(at) + 1 : Math.ceil(at) - 1;
  const found = Math.min(max, Math.max(min, min + count * step));
  return (found - value) * direction > 0 ? found : null;
}

/**
 * `{ el, target, set(value), setOff(why) }`. `unit` follows the number as it is written, or `format(value)` gives the
 * words. A value off the steps is shown as it is, and a step goes to the next step in its direction; a value that is no
 * number shows empty.
 */
export function stepper({
  label,
  value,
  min,
  max,
  step = 1,
  unit = '',
  format = (number) => `${number}${unit}`,
  onChange = null,
  disabled = false,
  why = null,
}) {
  needLabel(label);
  let current = value;
  const spin = h('div', {
    class: 'spin',
    role: 'spinbutton',
    tabindex: '0',
    'aria-label': label,
  });
  const next = (direction) => nextStep(current, direction, { min, max, step });
  const down = stepButton(`Decrease ${label}`, '−', () => move(next(-1)));
  const up = stepButton(`Increase ${label}`, '+', () => move(next(1)));
  const el = h('div', { class: 'stepper' }, down, spin, up);

  function show() {
    showNumber(spin, current, format);
    // The value said is never outside the range said: a saved value beyond an end is that end while it is there.
    const known = Number.isFinite(current);
    spin.setAttribute('aria-valuemin', String(known ? Math.min(min, current) : min));
    spin.setAttribute('aria-valuemax', String(known ? Math.max(max, current) : max));
    const off = isOff(spin);
    down.disabled = off || (Number.isFinite(current) && current <= min);
    up.disabled = off || (Number.isFinite(current) && current >= max);
  }

  function move(to) {
    if (isOff(spin) || to === null || to === current) return;
    current = to;
    show();
    onChange?.(current);
  }

  const keys = { ArrowUp: () => next(1), ArrowDown: () => next(-1), Home: () => min, End: () => max };
  spin.addEventListener('keydown', (event) => {
    if (event.altKey || event.ctrlKey || event.metaKey || !Object.hasOwn(keys, event.key)) return;
    event.preventDefault();
    move(keys[event.key]());
  });
  const setOff = offable(spin, { label, disabled, why, host: el, changed: show });
  const set = (to) => {
    current = to;
    show();
  };
  return { el, target: spin, set, setOff };
}
