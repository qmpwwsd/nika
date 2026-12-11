// Tiny DOM helper shared by every page. Strings become text nodes or textContent, never parsed as markup.
// `on*` keys register event listeners; every other key is a plain attribute (never a style or a URL built from data).
import { ROLE_TAGS, SUB_STATES, subLabelView } from './dash-model.js';
import { ctxView } from './ctx.js';

export function h(tag, attrs, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs ?? {})) {
    if (v === null || v === undefined || v === false) continue;
    if (k === 'class') e.className = v;
    else if (k === 'text') e.textContent = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else e.setAttribute(k, v === true ? '' : String(v));
  }
  for (const c of children.flat(Infinity)) {
    if (c === null || c === undefined || c === false) continue;
    e.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return e;
}

const SVG_NS = 'http://www.w3.org/2000/svg';

/** Icon instance of a symbol in the page's static SVG sprite (`<symbol id="i-name">`). */
export function icon(name, cls = 'ic') {
  const s = document.createElementNS(SVG_NS, 'svg');
  s.setAttribute('class', cls);
  s.setAttribute('aria-hidden', 'true');
  const u = document.createElementNS(SVG_NS, 'use');
  u.setAttribute('href', `#i-${name}`);
  s.append(u);
  return s;
}

/**
 * The badge next to a session's name: `kind` is dash-model.js roleTag()'s answer ('main', 'sub', 'saved'); anything else gives null.
 * The long word is clipped on narrow rows (still read by screen readers) and the short one, hidden from them, shows instead.
 */
export function roleTagEl(kind) {
  if (typeof kind !== 'string' || !Object.hasOwn(ROLE_TAGS, kind)) return null;
  const t = ROLE_TAGS[kind];
  return h('span', { class: t.cls, title: t.title },
    h('span', { class: 'tag-l', text: t.long }),
    h('span', { class: 'tag-s', 'aria-hidden': 'true', text: t.short }));
}

/**
 * The state badge of a Claude subagent (0.5, W8): `span.sst[data-ss][title]` holding a glyph (drawn by the stylesheet, hidden from
 * assistive tech) and the word, so colour is never the only sign. `state` is the server's `running` / `finished` / `stopped`; anything
 * else gives null. `pill` is the session header's rounded form.
 */
export function subStateEl(state, { pill = false } = {}) {
  if (typeof state !== 'string' || !Object.hasOwn(SUB_STATES, state)) return null;
  const t = SUB_STATES[state];
  return h('span', { class: pill ? 'sst pill' : 'sst', 'data-ss': state, title: t.title },
    h('span', { class: 'sst-g', 'aria-hidden': 'true' }),
    h('span', { class: 'sst-l', text: t.label }));
}

/**
 * A label chip (0.5, W9): `span.agent-kind[title]` holding the word. `view` is dash-model.js agentLabelView() or subLabelView() ({ text, title });
 * anything without a word gives null. A label is not a state, so every label looks the same (one neutral pill, no colour and no icon): the word
 * is the whole message and the title adds its meaning for mouse users.
 */
export function labelEl(view) {
  if (!view || typeof view !== 'object' || typeof view.text !== 'string' || !view.text) return null;
  return h('span', { class: 'agent-kind', title: typeof view.title === 'string' && view.title ? view.title : null, text: view.text });
}

/**
 * One subagent line: `li.sub[data-ss]` holding the badge, the description (a link when `href` is given, else plain text; `fk` is the
 * link's focus key so a redraw keeps focus on it), the label chip (the server's `label`, 'agent' at worst; the raw type is in its title),
 * the model label and `time` (a node the page passes, or nothing). Text
 * goes in through h(), never as markup; the page builds `href` with dash-model.js subagentHref() from ids it has checked.
 */
