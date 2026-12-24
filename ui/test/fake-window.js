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
  const win = {
    matchMedia: query,
    /** The window starts or stops matching `media`. */
    media(media, matches) {
      query(media).matches = matches;
      for (const fn of listeners.get('change') ?? []) fn({ matches, media });
    },
    replaced: [],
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
