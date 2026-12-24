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

/** Adds `id` to the description of `el`, or takes it away, and keeps the other ids. */
export function describe(el, id, on) {
  const ids = (el.getAttribute('aria-describedby') ?? '').split(' ').filter((one) => one && one !== id);
  if (on) ids.push(id);
  if (ids.length > 0) el.setAttribute('aria-describedby', ids.join(' '));
  else el.removeAttribute('aria-describedby');
}

/**
 * Disables `el`. With `why` it stays in the tab order and says the reason in words inside `host`, so the control must
 * check `isOff` itself; without one the browser takes it out. It returns what undoes it.
 */
export function disable(el, { label, why, host = el }) {
  el.setAttribute('aria-disabled', 'true');
  if (!why) {
    el.disabled = true;
    return () => {
      el.disabled = false;
      el.removeAttribute('aria-disabled');
    };
  }
  reasons += 1;
  const id = `nika-why-${reasons}`;
  const reason = h('span', { class: 'why', id }, why);
  const named = el.getAttribute('aria-label');
  host.append(reason);
  // The name stays the label: the reason is its description.
  el.setAttribute('aria-label', label);
  describe(el, id, true);
  return () => {
    reason.remove();
    el.removeAttribute('aria-disabled');
    describe(el, id, false);
    if (named === null) el.removeAttribute('aria-label');
    else el.setAttribute('aria-label', named);
  };
}

/**
 * The `setOff(why)` of a control: words disable it and null enables it. `disabled` and `why` are how it starts, and
 * `changed(off)` is told what it is now.
 */
export function offable(el, { label, disabled = false, why = null, host = el, changed = null }) {
  let undo = disabled ? disable(el, { label, why, host }) : null;
  changed?.(disabled);
  return (words) => {
    undo?.();
    undo = words ? disable(el, { label, why: words, host }) : null;
    changed?.(Boolean(words));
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
