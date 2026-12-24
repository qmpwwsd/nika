// A status in a colour, an icon and words.
import { h } from '../dom.js';
import { icon as drawIcon } from '../icon.js';
import { needLabel } from './button.js';

const STATUSES = Object.freeze({
  attention: { icon: 'alert', label: 'Needs you' },
  waiting: { icon: 'clock', label: 'Waiting' },
  working: { icon: 'activity', label: 'Working' },
  ended: { icon: 'stop', label: 'Ended' },
  failed: { icon: 'x', label: 'Failed' },
});

/** The chip of `status`; `label` and `icon` default to the ones of the status. */
export function chip({ status, label, icon }) {
  if (!Object.hasOwn(STATUSES, status)) throw new TypeError(`status: ${status}`);
  const words = label ?? STATUSES[status].label;
  needLabel(words);
  return h(
    'span',
    { class: `chip chip-${status}` },
    drawIcon(icon ?? STATUSES[status].icon, { size: 14 }),
    h('span', { class: 'chip-label' }, words),
  );
}
