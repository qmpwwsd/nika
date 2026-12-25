// A list of tabs: a move selects, because every panel is ready at once.
import { h } from '../dom.js';
import { icon as drawIcon } from '../icon.js';
import { needLabel } from './button.js';
import { roving } from './segmented.js';

const present = (value) => value !== null && value !== undefined;

function tabOf({ label, count, icon = null }) {
  needLabel(label);
  return h(
    'button',
    { class: 'tab', type: 'button', role: 'tab' },
    icon && drawIcon(icon),
    h('span', { class: 'tab-label' }, label),
    // The space keeps label and count apart in the tab's name.
    present(count) && [' ', h('span', { class: 'tab-count' }, count)],
  );
}

export function tablist({ label, tabs, current, onSelect = null, vertical = false }) {
  needLabel(label);
  const items = tabs.map(tabOf);
  const marks = new Map();
  const indexOf = (id) => tabs.findIndex((tab) => tab.id === id);
  const choose = roving(items, {
    keys: vertical ? ['ArrowUp', 'ArrowDown'] : ['ArrowLeft', 'ArrowRight'],
    attribute: 'aria-selected',
    chosen: indexOf(current),
    onChoose: (i) => onSelect?.(tabs[i].id),
  });

  /** Shows `text` on the tab `id`, or takes its mark away. */
  function setMark(id, text) {
    const item = items[indexOf(id)];
    if (!item) throw new TypeError(`tab: ${id}`);
    for (const node of marks.get(id) ?? []) node.remove();
    marks.delete(id);
    if (!present(text)) return;
    // The space keeps the mark apart in the tab's name, as with the count.
    const mark = [document.createTextNode(' '), h('span', { class: 'tab-mark' }, text)];
    marks.set(id, mark);
    item.append(...mark);
  }

  for (const tab of tabs) if (present(tab.mark)) setMark(tab.id, tab.mark);
  const el = h(
    'div',
    {
      class: vertical ? 'tablist tablist-vertical' : 'tablist',
      role: 'tablist',
      'aria-label': label,
      'aria-orientation': vertical ? 'vertical' : 'horizontal',
    },
    items,
  );
  /** Selects without telling `onSelect`: the caller knows already. */
  return { el, select: (id) => choose(indexOf(id)), setMark };
}
