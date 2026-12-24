// The fixed parts of the page around the current route: skip link, top bar, sidebar, main and the live region.
import { h, ROUTES, routeHref, setChildren } from '../shared/index.js';

const TITLES = {
  dashboard: 'Dashboard',
  projects: 'Projects',
  agents: 'Agents',
  workflows: 'Workflows',
  activity: 'Activity',
  reports: 'Reports',
  notifications: 'Notifications',
  settings: 'Settings',
};

/** Draws the frame into `#app` and follows the router. `fake` adds a ribbon that says the data is made up. */
export function createFrame({ doc, win, router, fake = null }) {
  const main = h('main', { id: 'main', tabindex: '-1' });
  // A button, not a link: the address is the page's route.
  const skip = h('button', { type: 'button', class: 'skip', text: 'Skip to content', onclick: () => main.focus() });
  // Plain links until the sidebar widget takes this place.
  const links = ROUTES.map((page) => h('a', { href: routeHref(page), text: TITLES[page] }));
  const say = h('div', { id: 'say', class: 'visually-hidden', role: 'status', 'aria-live': 'polite' });
  const ribbon = fake && h('div', { class: 'ribbon' }, h('span', { text: fake.label }), fake.controls);
  const suffix = fake ? ` (${fake.label.toLowerCase()})` : '';

  /** Puts `route` into main and the title, and returns its heading. */
  function show(route) {
    const title = TITLES[route.page];
    const heading = h('h1', { tabindex: '-1', text: title });
    setChildren(main, heading);
    for (const [i, link] of links.entries()) {
      if (ROUTES[i] === route.page) link.setAttribute('aria-current', 'page');
      else link.removeAttribute('aria-current');
    }
    doc.title = `${title} · nika${suffix}`;
    return heading;
  }

  const app = doc.getElementById('app');
  setChildren(app, skip, h('header', null), h('nav', { 'aria-label': 'Pages' }, links), main, say, ribbon);
  show(router.current());
  router.subscribe((route) => {
    show(route).focus();
    main.scrollTop = 0;
    win.scrollTo(0, 0);
  });
}
