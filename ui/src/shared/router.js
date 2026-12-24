// The page's routes, kept in the address as a hash.
import { notify } from './store.js';

export const ROUTES = [
  'dashboard',
  'projects',
  'agents',
  'workflows',
  'activity',
  'reports',
  'notifications',
  'settings',
];
const HASH = /^#\/([a-z]+)(?:\/([a-z0-9-]{1,64}))?$/;

/** `{ page, id, known }` of the address `hash`; anything that is no route is the dashboard, not known. */
export function parseRoute(hash) {
  const match = typeof hash === 'string' ? HASH.exec(hash) : null;
  if (!match || !ROUTES.includes(match[1])) return { page: 'dashboard', id: null, known: false };
  return { page: match[1], id: match[2] ?? null, known: true };
}

export function routeHref(page, id = null) {
  return id === null ? `#/${page}` : `#/${page}/${id}`;
}

/** The route of `win`'s address. An address that is no route is replaced by the dashboard's. */
export function createRouter({ win }) {
  const subscribers = new Set();
  let current = null;
  let stopped = false;

  function show(route) {
    const prev = current;
    current = route;
    if (prev && (prev.page !== route.page || prev.id !== route.id)) notify(subscribers, route, prev);
  }

  function replace(href) {
    if (stopped) return;
    const route = parseRoute(href);
    const address = route.known ? href : routeHref('dashboard');
    try {
      // Unlike a new hash, this leaves no history entry behind for Back to return to.
      win.history.replaceState(null, '', address);
    } catch (error) {
      // WebKit limits how often an address may be replaced; the route holds without it.
      globalThis.reportError?.(error);
    }
    show(parseRoute(address));
  }

  function read() {
    const route = parseRoute(win.location.hash);
    if (route.known) show(route);
    else replace(win.location.hash);
  }

  read();
  win.addEventListener('hashchange', read);
  return {
    current: () => current,
    go(href) {
      if (stopped) return;
      const address = parseRoute(href).known ? href : routeHref('dashboard');
      // No hashchange follows an address that is already there.
      if (win.location.hash === address) show(parseRoute(address));
      else win.location.hash = address;
    },
    replace,
    subscribe(fn) {
      subscribers.add(fn);
      return () => subscribers.delete(fn);
    },
    stop() {
      stopped = true;
      subscribers.clear();
      win.removeEventListener('hashchange', read);
    },
  };
}
