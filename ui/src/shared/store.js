// The state of the page and who is told when it changes.

/** Calls each of `subscribers`; one that throws is reported and does not stop the others. */
export function notify(subscribers, ...args) {
  for (const fn of [...subscribers]) {
    try {
      fn(...args);
    } catch (error) {
      globalThis.reportError?.(error);
    }
  }
}

/** A store of flat state: `set` patches it, and subscribers hear of a value that changed by `Object.is`. */
export function createStore(initial) {
  let state = { ...initial };
  const subscribers = new Set();
  return {
    get: () => state,
    set(patch) {
      if (Object.keys(patch).every((key) => Object.is(state[key], patch[key]))) return;
      const prev = state;
      state = { ...prev, ...patch };
      notify(subscribers, state, prev);
    },
    subscribe(fn) {
      subscribers.add(fn);
      return () => subscribers.delete(fn);
    },
  };
}
