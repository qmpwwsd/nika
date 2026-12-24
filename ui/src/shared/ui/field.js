// A one-line text field with its label, hint and error.
import { h, setChildren } from '../dom.js';
import { icon } from '../icon.js';
import { describe, needLabel, offable } from './button.js';

let fields = 0;

/** `{ el, target, set(value), setOff(why), setError(words), value() }`; `target` is the input. */
export function field({ label, hint = null, value = '', onInput = null, maxLength = null, error = null }) {
  needLabel(label);
  fields += 1;
  const id = `nika-field-${fields}`;
  const input = h('input', { class: 'field-input', id, type: 'text', maxlength: maxLength });
  input.value = value ?? '';
  const hintLine = hint ? h('span', { class: 'field-hint', id: `${id}-hint` }, hint) : null;
  const errorLine = h('span', { class: 'field-error', id: `${id}-error` });
  // A screen reader says what comes into a region that was there before.
  const live = h('div', { class: 'field-live', 'aria-live': 'polite', 'aria-atomic': 'true' });
  const el = h('div', { class: 'field' }, h('label', { class: 'field-label', for: id }, label), input, hintLine, live);
  if (hintLine) describe(input, `${id}-hint`, true);
  let said = null;

  /** An error is a border, an icon, words and a description; null takes all four away. */
  function setError(text) {
    // The same words are not written again, so they are not said again.
    if ((text || null) === said) return;
    said = text || null;
    if (text) {
      setChildren(errorLine, icon('alert'), h('span', null, text));
      live.append(errorLine);
      input.setAttribute('aria-invalid', 'true');
    } else {
      errorLine.remove();
      input.removeAttribute('aria-invalid');
    }
    describe(input, `${id}-error`, Boolean(text));
  }

  input.addEventListener('input', () => {
    if (input.getAttribute('aria-disabled') !== 'true') onInput?.(input.value);
  });
  setError(error);
  // A read-only input stays in the tab order, and its reason with it.
  const changed = (off) => (off ? input.setAttribute('readonly', '') : input.removeAttribute('readonly'));
  const setOff = offable(input, { label, host: el, changed });
  /** The same text is not written again, so the caret stays where it is. */
  const set = (next) => {
    const text = String(next ?? '');
    if (input.value !== text) input.value = text;
  };
  return { el, target: input, set, setOff, setError, value: () => input.value };
}
