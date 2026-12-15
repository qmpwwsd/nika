// Shared state and widgets for the main page (dashboard, project view, settings). Every data string reaches the
// page through h() / textContent. Nothing here talks to the server; api.js does.
import { h, icon, placeMenuX, clearMenuPlacement, ago, agoWords, wireOutsideClose } from './dom.js';
import { STATUS_ORDER } from './dash-model.js';
import { isMac } from './shortcuts.js';

export const $ = (s, r = document) => r.querySelector(s);
export const $$ = (s, r = document) => [...r.querySelectorAll(s)];

export const MAC = isMac(navigator);

/** Shapes from src/ids.js; the page validates before it builds a link or a request from data. */
export const SHAPE = {
  uuid: /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/,
  pane: /^%\d{1,6}$/,
  key: /^[a-z0-9]{16}$/,
  claudeUrl: /^https:\/\/claude\.ai\/code\/session_[A-Za-z0-9]{1,64}$/,
};

/** One object for the whole page; the render functions read it, the poll loop and the app-tier modules write it. */
export const state = {
  since: '7d',
  showEnded: false, // the dashboard's "Show ended"
  showEndedProject: false, // the project page's own "Show ended"
  filter: '',
  data: null, // last /api/agents snapshot
  error: null, // message of the last failed poll, null when the last poll worked
  updatedAt: null,
  me: null, // app tier: /api/app/me
  projects: null, // app tier: /api/app/projects
  settings: null, // app tier: /api/app/settings
  models: null, // app tier: /api/app/models (the catalog array), null until loaded
  modes: { map: {}, misses: 0 }, // app tier: latest /api/app/modes answer by pane id (public/modes.js modesAfter)
  compacted: {}, // app tier (0.5.4 AC): the notes of a typed /compact by pane id, from the same answer (public/modes.js parseCompacted); kept and cleared with modes
  appError: null, // app tier: the private server refused us (403)
  appCopyUi: { busy: false, error: null, hidden: false }, // app tier, macOS: the Add to Applications notice (spec 3.14); hidden = "Not now" this launch
  open: new Set(), // disclosure ids the user toggled ("!id" = closed on purpose)
  expanded: new Set(), // group ids whose "show more" was pressed
  route: { name: 'dashboard' },
};

/** Functions the app-tier modules register (project.js, settings.js); empty in the browser tier. */
export const hooks = {};

/* ---------- per-viewer preferences (browser storage may be missing or full) ---------- */
export function load(key, fallback) {
  try {
    const v = localStorage.getItem(`nika.${key}`);
    return v === null ? fallback : JSON.parse(v);
  } catch {
    return fallback;
  }
}
/** A remembered on/off toggle: on only for a stored `true`; anything else (nothing, garbage, blocked storage) is off. */
export const loadFlag = (key) => load(key, false) === true;
export function save(key, value) {
  try {
    localStorage.setItem(`nika.${key}`, JSON.stringify(value));
  } catch {
    // storage unavailable: a per-viewer convenience only
  }
}

/* ---------- time ---------- */
// ago() and timeEl() live in dom.js now (0.5.1 H: the session window needs them too); the page code keeps importing them from here.
export { ago, timeEl } from './dom.js';
export function tickTimes() {
  for (const t of $$('time[data-ts]')) t.textContent = (t.dataset.words === '1' ? agoWords : ago)(Number(t.dataset.ts)); // data-words: timeWordsEl(ms), "3 min ago"
}

/* ---------- live region and toasts ---------- */
export function announce(msg) {
  const r = $('#announce');
  r.textContent = '';
  setTimeout(() => { r.textContent = msg; }, 30);
}

/** Toast at the bottom centre; never takes focus. `ms: 0` keeps it until you call .remove() (the folder picker). */
export function toast(msg, { kind = 'info', action = null, ms = 4200, spin = false } = {}) {
  const box = $('#toasts');
  const t = h('div', { class: 'toast', 'data-kind': kind, role: kind === 'error' ? 'alert' : 'status' },
    h('p', null, spin ? [h('span', { class: 'spin', 'aria-hidden': 'true' }), ' '] : null, msg),
    action ? h('button', { type: 'button', text: action.label, onclick: () => { t.remove(); action.run(); } }) : null);
  while (box.children.length >= 3) box.firstElementChild.remove();
  box.append(t);
  if (ms) setTimeout(() => t.remove(), ms);
  return t;
}

