// A menu of actions beside its button, with the arrow keys and first letters. A disabled item stays reachable, so that
// its reason is read.
import { h, setChildren } from '../dom.js';
import { icon } from '../icon.js';
import { createLayer } from './popover.js';

let reasons = 0;

function rowOf({ id, label, icon: name, danger, disabled, why }, pick) {
  let reason = null;
  if (disabled && why) {
    reasons += 1;
    reason = h('span', { class: 'why', id: `nika-menu-why-${reasons}`, text: why });
  }
  return h(
    'button',
    {
      type: 'button',
      role: 'menuitem',
      tabindex: -1,
      class: danger ? 'menu-item menu-danger' : 'menu-item',
      'aria-disabled': disabled ? 'true' : null,
      // The name stays the label: the reason is its description.
      'aria-label': reason ? label : null,
      'aria-describedby': reason?.getAttribute('id'),
      onclick: disabled ? null : () => pick(id),
    },
    name && icon(name),
    h('span', { class: 'menu-words' }, h('span', { class: 'menu-label', text: label }), reason),
  );
}

const nameOf = (row) => row.querySelector('.menu-label').textContent.toLocaleLowerCase();

/** The row that `key` goes to from the row at `at`, or null when it is no key of a menu. */
function rowFor(key, rows, at) {
  const step = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: rows.length - 1 }[key];
  if (step !== undefined) return rows[(step + rows.length) % rows.length];
  if (key.length !== 1 || key === ' ') return null;
  // From the next one on, around to this one.
  const after = [...rows.slice(at + 1), ...rows.slice(0, at + 1)];
  return after.find((row) => nameOf(row).startsWith(key.toLocaleLowerCase())) ?? null;
}

function onKey({ doc, event, el, close }) {
  // Tab leaves: the browser goes on from the button.
  if (event.key === 'Tab') return close();
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  const rows = [...el.querySelectorAll('.menu-item')];
  const at = rows.indexOf(doc.activeElement);
  const next = rows.length > 0 && rowFor(event.key, rows, at);
  if (!next) return;
  event.preventDefault();
  next.focus();
}

/**
 * A menu beside `button`; `items` are `{ id, label, icon?, danger?, disabled?, why? }`. A pick closes it and then
 * calls `onPick(id)`. Gives `{ open(), close({ focus }), isOpen(), destroy() }`.
 */
export function createMenu({ doc, win, button, items, label, onPick }) {
  return createLayer({
    doc,
    win,
    button,
    label,
    role: 'menu',
    cls: 'menu',
    fill(el, close) {
      const pick = (id) => {
        close();
        onPick(id);
      };
      setChildren(
        el,
        items.map((item) => rowOf(item, pick)),
      );
    },
    start(el) {
      const rows = [...el.querySelectorAll('.menu-item')];
      (rows.find((row) => row.getAttribute('aria-disabled') === null) ?? rows[0] ?? el).focus();
    },
    onKey: (event, el, close) => onKey({ doc, event, el, close }),
  });
}
