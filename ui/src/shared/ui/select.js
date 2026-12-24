// A native select: its options may come in groups, and it gives back a value with the type it was given.
import { h, safeText } from '../dom.js';
import { isOff, needLabel, offable } from './button.js';

/** The `<option>`s of `options`, groups in the order in which they first appear. */
function children(options) {
  const nodes = [];
  const groups = new Map();
  for (const { value, label, group } of options) {
    const option = h('option', { value: String(value) }, safeText(label));
    if (group === undefined) {
      nodes.push(option);
      continue;
    }
    if (!groups.has(group)) {
      const el = h('optgroup');
      el.setAttribute('label', safeText(group));
      groups.set(group, el);
      nodes.push(el);
    }
    groups.get(group).append(option);
  }
  return nodes;
}

/**
 * `{ el, target, set(value), setOff(why) }` over `options` of `{ value, label, group? }`; a value may be a number or a
 * string. `set` shows a value without telling `onChange`, and a value that is no option leaves none chosen.
 */
export function select({ label, options, value, onChange = null, disabled = false, why = null }) {
  needLabel(label);
  const input = h('select', { class: 'select', 'aria-label': label }, children(options));
  const el = h('div', { class: 'select-wrap' }, input);
  let current = value;

  function show() {
    const found = options.some((option) => Object.is(option.value, current));
    input.value = found ? String(current) : '';
  }

  input.addEventListener('change', () => {
    // A select cannot be read-only: what a disabled one shows is put back.
    if (isOff(input)) {
      show();
      return;
    }
    const found = options.find((option) => String(option.value) === input.value);
    if (!found) return;
    current = found.value;
    onChange?.(current);
  });
  show();
  const setOff = offable(input, { label, disabled, why, host: el });
  const set = (next) => {
    current = next;
    show();
  };
  return { el, target: input, set, setOff };
}