export async function copyText(text, label) {
  try {
    await navigator.clipboard.writeText(text);
    toast(`Copied ${label}`);
  } catch {
    toast(`Could not copy ${label}.`, { kind: 'error' });
  }
}

/** Text of an error response: the server's short message first. */
export function errText(res) {
  return res?.body?.message ?? res?.body?.error ?? `The server answered ${res?.status ?? 'nothing'}.`;
}

/* ---------- status, model and rules badges ---------- */
export const STATUS = {
  attn: { label: 'Needs you', long: 'Needs your attention' },
  idle: { label: 'Waiting', long: 'Waiting for your next prompt' },
  busy: { label: 'Working', long: 'Working' },
  ended: { label: 'Ended', long: 'Ended' },
};
export const ORDER = STATUS_ORDER;

export function statusEl(s, { compact = false, pill = false } = {}) {
  // The word is hidden from sight at narrow widths (rows show only the glyph): the title is what a hover shows (0.4.0).
  return h('span', { class: `st${pill ? ' pill-st' : ''}`, 'data-s': s, title: STATUS[s].label },
    h('span', { class: 'st-g', 'aria-hidden': 'true' }),
    h('span', { class: compact ? 'sr-only' : 'st-l', text: STATUS[s].label }));
}

export function modelEl(a) {
  return h('span', { class: 'model', title: a.model ? `Model: ${a.model}` : 'Model unknown', text: a.modelLabel ?? '–' });
}

const RULES = {
  none: { label: 'No rules', hint: 'No rules/orchestration.md yet', glyph: '–' },
  nika: { label: 'Rules current', hint: 'Written by nika from the current template', glyph: '✓' },
  outdated: { label: 'Rules outdated', hint: 'An older template, or CLAUDE.md or AGENTS.md lacks the rules line', glyph: '↻' },
  foreign: { label: 'Rules not by nika', hint: 'rules/orchestration.md was not written by nika', glyph: '!' },
};
export function rulesEl(s) {
  const r = RULES[s] ?? RULES.none;
  return h('span', { class: 'rules', 'data-r': s in RULES ? s : 'none', title: r.hint },
    h('span', { class: 'rules-g', 'aria-hidden': 'true', text: r.glyph }), r.label);
}

/** [["attn", "2 need you"], …] for the non-zero counts. */
export function countsLine(c) {
  const parts = [];
  if (c.attn) parts.push(['attn', `${c.attn} need${c.attn === 1 ? 's' : ''} you`]);
  if (c.idle) parts.push(['idle', `${c.idle} waiting`]);
  if (c.busy) parts.push(['busy', `${c.busy} working`]);
  if (c.ended) parts.push(['ended', `${c.ended} ended`]);
  return parts;
}

/** Link to the session window; null when neither a session id nor a pane id is usable. Every part is shape-checked. */
export function sessionHref({ session, pane, project }) {
  const q = [];
  if (SHAPE.uuid.test(session ?? '')) q.push(`session=${session}`);
  if (SHAPE.pane.test(pane ?? '')) q.push(`pane=${encodeURIComponent(pane)}`);
  if (SHAPE.key.test(project ?? '')) q.push(`project=${project}`);
  return q.some((p) => !p.startsWith('project=')) ? `session.html?${q.join('&')}` : null;
}

/* ---------- forms ---------- */
export const RX = {
  agent: [/^[a-z0-9][a-z0-9-]{0,39}$/, 'Lowercase letters, digits and dashes, up to 40, starting with a letter or digit.'],
  prefix: [/^(?:[a-z0-9][a-z0-9-]{0,19})?$/, 'Lowercase letters, digits and dashes, up to 20, starting with a letter or digit. Leave empty to use the project name.'],
};

