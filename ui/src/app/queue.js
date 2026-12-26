// One call at a time, in the order they were asked for: the host may answer two calls in any order.

/** `run(task)` makes the call at once when none is out; `reset()` lets the next one go without the ones before it. */
export function createQueue() {
  let last = null;
  return {
    run(task) {
      const done = last ? last.then(task) : task();
      const settled = done.then(
        () => {},
        () => {},
      );
      last = settled;
      settled.then(() => {
        if (last === settled) last = null;
      });
      return done;
    },
    reset() {
      last = null;
    },
  };
}
