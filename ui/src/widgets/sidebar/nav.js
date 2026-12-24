// The links to the pages. A link's name is the same in the full view and in the rail.
import { badge } from '../../entities/session/index.js';
import { h, icon, routeHref } from '../../shared/index.js';
import { nameTip, needs, onChange } from './parts.js';

// The pages are a layer above: ui/test keeps these titles and icons equal to theirs.
const LINKS = [
  ['dashboard', 'Dashboard', 'dashboard'],
  ['projects', 'Projects', 'folder'],
  ['agents', 'Agents', 'bot'],
  ['workflows', 'Workflows', 'workflow'],
  ['activity', 'Activity', 'activity'],
  ['reports', 'Reports', 'reports'],
  ['notifications', 'Notifications', 'bell'],
  ['settings', 'Settings', 'settings'],
];

/** The count of the Agents link. Its number is in the link's name, so it is not read by itself. */
function createBadge(link) {
  const el = h('span', { class: 'side-badge', 'aria-hidden': 'true' });
  return (words) => {
    el.textContent = words;
    if (words) link.append(el);
    else el.remove();
  };
}

/** `{ el, draw({ page, needsYou, rail }) }`. */
export function createNav() {
  const links = LINKS.map(([page, title, name]) =>
    h(
      'a',
      { class: 'side-link', href: routeHref(page), 'aria-label': title },
      icon(name, { size: 20 }),
      h('span', { class: 'side-label', text: title }),
    ),
  );
  const agents = links[LINKS.findIndex(([page]) => page === 'agents')];
  const drawBadge = createBadge(agents);
  const draw = onChange(({ page, needsYou, rail }) => {
    agents.setAttribute('aria-label', needsYou > 0 ? `Agents, ${needs(needsYou)}` : 'Agents');
    for (const [i, link] of links.entries()) {
      if (LINKS[i][0] === page) link.setAttribute('aria-current', 'page');
      else link.removeAttribute('aria-current');
      nameTip(link, link.getAttribute('aria-label'), rail);
    }
    drawBadge(badge(needsYou));
  });
  return { el: h('nav', { 'aria-label': 'Pages' }, links), draw };
}