export function fieldError(input, msg) {
  const err = document.getElementById(`${input.id}-err`);
  input.setAttribute('aria-invalid', msg ? 'true' : 'false');
  if (err) {
    err.textContent = msg;
    err.hidden = !msg;
  }
}

/** Marks the selected radio card of every group under `root` (no :has() in the CSS). */
export function syncRadioCards(root) {
  for (const card of $$('.radio-card', root)) card.dataset.on = String($('input', card).checked);
}

/** Button in its busy state ("Applying…") and back. The original children are restored. */
export function setBusy(btn, busy, label) {
  if (busy) {
    btn._orig = [...btn.childNodes];
    btn.replaceChildren(h('span', { class: 'spin', 'aria-hidden': 'true' }), label);
    btn.setAttribute('aria-busy', 'true');
    btn.disabled = true;
  } else {
    btn.replaceChildren(...(btn._orig ?? []));
    btn.removeAttribute('aria-busy');
    btn.disabled = false;
  }
}

/* ---------- dialogs: native showModal, focus returns to the opener ---------- */
const openers = new Map();

/**
 * Opens `dlg` as a modal and closes every other open dialog, except `keep`: the dialog this one stacks on (the project page's Setup
 * drawer, whose cards open the rules, plugins and models dialogs). When `dlg` closes, focus goes back to its opener once `keep` is the
 * only dialog left open.
 */
export function openDialog(dlg, { focus, keep } = {}) {
  const el = document.activeElement;
  openers.set(dlg, { el, fk: el?.dataset?.fk ?? null, under: keep?.open ? keep : null });
  for (const d of $$('dialog[open]')) if (d !== dlg && d !== keep) d.close();
  if (!dlg.open) dlg.showModal();
  (focus ?? $('[autofocus]', dlg) ?? $('h2', dlg))?.focus();
}

function restoreFocus(dlg) {
  const o = openers.get(dlg);
  if ($$('dialog[open]').some((d) => d !== dlg && d !== o?.under)) return; // another dialog is still open: it gives the focus back when it closes
  openers.delete(dlg);
  let el = o?.el?.isConnected ? o.el : null;
  const menu = el?.closest('.menu');
  if (menu?.hidden) el = (menu.id && $(`[aria-controls="${CSS.escape(menu.id)}"]`)) || null; // an item of a closed menu cannot take focus: its button can
  if (!el && o?.fk) el = $(`[data-fk="${CSS.escape(o.fk)}"]`);
  el ??= $('.screen:not([hidden]) h1');
  el?.focus();
}

/**
 * `dlg.dataset.busy` set: a write is in flight, so Esc and the close buttons do nothing.
 * `data-own-focus` in the markup: the dialog's own code puts focus back (shortcuts.js openShortcuts), so restoreFocus skips it and
 * focus has one owner instead of two that work only by listener order.
 * 0.6.0 (DLG): `data-outside` in the markup (`close` or `ask`) wires the click outside the dialog (dom.js wireOutsideClose), after the
 * busy check above, so that click is vetoed exactly as Esc is.
 */
export function initDialogs() {
  for (const dlg of $$('dialog')) {
    dlg.addEventListener('cancel', (e) => { if (dlg.dataset.busy) e.preventDefault(); });
    if (!dlg.hasAttribute('data-own-focus')) dlg.addEventListener('close', () => restoreFocus(dlg));
    if (dlg.hasAttribute('data-outside')) wireOutsideClose(dlg);
  }
  document.addEventListener('click', (e) => {
    const c = e.target.closest('[data-close]');
    const d = c?.closest('dialog');
    if (d && !d.dataset.busy) d.close();
  });
}

/* ---------- disclosure menus: one open at a time, Esc closes and returns focus ---------- */
let menuSeq = 0;

/**
 * items: [{ text, run }] or [{ text, href }] (external links open in the system browser through the shell). Optional per item:
 * `fk` (data-fk, for focus keeping and tests), `group: true` (a rule above it) and `reason` (the item is aria-disabled with the
 * reason as its title; a click shows the reason as an error toast and runs nothing, so a disabled item still says why).
 * `trigger` (optional): the button's content in place of the "⋯" icon, for a menu that shows the current value. `current`
 * (optional, per item): once any item has it, every item gets a slot for a check icon and the flagged one is marked
 * `aria-current="true"` with the check. `content` (optional, per item, with `current`): nodes shown in place of `text`, for an
 * item that shows a chip; its text content should read as `text` does. 0.6.0 (PSUX): an item `{ heading }` is a group's label, a
 * plain list item with those words and no control.
 */
