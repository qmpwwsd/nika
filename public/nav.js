// 0.6.0 (NAV): Back through history. A nika page hands over, in this tab's sessionStorage under one fixed key, a short
// description of itself right before it navigates to another nika page; the page that arrives reads the key, removes it,
// and keeps a valid hand-off in its own history.state. Its Back link then goes through history.back() and is labelled
// with that page's name; without a hand-off it follows the link's own fallback href with today's label. The stored value
// and history.state are untrusted: they are read only through readHandOff, readEntry and readRef, never used as a URL,
// selector, route or fetch path, and the window's name property is never read or written. Every storage and history call
// is inside try: a store that is missing or throws means "no hand-off". No side effects at import.

export const BACK_KINDS = Object.freeze(['dashboard', 'settings', 'project', 'session', 'subagent']);
export const HAND_KEY = 'nika.backHandOff';

const NAME_MAX = 120;
const HAND_MAX = 1024;
// C0 and C1 controls, the soft hyphen, bidi marks, embeddings, overrides and isolates, zero-width and other format
// characters, the line and paragraph separators, the byte order mark and the interlinear annotation characters; and
// every other format character (\p{Cf}), such as the tag characters.
const BAD = /[\u0000-\u001f\u007f-\u009f\u00ad\u061c\u180e\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff\ufff9-\ufffb]|\p{Cf}/u;
const INDEX_HASHES = ['', '#dashboard', '#settings', '#add-project'];
const PROJECT_HASH = /^#project\/[a-z0-9]{16}$/;
// 0.6.0 (PSUX): the Settings pages, each with its own address #settings/<id>. An id is checked against this list before
// it is used for anything else; the hash itself is never a selector.
export const SETTINGS_SECTIONS = Object.freeze(['appearance', 'models', 'compact', 'rc', 'perm', 'panes', 'fit', 'attach', 'tpl', 'plugins', 'skills', 'market', 'mcp']);
const SETTINGS_PREFIX = '#settings/';

let current = null;
let here = () => null;

/** A plain object (no other prototype, not an array) whose own keys are exactly `keys` (sorted). */
function exactly(o, keys) {
  if (o === null || typeof o !== 'object' || Array.isArray(o)) return false;
  const proto = Object.getPrototypeOf(o);
  if (proto !== Object.prototype && proto !== null) return false;
  const own = Reflect.ownKeys(o).map(String).sort();
  return own.length === keys.length && own.every((k, i) => k === keys[i]);
}

/** `{ kind, name }` as a new object when `raw` is a valid ref, else null. */
export function readRef(raw) {
  if (!exactly(raw, ['kind', 'name'])) return null;
  const { kind, name } = raw;
  if (!BACK_KINDS.includes(kind) || typeof name !== 'string') return null;
  const points = [...name].length;
  if (points < 1 || points > NAME_MAX) return null;
  if (/^\s|\s$/.test(name) || /\s\s/.test(name) || BAD.test(name)) return null;
  return { kind, name };
}

/** A ref to hand over: the name with every whitespace run made one space, trimmed and cut to 120 code points. */
export function makeRef(kind, name) {
  if (!BACK_KINDS.includes(kind)) return null;
  let s = String(name).replace(/\s+/g, ' ').trim();
  const points = [...s];
  if (points.length > NAME_MAX) s = `${points.slice(0, NAME_MAX - 1).join('')}\u2026`;
  if (s === '') return null;
  return readRef({ kind, name: s });
}

/** The words a Back link shows for a ref. */
export function refLabel(ref) {
  if (ref.kind === 'dashboard') return 'Dashboard';
  if (ref.kind === 'settings') return 'Settings';
  return ref.name;
}

/** `{ back }` when `state` is an entry nika stamped, else null. */
export function readEntry(state) {
  if (!exactly(state, ['back', 'nika']) || state.nika !== 1) return null;
  if (state.back === null) return { back: null };
  const back = readRef(state.back);
  return back ? { back } : null;
}

/** 0.6.0 (PSUX): true when `hash` is exactly `#settings/<id>` for a listed Settings page. */
const settingsHash = (hash) => hash.startsWith(SETTINGS_PREFIX) && SETTINGS_SECTIONS.includes(hash.slice(SETTINGS_PREFIX.length));

/** Path, search and hash of `href` when it is one of nika's own pages on this origin, else null. */
export function nikaTarget(href, base = location.href) {
  let url;
  let from;
  try {
    url = new URL(href, base);
    from = new URL(base);
  } catch {
    return null;
  }
  if (url.origin === 'null' || url.origin !== from.origin) return null;
  const index = url.pathname === '/' && url.search === '' && (INDEX_HASHES.includes(url.hash) || PROJECT_HASH.test(url.hash) || settingsHash(url.hash));
  const session = url.pathname === '/session.html' && url.hash === '';
  return index || session ? url.pathname + url.search + url.hash : null;
}