export function subagentItemEl(s, { href = null, fk = null, time = null } = {}) {
  const text = typeof s.description === 'string' && s.description ? s.description : '(no description)';
  const badge = subStateEl(s.state);
  return h('li', { class: 'sub', 'data-ss': badge ? s.state : null },
    badge,
    href
      ? h('a', { class: 'sub-desc sub-link', href, 'data-fk': fk, title: 'Open its transcript (read-only)', text })
      : h('span', { class: 'sub-desc', text }),
    labelEl(subLabelView(s)),
    s.modelLabel ? h('span', { class: 'model', text: s.modelLabel }) : null,
    time);
}

/**
 * The context meter (design 0.4 section 6) drawn from `a.context` through ctxView: `span.ctx[data-lvl][title]` holding the number
 * (a warning icon when nearly full), a bar of quantised steps (`data-q`, no inline style) and an sr-only sentence; the visible parts
 * are hidden from assistive tech so the sentence is read once. `header` adds the word "Context" and the long numbers (hidden on narrow
 * windows). `el` is an existing `.ctx` element to fill again (the session header's #sess-ctx) instead of a new one. `note` (app tier,
 * 0.5.4 AC) is the wire note of the pane's last typed /compact: ctxView puts one sentence about it at the end of the title and of the
 * sr text; the meter gets no new part.
 */
export function ctxEl(context, { header = false, el = null, note = null } = {}) {
  const v = ctxView(context, note);
  const root = el ?? h('span', { class: 'ctx' });
  const hid = { 'aria-hidden': 'true' };
  root.setAttribute('data-lvl', v.lvl);
  root.setAttribute('title', v.title);
  root.replaceChildren(...[
    header ? h('span', { class: 'ctx-l', ...hid, text: 'Context' }) : null,
    header && v.of ? h('span', { class: 'ctx-t hide-narrow', ...hid, text: `${v.of} ·` }) : null,
    h('span', { class: 'ctx-v', ...hid }, v.lvl === 'full' ? icon('warn') : null, v.text),
    v.q === null ? null : h('span', { class: 'ctx-bar', 'data-q': v.q, ...hid }, h('i')),
    h('span', { class: 'sr-only', text: v.sr }),
  ].filter(Boolean));
  return root;
}

/* ---------- where an open disclosure menu goes (ui.js menus; shortcuts.js closes them from the session window) ---------- */

/** The gap, in px, an open menu keeps from the edge of the space it may use. */
export const MENU_EDGE = 8;

/** 0.6.0 (LC): everything placeMenuX and capMenuHeight can set inline; clearMenuPlacement removes exactly these and three attributes. */
const PLACED_STYLE = ['left', 'right', 'width', 'min-width', 'max-height'];

/**
 * 0.6.0 (LC): the most height `m` may take before it scrolls inside itself, in px; `null` leaves it as tall as its list. A capped
 * menu is marked `data-capped`, so a stylesheet can treat it apart from an uncapped one.
 */
export function capMenuHeight(m, px) {
  if (px === null) {
    m.style.removeProperty('max-height');
    m.removeAttribute('data-capped');
  } else {
    m.style.setProperty('max-height', `${px}px`);
    m.setAttribute('data-capped', '');
  }
}

/**
 * Pure. Where a menu `w` px wide goes when its button is `r` ({ left, right }, window coordinates) and it may use the span lo..hi.
 * The stylesheet anchors a menu to its button's right edge, so that stays when it fits: `{ x: 'end' }`. Else the button's left edge
 * (`{ x: 'start' }`). Else `{ x: 'fit', width, left }`: shifted so both edges are inside, `left` being the offset from the button's left
 * edge, at `width`: the menu's own, or the whole span when that is narrower than the menu.
 */
export function menuSpan(r, w, lo, hi) {
  if (r.right - w >= lo && r.right <= hi) return { x: 'end' };
  if (r.left >= lo && r.left + w <= hi) return { x: 'start' };
  const width = Math.min(w, hi - lo);
  const left = Math.min(Math.max(r.right - width, lo), hi - width);
  return { x: 'fit', width, left: left - r.left };
}

/** Puts the menu back to what the stylesheet says (right-aligned, below): every attribute and inline value a placement set. */
export function clearMenuPlacement(m) {
  m.removeAttribute('data-up');
  m.removeAttribute('data-x');
  m.removeAttribute('data-capped');
  for (const p of PLACED_STYLE) m.style.removeProperty(p);
}

