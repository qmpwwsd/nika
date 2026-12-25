// Which entries a query finds and in what order, and where the mark goes. The query is text, never a pattern.

/** The order inside a tier. */
const KINDS = ['page', 'setting', 'action', 'project'];
const WORD = /[\p{L}\p{N}]/u;

/** Whether a word of `text` after its start begins with `query`. */
function startsWord(text, query) {
  for (let at = text.indexOf(query, 1); at > 0; at = text.indexOf(query, at + 1)) {
    if (!WORD.test(text[at - 1])) return true;
  }
  return false;
}

/** 0 to 3, the best first, or null when the entry does not match. */
function tierOf({ label, detail }, query) {
  const text = label.toLowerCase();
  if (text.startsWith(query)) return 0;
  if (startsWord(text, query)) return 1;
  if (text.includes(query)) return 2;
  return detail.toLowerCase().includes(query) ? 3 : null;
}

/** `{ shown, total }`: the first `cap` entries of `list` that match `query`, and how many match at all. */
export function rank(list, query, cap = 50) {
  const wanted = query.trim().toLowerCase();
  const found = list.map((entry) => ({ entry, tier: tierOf(entry, wanted) })).filter((one) => one.tier !== null);
  // The sort is stable, so entries of one tier and kind keep their order.
  found.sort((a, b) => a.tier - b.tier || KINDS.indexOf(a.entry.kind) - KINDS.indexOf(b.entry.kind));
  return { shown: found.slice(0, cap).map((one) => one.entry), total: found.length };
}

/** The index of the marked option after `key`, of `count` options; -1 without any. Down and Up do not wrap. */
export function moveActive(index, count, key) {
  if (count === 0) return -1;
  if (key === 'ArrowDown') return Math.min(index + 1, count - 1);
  if (key === 'ArrowUp') return Math.max(index - 1, 0);
  return index;
}
