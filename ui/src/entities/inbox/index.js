// What needs you: one item per session that waits for you, newest first, and which of them you have seen. The marks are
// the ids in `store.read`; the set there is replaced, never changed.
import { createStore, safeText } from '../../shared/index.js';

const NEEDS = 'needs-you';

/** `value` as one safe line, whole; anything but text is ''. */
const lineOf = (value) => (typeof value === 'string' ? safeText(value, Number.POSITIVE_INFINITY).trim() : '');

/** The host's words with a capital first letter. */
function sentence(words) {
  const [first, ...rest] = words;
  return `${first.toUpperCase()}${rest.join('')}`;
}

function itemOf(group, row) {
  // A space for each break, before the control characters go: the words on both sides stay apart.
  const words = typeof row.attention === 'string' ? row.attention.replace(/[\n\r\t]+/g, ' ') : null;
  const attention = lineOf(words);
  return {
    id: `needs:${row.session}`,
    kind: NEEDS,
    session: row.session,
    project: lineOf(group.name),
    title: lineOf(row.name) || 'Unnamed session',
    text: attention ? sentence(attention) : 'Needs your answer',
    at: Number.isFinite(row.last_activity) ? row.last_activity : null,
  };
}

/** No time counts as the oldest. */
const rank = ({ at }) => at ?? -Number.MAX_VALUE;

/** One item per session of `snapshot` for which `needsYou(row)` holds; a row without an id is none. */
export function inboxItems(snapshot, needsYou) {
  const found = (snapshot?.groups ?? []).flatMap((group) =>
    group.sessions
      .filter((row) => typeof row.session === 'string' && row.session !== '' && needsYou(row))
      .map((row) => itemOf(group, row)),
  );
  return found.sort((a, b) => rank(b) - rank(a));
}

/**
 * The inbox over `store`: `{ items(), unread(), needsYou(), markRead(id), markAllRead(), subscribe(fn), stop() }`.
 * `subscribe` hears of a change of the items or of the marks. The mark of an item goes with the item.
 */
export function createInbox({ store, needsYou }) {
  let items = inboxItems(store.get().snapshot, needsYou);
  // Holds what was told last, so `set` tells only of a change.
  const shown = createStore({ key: '' });
  const keyOf = () => JSON.stringify([items, [...store.get().read]]);
  shown.set({ key: keyOf() });

  /** Drops the marks of items that went; true when that changed the store, which tells us again. */
  function drop() {
    const { read } = store.get();
    const ids = new Set(items.map((item) => item.id));
    const kept = [...read].filter((id) => ids.has(id));
    if (kept.length === read.size) return false;
    store.set({ read: new Set(kept) });
    return true;
  }

  const off = store.subscribe((state, prev) => {
    if (state.snapshot !== prev.snapshot) {
      items = inboxItems(state.snapshot, needsYou);
      if (drop()) return;
    }
    shown.set({ key: keyOf() });
  });

  const unreadItems = () => items.filter((item) => !store.get().read.has(item.id));

  function mark(ids) {
    if (ids.length > 0) store.set({ read: new Set([...store.get().read, ...ids]) });
  }

  return {
    items: () => [...items],
    unread: () => unreadItems().length,
    needsYou: () => items.filter((item) => item.kind === NEEDS).length,
    markRead: (id) => mark(unreadItems().flatMap((item) => (item.id === id ? [id] : []))),
    markAllRead: () => mark(unreadItems().map((item) => item.id)),
    subscribe: (fn) => shown.subscribe(() => fn()),
    // Without the store nothing changes `shown`, so its subscribers hear no more.
    stop: off,
  };
}
