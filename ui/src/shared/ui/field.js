// A one-line text field with its label, hint and error.
import { h, setChildren } from '../dom.js';
import { icon } from '../icon.js';
import { needLabel } from './button.js';

let fields = 0;

export function field({ label, hint = null, value = '', onInput = null, maxLength = null, error = null }) {
  needLabel(label);
  fields += 1;
  const id = `nika-field-${fields}`;
  const input = h('input', { class: 'field-input', id, type: 'text', maxlength: maxLength });
  input.value = value ?? '';
  const hintLine = hint ? h('span', { class: 'field-hint', id: `${id}-hint` }, hint) : null;
  const errorLine = h('span', { class: 'field-error', id: `${id}-error` });
  const el = h('div', { class: 'field' }, h('label', { class: 'field-label', for: id }, label), input, hintLine);

  /** An error is a border, an icon, words and a description; null takes all four away. */
  function setError(text) {
    const described = [hintLine && `${id}-hint`];
    if (text) {
      setChildren(errorLine, icon('alert'), h('span', null, text));
      el.append(errorLine);
      input.setAttribute('aria-invalid', 'true');
      described.push(`${id}-error`);
    } else {
      errorLine.remove();
      input.removeAttribute('aria-invalid');
    }
    const ids = described.filter(Boolean).join(' ');
    if (ids) input.setAttribute('aria-describedby', ids);
    else input.removeAttribute('aria-describedby');
  }

  input.addEventListener('input', () => onInput?.(input.value));
  setError(error);
  return { el, setError, value: () => input.value };
}
