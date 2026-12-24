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

const moves = (prev, next) => prev !== null && (prev.page !== next.page || prev.id !== next.id);
const addressOf = (href) => (parseRoute(href).known ? href : routeHref('dashboard'));

/** The one guard of a router: `set(fn) → stop`, and whether it lets the route `prev` become `next`. */
function createGuard() {
  let held = null;
  let asking = false;
  return {
    /** Whether the guard is being asked now; no route may change then. */
    asking: () => asking,
    set(fn) {
      const mine = { fn };
      held = mine;
      return () => {
        if (held === mine) held = null;
      };
    },
    /** A guard that throws lets the route change: nobody may be locked in. */
    allows(next, prev) {
      if (!held || !moves(prev, next)) return true;
      asking = true;
      try {
        return held.fn(next, prev) !== false;
      } catch (error) {
        globalThis.reportError?.(error);
        return true;
      } finally {
        asking = false;
      }
    },
    drop() {
      held = null;
    },
  };
}

/** Writes `address` over, or after, the one that is there; the route holds when the window refuses. */
function write(win, method, address) {
  try {
    win.history[method](null, '', address);
  } catch (error) {
    // WebKit limits how often an address may be replaced; the route holds without it.
    globalThis.reportError?.(error);
  }
}

/** The route in force, and who is told when it changes. */
function createCurrent() {
  const subscribers = new Set();
  let route = null;
  return {
    get: () => route,
    show(next) {
      const prev = route;
      route = next;
      if (moves(prev, next)) notify(subscribers, next, prev);
    },
    subscribe(fn) {
      subscribers.add(fn);
      return () => subscribers.delete(fn);
    },
    clear: () => subscribers.clear(),
  };
}

/** The route of `win`'s address. An address that is no route is replaced by the dashboard's. */
export function createRouter({ win }) {
  const current = createCurrent();
  const guard = createGuard();
  let stopped = false;
  // The address `go` has asked about already, for the `hashchange` that follows it.
  let passed = null;

  const allowed = (address) => guard.allows(parseRoute(address), current.get());
  const show = (address) => current.show(parseRoute(address));

  /** Unlike a new hash, this leaves no history entry behind for Back to return to. */
  function overwrite(address) {
    write(win, 'replaceState', address);
    show(address);
  }

  function replace(href) {
    if (stopped || guard.asking()) return;
    const address = addressOf(href);
    if (allowed(address)) overwrite(address);
  }

  /** The address has changed already: by a link, Back or typing. */
  function read() {
    const hash = win.location.hash;
    const asked = hash === passed;
    passed = null;
    const address = addressOf(hash);
    if (!asked && !allowed(address)) write(win, 'pushState', routeHref(current.get().page, current.get().id));
    else if (parseRoute(hash).known) show(address);
    else overwrite(address);
  }
  read();
  win.addEventListener('hashchange', read);
  return {
    current: current.get,
    go(href) {
      if (stopped || guard.asking()) return;
      const address = addressOf(href);
      // Asked before the address changes, so that a refusal leaves no history entry.
      if (!allowed(address)) return;
      // No hashchange follows an address that is already there.
      if (win.location.hash === address) show(address);
      else {
        passed = address;
        win.location.hash = address;
      }
    },
    replace,
    /** Asks `fn(next, prev)` before the route changes; false keeps it. One guard at a time. */
    guard: guard.set,
    subscribe: current.subscribe,
    stop() {
      stopped = true;
      guard.drop();
      current.clear();
      win.removeEventListener('hashchange', read);
    },
  };
}
