// The button, and how a control of the page is disabled.
import { h } from '../dom.js';
import { icon as drawIcon } from '../icon.js';

const KINDS = ['plain', 'primary', 'danger', 'danger-fill', 'quiet'];
const SIZES = ['md', 'sm'];
let reasons = 0;

/** A label every control needs: it is its name, shown or not. */
export function needLabel(label) {
  if (typeof label !== 'string' || label.trim() === '') throw new TypeError('label');
}

/**
 * Disables `el`. With `why` it stays in the tab order and says the reason in words beside itself, so the control must
 * check `isOff` itself; without one the browser takes it out. With a reason it returns what undoes it.
 */
export function disable(el, { label, why }) {
  el.setAttribute('aria-disabled', 'true');
  if (!why) {
    el.disabled = true;
    return null;
  }
  reasons += 1;
  const id = `nika-why-${reasons}`;
  const reason = h('span', { class: 'why', id }, why);
  const named = el.getAttribute('aria-label');
  el.append(reason);
  // The name stays the label: the reason is its description.
  el.setAttribute('aria-label', label);
  el.setAttribute('aria-describedby', id);
  return () => {
    reason.remove();
    el.removeAttribute('aria-disabled');
    el.removeAttribute('aria-describedby');
    if (named === null) el.removeAttribute('aria-label');
    else el.setAttribute('aria-label', named);
  };
}

export const isOff = (el) => el.getAttribute('aria-disabled') === 'true';

export function button({
  label,
  icon = null,
  kind = 'plain',
  size = 'md',
  onClick = null,
  disabled = false,
  why = null,
  iconOnly = false,
}) {
  needLabel(label);
  if (!KINDS.includes(kind)) throw new TypeError(`kind: ${kind}`);
  if (!SIZES.includes(size)) throw new TypeError(`size: ${size}`);
  if (iconOnly && !icon) throw new TypeError('an icon-only button needs an icon');
  const face = h(
    'span',
    { class: 'btn-face' },
    icon && drawIcon(icon),
    !iconOnly && h('span', { class: 'btn-label' }, label),
  );
  const classes = `btn btn-${kind} btn-${size}${iconOnly ? ' btn-icon' : ''}`;
  const el = h('button', { class: classes, type: 'button', 'aria-label': iconOnly ? label : null }, face);
  el.addEventListener('click', (event) => {
    if (!isOff(el)) onClick?.(event);
  });
  if (disabled) disable(el, { label, why });
  return el;
}