/** The ref of a stored hand-off when it is valid and names this address (`target`), else null. */
export function readHandOff(raw, target) {
  if (typeof raw !== 'string' || raw.length > HAND_MAX || raw[0] !== '{') return null;
  let o;
  try {
    o = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!exactly(o, ['back', 'nika', 'to']) || o.nika !== 1 || typeof o.to !== 'string' || o.to !== target) return null;
  return readRef(o.back);
}

export function arrive() {
  let raw = null;
  try {
    const store = window.sessionStorage; // the getter itself can throw (blocked site data)
    raw = store.getItem(HAND_KEY);
    store.removeItem(HAND_KEY); // one shot: removed on every arrival, valid or not
  } catch { raw = null; } // no store, or it threw: no hand-off, Back falls back
  const entry = readEntry(history.state);
  if (entry) return (current = entry.back); // a traversal, a reload, or an entry already stamped
  const back = readHandOff(raw, nikaTarget(location.href));
  try { history.replaceState({ nika: 1, back }, ''); } catch { /* the label falls back; nothing else depends on it */ }
  return (current = back);
}

/** The ref of the latest arrive(), or null. Read it when it is needed: index.html arrives again on every hashchange. */
export function currentRef() {
  return current;
}

/** 'history' when Back can go to the previous entry, else 'fallback' (the link's own href). */
export function backAction({ ref, length } = {}) {
  return readRef(ref) !== null && length > 1 ? 'history' : 'fallback';
}

/** The page registers how it describes itself: fn() gives a ref or null. */
export function setHere(fn) {
  here = typeof fn === 'function' ? fn : () => null;
}

/** Hands this page's ref over to the page at `to`; a null ref or a throwing store writes nothing. */
export function handOff(to) {
  try {
    const back = here();
    if (back) window.sessionStorage.setItem(HAND_KEY, JSON.stringify({ nika: 1, to, back }));
  } catch { /* no hand-off: the next page falls back */ }
}

/** A navigation nika's own code makes: hand off, then go. Not a nika page, or the page it is on: nothing happens. */
export function go(href) {
  const to = nikaTarget(href);
  if (to === null || to === nikaTarget(location.href)) return;
  handOff(to);
  location.assign(to); // the checked address, not the string as given
}

function modified(e) {
  return e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey;
}

/**
 * Plain left clicks on links to nika pages hand off. One listener on the window, bubble phase: it runs after every element-
 * and document-level click handler, so a cancelled click never hands off, and the browser follows the link itself.
 */
export function wireLinks(win = window) {
  win.addEventListener('click', (e) => {
    if (e.defaultPrevented || modified(e)) return;
    const a = typeof e.target?.closest === 'function' ? e.target.closest('a[href]') : null;
    if (!a || a.hasAttribute('data-nav-up') || a.hasAttribute('download')) return;
    const target = a.getAttribute('target');
    if (target !== null && target !== '' && target !== '_self') return;
    const to = nikaTarget(a.href);
    if (to === null || to === nikaTarget(location.href)) return;
    handOff(to);
  });
}

/**
 * A plain activation of a skip link (a click, or Enter, which the browser turns into one) moves focus to
 * its target and adds no history entry. A fragment entry would have no Back stamp, so Back would only remove the fragment. A
 * target that cannot take focus gets tabindex="-1" first. A modified click is left to the browser.
 */
export function wireSkipLinks(doc = document) {
  for (const a of doc.querySelectorAll('a.skip[href^="#"]')) {
    a.addEventListener('click', (e) => {
      if (modified(e)) return;
      e.preventDefault();
      const target = doc.getElementById(a.getAttribute('href').slice(1));
      if (!target) return;
      if (!target.hasAttribute('tabindex') && target.tabIndex < 0) target.setAttribute('tabindex', '-1');
      target.focus();
    });
  }
}

/**
 * One Back link: a plain click goes through history.back() when this entry has a ref and an earlier entry, else the browser
 * follows the link's fallback href. paint() writes the label (textContent) from the ref, else `fallbackLabel`, else nothing,
 * and names it to `onLabel`. Both read the ref when they run.
 */
export function bindBack(a, { onLabel, fallbackLabel = null } = {}) {
  a.addEventListener('click', (e) => {
    if (modified(e)) return;
    if (backAction({ ref: currentRef(), length: history.length }) !== 'history') return;
    e.preventDefault();
    history.back();
  });
  const span = a.querySelector('span');
  return {
    paint() {
      const ref = currentRef();
      const label = ref ? refLabel(ref) : fallbackLabel;
      if (typeof label !== 'string') return;
      if (span) span.textContent = label;
      if (typeof onLabel === 'function') onLabel(label);
    },
  };
}
