// One timer for every "5 min" on the page, and the words for a time that passed.
import { notify } from './store.js';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** How long before `now` the time `ms` was, in words; a time in the future is now, no time is ''. */
export function ago(ms, now) {
  if (!Number.isFinite(ms)) return '';
  const past = now - ms;
  if (past < MINUTE) return 'now';
  if (past < HOUR) return `${Math.floor(past / MINUTE)} min`;
  if (past < DAY) return `${Math.floor(past / HOUR)} h`;
  return `${Math.floor(past / DAY)} d`;
}

/** A clock whose subscribers hear the time every `every` ms; its one timer starts with the first of them. */
export function createClock({
  now = Date.now,
  every = 30_000,
  setInterval = globalThis.setInterval,
  clearInterval = globalThis.clearInterval,
} = {}) {
  const subscribers = new Set();
  let timer = null;
  let stopped = false;
  return {
    now: () => now(),
    subscribe(fn) {
      if (stopped) return () => {};
      subscribers.add(fn);
      timer ??= setInterval(() => notify(subscribers, now()), every);
      return () => subscribers.delete(fn);
    },
    stop() {
      stopped = true;
      subscribers.clear();
      if (timer !== null) clearInterval(timer);
      timer = null;
    },
  };
}
