// The part of `window` the router and the boot use: the address, replaceState and event listeners. As in a browser,
// setting the hash tells the `hashchange` listeners; here at once. replaceState tells nobody.

/** A window whose address is `hash`; `replaced` records each replaceState, `open` is the user following a link. */
export function fakeWindow(hash = '') {
  const listeners = new Map();
  let current = hash;
  const set = (next) => {
    if (next === current) return;
    current = next;
    for (const fn of listeners.get('hashchange') ?? []) fn();
  };
  const queries = new Map();
  const query = (media) => {
    if (!queries.has(media)) {
      queries.set(media, {
        media,
        matches: false,
        addEventListener: (type, fn) => win.addEventListener(type, fn),
        removeEventListener: (type, fn) => win.removeEventListener(type, fn),
      });
    }
    return queries.get(media);
  };
  const timers = new Map();
  let now = 0;
  let made = 0;
  const watchers = new Set();
  const win = {
    innerWidth: 1024,
    innerHeight: 768,
    setTimeout(fn, ms = 0) {
      made += 1;
      timers.set(made, { fn, at: now + ms });
      return made;
    },
    clearTimeout(id) {
      timers.delete(id);
    },
    /** Lets `ms` pass and runs the timers that are due. */
    advance(ms) {
      now += ms;
      for (const [id, timer] of [...timers]) {
        if (timer.at <= now && timers.delete(id)) timer.fn();
      }
    },
    timers: () => timers.size,
    MutationObserver: class {
      constructor(fn) {
        this.fn = fn;
      }

      observe() {
        watchers.add(this);
      }

      disconnect() {
        watchers.delete(this);
      }
    },
    /** Tells the observers that the page changed. */
    mutate() {
      for (const one of [...watchers]) one.fn([]);
    },
    watching: () => watchers.size,
    emit(type) {
      for (const fn of listeners.get(type) ?? []) fn({ type });
    },
    matchMedia: query,
    /** The window starts or stops matching `media`. */
    media(media, matches) {
      query(media).matches = matches;
      for (const fn of listeners.get('change') ?? []) fn({ matches, media });
    },
    replaced: [],
    pushed: [],
    scrolled: [],
    location: {
      get hash() {
        return current;
      },
      set hash(next) {
        set(next);
      },
    },
    history: {
      replaceState(_state, _title, url) {
        win.replaced.push(url);
        current = url;
      },
      // Like replaceState, it tells nobody.
      pushState(_state, _title, url) {
        win.pushed.push(url);
        current = url;
      },
    },
    addEventListener(type, fn) {
      listeners.set(type, [...(listeners.get(type) ?? []), fn]);
    },
    removeEventListener(type, fn) {
      listeners.set(
        type,
        (listeners.get(type) ?? []).filter((one) => one !== fn),
      );
    },
    scrollTo(x, y) {
      win.scrolled.push([x, y]);
    },
    open: set,
    count: (type) => (listeners.get(type) ?? []).length,
  };
  return win;
}