/**
 * Keeps the open menu `m` (shown, the list right after its button `btn`) inside the space it may use: the window, less MENU_EDGE on each
 * side, and inside the scrolling body of a dialog or the content column when the button sits in one (a dialog body clips what sticks
 * out of it; the content column ends where the sidebar starts). Sets `data-x` to `start` (CSS does the rest) or `fit` (inline `left`,
 * `right`, and an explicit `width` with no minimum: the menu's wrapper is only as wide as the button, so a width left to the browser
 * would shrink to the longest word; the items wrap when it is narrower than they are); right-aligned sets nothing. A window or menu
 * with no width yet (not laid out) is left alone. closeMenu clears it all through clearMenuPlacement.
 */
export function placeMenuX(m, btn) {
  const vw = window.innerWidth;
  const w = m.offsetWidth;
  if (!(vw > 0 && w > 0)) return;
  const box = (btn.closest('.dlg-body') ?? btn.closest('.main'))?.getBoundingClientRect();
  const lo = Math.max(MENU_EDGE, box ? box.left + MENU_EDGE : 0);
  const hi = Math.min(vw - MENU_EDGE, box ? box.right - MENU_EDGE : vw);
  if (!(hi - lo > 0)) return;
  const s = menuSpan(btn.getBoundingClientRect(), w, lo, hi);
  if (s.x === 'end') return;
  m.setAttribute('data-x', s.x);
  if (s.x === 'start') return;
  m.style.setProperty('right', 'auto');
  m.style.setProperty('left', `${s.left}px`);
  m.style.setProperty('min-width', '0px');
  m.style.setProperty('width', `${s.width}px`);
}

/* ---------- time ---------- */
/** "now" (under a minute), "N min", "N h", "N d". */
export function ago(ms, now = Date.now()) {
  if (!Number.isFinite(ms)) return '–';
  const m = Math.max(0, (now - ms) / 60000);
  if (m < 1) return 'now';
  if (m < 60) return `${Math.floor(m)} min`;
  if (m < 1440) return `${Math.floor(m / 60)} h`;
  return `${Math.floor(m / 1440)} d`;
}
/** The same time in words, for a sentence (0.5.4 SF, item 13a): "just now" under a minute, "N min ago", "N h ago", "N d ago"; the dash when it is not a number. */
export function agoWords(ms, now = Date.now()) {
  const t = ago(ms, now);
  if (t === 'now') return 'just now';
  return Number.isFinite(ms) ? `${t} ago` : t;
}
/** The `time` element behind timeEl and timeWordsEl: `words` picks the sentence form and sets data-words, which the page's refresh follows (ui.js tickTimes). */
function timeNode(ms, words) {
  // an out-of-range number would make toISOString() throw and stop the refresh loop
  const ok = Number.isFinite(ms) && Number.isFinite(new Date(ms).getTime());
  return h('time', {
    'data-ts': ok ? ms : null,
    'data-words': ok && words ? '1' : null,
    datetime: ok ? new Date(ms).toISOString() : null,
    title: ok ? new Date(ms).toLocaleString() : null,
    text: ok ? (words ? agoWords(ms) : ago(ms)) : '\u2013',
  });
}
export function timeEl(ms) {
  return timeNode(ms, false);
}
/** The same element in words, for a sentence (0.5.4 SF, item 13a): "Removed 3 min ago". The lists keep timeEl ("3 min"). */
export function timeWordsEl(ms) {
  return timeNode(ms, true);
}

/* ---------- a click outside a dialog (0.6.0, DLG; design-060-uireq section 2) ---------- */

const dirtyChecks = new WeakMap();
const outsideWired = new WeakSet();

/** An ask dialog (`data-outside="ask"`) registers here the question "does it hold typing that a close would throw away?". */
export function setDirtyCheck(dlg, isDirty) {
  dirtyChecks.set(dlg, isDirty);
}

