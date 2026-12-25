// The projects of the sidebar, in the order of the snapshot.
import { statusWord } from '../../entities/session/index.js';
import { h, icon, routeHref, safeText, setChildren } from '../../shared/index.js';
import { needs, onChange } from './parts.js';

/** The statuses that differ in shape from the dot too: the icon of their chip. */
const MARK_ICONS = { attention: 'alert', failed: 'x' };

/** The first letter or digit of `name`, as one code point in upper case. */
function initialOf(name) {
  const first = name.match(/[\p{L}\p{N}]/u)?.[0];
  return first ? [...first.toUpperCase()][0] : '?';
}

/** One project: `{ key, name, status, live, needsYou, current }`. */
function row({ key, name: given, status, live, needsYou, current }, rail) {
  // The whole name: the sheet cuts it, and the title (in the rail, the tooltip) shows all of it, with the state.
  const name = safeText(given, Number.POSITIVE_INFINITY);
  const label = [name, statusWord(status), needsYou > 0 && needs(needsYou), `${live} live`].filter(Boolean).join(', ');
  const mark = Object.hasOwn(MARK_ICONS, status) && icon(MARK_ICONS[status], { size: 14 });
  const link = h(
    'a',
    {
      class: 'side-project',
      href: routeHref('projects', key),
      // Never both, or two boxes would show.
      title: rail ? null : label,
      'data-tip': rail ? label : null,
      'data-tip-side': rail ? 'right' : null,
      'aria-label': label,
      'aria-current': current ? 'true' : null,
    },
    h('span', { class: 'side-initial' }, initialOf(name)),
    h('span', { class: 'side-label', text: name }),
    h('span', { class: `side-mark side-mark-${status}` }, mark),
    h('span', { class: 'side-live', text: String(live) }),
  );
  return h('li', null, link);
}

function listOf(rows, rail) {
  if (rows === null) {
    const skeleton = [1, 2, 3].map(() => h('li', { class: 'side-skeleton', 'aria-hidden': 'true' }));
    return h('ul', { class: 'side-projects', 'aria-busy': 'true' }, skeleton);
  }
  if (rows === 'unreadable') return h('p', { class: 'side-none', text: 'The projects could not be read.' });
  if (rows.length === 0) return h('p', { class: 'side-none', text: 'No projects yet.' });
  return h(
    'ul',
    { class: 'side-projects' },
    rows.map((one) => row(one, rail)),
  );
}

/**
 * `{ title, body, draw({ rows, rail }) }`; `rows` is null while there is no snapshot, 'unreadable' when it could not
 * be read.
 */
export function createProjects() {
  const title = h('h2', { class: 'side-title', tabindex: '-1', text: 'Projects' });
  const body = h('div', null);
  const draw = onChange(({ rows, rail }) => {
    const held = document.activeElement;
    const href = held && body.contains(held) ? held.getAttribute('href') : null;
    setChildren(body, listOf(rows, rail));
    if (href === null) return;
    const same = [...body.querySelectorAll('a')].find((link) => link.getAttribute('href') === href);
    (same ?? title).focus();
  });
  return { title, body, draw };
}
