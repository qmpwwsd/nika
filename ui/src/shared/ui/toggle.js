// An on/off switch: its state is a knob with an icon and the word On or Off.
import { h, setChildren } from '../dom.js';
import { icon } from '../icon.js';
import { disable, isOff, needLabel } from './button.js';

export function toggle({ label, on, onChange = null, disabled = false, why = null }) {
  needLabel(label);
  let checked = on === true;
  const knob = h('span', { class: 'switch-knob' });
  const word = h('span', { class: 'switch-word' });
  const face = h(
    'span',
    { class: 'switch-face' },
    h('span', { class: 'switch-label' }, label),
    h('span', { class: 'switch-track' }, knob),
    word,
  );
  // The label alone names it: On or Off is its state, which aria-checked says.
  const el = h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-label': label }, face);

  function show() {
    el.setAttribute('aria-checked', String(checked));
    setChildren(knob, icon(checked ? 'check' : 'x', { size: 14 }));
    word.textContent = checked ? 'On' : 'Off';
  }

  el.addEventListener('click', () => {
    if (isOff(el)) return;
    checked = !checked;
    show();
    onChange?.(checked);
  });
  show();
  if (disabled) disable(el, { label, why });
  return el;
}