/** True for a point that is outside the dialog's box. The box is half open (its border pixels are inside); a missing or NaN coordinate is never outside. */
function outsideBox(dlg, e) {
  const r = dlg.getBoundingClientRect();
  return e.clientX < r.left || e.clientX >= r.right || e.clientY < r.top || e.clientY >= r.bottom;
}

/** What an Esc does to the dialog: the `cancel` listeners run first (a busy or ending dialog vetoes it), then it closes. */
function closeLikeEsc(dlg) {
  if (dlg.dispatchEvent(new Event('cancel', { cancelable: true }))) dlg.close();
}

/**
 * Closes the dialog, or asks first, on a click outside it. `data-outside` says which: `close` closes as its Cancel or X would (the
 * helper fires the dialog's own `cancel` path, so every listener that runs on Esc runs here), `ask` shows the dialog's `.dlg-ask`
 * bar first when the dialog's dirty check (setDirtyCheck) says it holds typing. A click counts only when the primary button went
 * down and up on the dialog element itself, outside its box, with no menu of the dialog open at the press, and no write in flight
 * (`data-busy`). A drag that starts or ends inside, a border pixel, another button and a click with no press never count. The helper
 * only closes and moves focus: it reads no request data and writes nothing. Wired once per dialog.
 */
export function wireOutsideClose(dlg) {
  const mode = dlg.dataset.outside;
  if ((mode !== 'close' && mode !== 'ask') || outsideWired.has(dlg)) return;
  outsideWired.add(dlg);
  const bar = mode === 'ask' ? dlg.querySelector('.dlg-ask') : null;
  const keep = bar?.querySelector('[data-ask="keep"]') ?? null;
  const discard = bar?.querySelector('[data-ask="discard"]') ?? null;
  let down = null; // a good press on the backdrop: { menu } (a menu of the dialog was open), until the click that follows it
  let back = null; // the control of the dialog that had the focus at that press: where Keep editing returns it
  const refocus = () => (back?.isConnected === false ? dlg.querySelector('h2') : back ?? dlg.querySelector('h2'))?.focus();
  const hideBar = () => { if (bar) bar.hidden = true; };
  dlg.addEventListener('pointerdown', (e) => {
    down = null;
    if (e.button !== 0 || e.target !== dlg || !outsideBox(dlg, e)) return;
    down = { menu: Boolean(dlg.querySelector('.menu:not([hidden])')) };
    if (bar && !bar.hidden) return; // already asking: Keep editing still returns to the control from before the bar
    const a = document.activeElement;
    back = a && a !== dlg && dlg.contains(a) ? a : null;
  });
  dlg.addEventListener('click', (e) => {
    const press = down;
    down = null;
    if (!press || press.menu || e.target !== dlg || !outsideBox(dlg, e) || dlg.dataset.busy) return;
    if (mode === 'close') {
      closeLikeEsc(dlg);
      return;
    }
    if (bar && !bar.hidden) { // already asking: the question stays, Keep editing has the focus again
      keep?.focus();
      return;
    }
    const isDirty = dirtyChecks.get(dlg);
    if (!bar || !keep || !discard || typeof isDirty !== 'function') return; // fail safe: an ask dialog that cannot ask stays open
    if (!isDirty()) {
      closeLikeEsc(dlg);
      return;
    }
    bar.hidden = false;
    keep.focus();
  });
  dlg.addEventListener('close', () => { // the next opening starts clean: no press left over, no bar showing
    down = null;
    back = null;
    hideBar();
  });
  if (!bar) return;
  keep?.addEventListener('click', () => {
    hideBar();
    refocus();
  });
  discard?.addEventListener('click', () => {
    if (dlg.dataset.busy) return;
    hideBar();
    closeLikeEsc(dlg);
  });
  dlg.addEventListener('cancel', (e) => { // Esc while the bar shows is Keep editing; the next one closes
    if (bar.hidden) return;
    e.preventDefault();
    hideBar();
    refocus();
  });
  dlg.addEventListener('focusin', (e) => { if (!bar.hidden && !bar.contains(e.target)) hideBar(); }); // the user went back to editing
}