export function menuEl(label, items, fk, trigger) {
  const id = `menu-${++menuSeq}`;
  const marks = items.some((it) => it.current !== undefined);
  return h('div', { class: 'menu-wrap' },
    h('button', { type: 'button', class: trigger ? 'btn ghost menu-val' : 'btn icon ghost', 'data-menu-btn': true, 'data-fk': fk, 'aria-expanded': 'false', 'aria-controls': id, 'aria-label': label, title: label },
      trigger ?? h('span', { 'aria-hidden': 'true', text: '⋯' })),
    h('ul', { class: trigger ? 'menu menu-vals' : 'menu', id, hidden: true }, items.map((it) => (it.heading !== undefined ? h('li', { class: 'menu-head', text: it.heading }) : h('li', { class: it.group ? 'grp' : null }, it.href
      ? h('a', { href: it.href, target: '_blank', rel: 'noopener noreferrer', 'data-fk': it.fk, text: it.text })
      : h('button', {
        type: 'button', 'data-fk': it.fk, 'aria-disabled': it.reason ? 'true' : null, 'aria-current': it.current ? 'true' : null, title: it.reason || it.title || null, text: marks ? null : it.text,
        onclick: it.reason ? () => toast(it.reason, { kind: 'error' }) : it.run,
      }, marks ? [h('span', { class: 'menu-chk', 'aria-hidden': 'true' }, it.current ? icon('check') : null), it.content ?? it.text] : null))))));
}

export const menuIsOpen = () => Boolean($('.menu:not([hidden])'));

export function closeMenu(m, focus = true) {
  m.hidden = true;
  clearMenuPlacement(m); // the next open measures again
  m.previousElementSibling?.setAttribute('aria-expanded', 'false');
  if (focus) m.previousElementSibling?.focus();
}

export function initMenus() {
  document.addEventListener('click', (e) => {
    const btn = e.target.closest('[data-menu-btn]');
    const chosen = e.target.closest('.menu');
    // picking an item closes its menu and puts focus back on the button; any other click just closes
    for (const m of $$('.menu:not([hidden])')) if (!btn || m.previousElementSibling !== btn) closeMenu(m, m === chosen);
    if (!btn) return;
    const m = btn.nextElementSibling;
    if (!m.hidden) { // its own button closes it like any other close (placement cleared); focus stays on the button
      closeMenu(m, false);
      return;
    }
    m.hidden = false;
    btn.setAttribute('aria-expanded', 'true');
    // left/right first: a menu squeezed into a narrow window wraps and gets taller, and the flip below goes by its final height
    placeMenuX(m, btn);
    // flip above the button when the list would run past the bottom of the window and fits above it (inside a dialog: above the top of its
    // scrolling body, which would cut it off); else it stays below and the body scrolls to show all of it
    const r = btn.getBoundingClientRect();
    const need = m.offsetHeight + 16;
    if (window.innerHeight - r.bottom < need && r.top - (btn.closest('.dlg-body')?.getBoundingClientRect().top ?? 0) >= need) m.dataset.up = '1';
    else m.scrollIntoView({ block: 'nearest' });
    $('button, a', m)?.focus();
  });
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || $('dialog[open]')) return; // an open dialog takes this Esc itself; a menu under it must not use it up
    const m = $('.menu:not([hidden])');
    if (m) {
      e.preventDefault();
      closeMenu(m);
    }
  });
  // a menu is placed against the window it opened in, so a resize closes it instead of leaving it half outside; focus stays where it is
  // unless it sat in the menu (a hidden control cannot hold focus), then it goes to the menu's button
  window.addEventListener('resize', () => {
    for (const m of $$('.menu:not([hidden])')) closeMenu(m, m.contains(document.activeElement));
  });
}
