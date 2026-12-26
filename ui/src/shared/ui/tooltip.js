// The tooltips of [data-tip]: after 400 ms under the pointer, at once on focus. A tooltip repeats or adds to a name
// that the element has anyway. The pointer may move onto it, and Esc hides it (WCAG 1.4.13).
import { h } from '../dom.js';
import { layerHost } from './dialog.js';
import { position } from './popover.js';

const WAIT = 400;
let tips = 0;

const anchorOf = (node) => node?.closest?.('[data-tip]') ?? null;

/** Adds `id` to what describes `el`; returns what takes it away. */
function describe(el, id) {
  const before = el.getAttribute('aria-describedby');
  el.setAttribute('aria-describedby', before ? `${before} ${id}` : id);
  return () => {
    if (before === null) el.removeAttribute('aria-describedby');
    else el.setAttribute('aria-describedby', before);
  };
}

/** The one tooltip of the page: `wait(el)` and `show(el)` bring it, `hide()` takes it and any timer away. */
function createTip({ doc, win }) {
  const state = { anchor: null, box: null, byFocus: false };
  let timer = null;
  let undescribe = null;

  /** Hides it until the pointer or the focus leaves its element and comes back. */
  function dismiss() {
    const { anchor } = state;
    hide();
    state.anchor = anchor;
  }

  function hide() {
    if (timer !== null) win.clearTimeout(timer);
    timer = null;
    undescribe?.();
    undescribe = null;
    state.box?.remove();
    state.box = null;
    state.anchor = null;
    state.byFocus = false;
  }

  function show(el) {
    const text = el.getAttribute('data-tip');
    if (!el.isConnected || !text) return hide();
    tips += 1;
    const id = `nika-tip-${tips}`;
    // The box around the words is the gap to the element, so the pointer can cross it.
    const side = el.getAttribute('data-tip-side') === 'right' ? 'right' : null;
    const cls = side ? 'layer tooltip tooltip-side' : 'layer tooltip';
    state.box = h('div', { class: cls, id, role: 'tooltip' }, h('span', { class: 'tooltip-text', text }));
    state.anchor = el;
    layerHost(doc, el).append(state.box);
    const name = el.getAttribute('aria-label') ?? el.textContent.trim();
    if (text !== name) undescribe = describe(el, id);
    position({ win, box: state.box, anchor: el, gap: 0, side });
  }

  function wait(el) {
    hide();
    state.anchor = el;
    timer = win.setTimeout(() => {
      timer = null;
      show(el);
    }, WAIT);
  }

  const holds = (node) => Boolean(node) && Boolean(state.anchor?.contains(node) || state.box?.contains(node));

  return { state, hide, dismiss, show, wait, holds };
}

/** What the pointer, the focus and the keys do to the tooltip, as `[type, listener]` of the document. */
function listenersOf(tip) {
  // After a press, a focus is that press's own or one nika gives back: a tooltip would cover what was pressed. A key
  // ends that.
  let pointed = false;
  return Object.entries({
    pointerover(event) {
      const el = anchorOf(event.target);
      if (el && el !== tip.state.anchor && !tip.holds(event.target)) tip.wait(el);
    },
    pointerout(event) {
      if (!tip.holds(event.target) || tip.holds(event.relatedTarget)) return;
      // The focused element keeps its tooltip while it has the focus.
      if (!tip.state.byFocus) tip.hide();
    },
    focusin(event) {
      const el = anchorOf(event.target);
      if (!el || pointed) return;
      tip.hide();
      tip.show(el);
      tip.state.byFocus = true;
    },
    focusout(event) {
      if (tip.holds(event.target) && !tip.holds(event.relatedTarget)) tip.hide();
    },
    pointerdown(event) {
      pointed = true;
      if (!tip.state.box?.contains(event.target)) tip.hide();
    },
    // The key goes on: a tooltip alone does not stop Esc from closing a dialog.
    keydown(event) {
      pointed = false;
      if (event.key === 'Escape') tip.dismiss();
    },
  });
}

/** Shows the tooltips of `doc` until the returned function is called. */
export function attachTooltips({ doc, win }) {
  const tip = createTip({ doc, win });
  const listeners = listenersOf(tip);
  const watcher = new win.MutationObserver(() => {
    const { anchor, box } = tip.state;
    if (!anchor) return;
    if (!(anchor.isConnected && anchor.hasAttribute('data-tip'))) return tip.hide();
    const words = box?.querySelector('.tooltip-text');
    const now = anchor.getAttribute('data-tip');
    // Only when they differ: writing them is a change that the watcher hears of too.
    if (words && words.textContent !== now) words.textContent = now;
  });
  for (const [type, listener] of listeners) doc.addEventListener(type, listener, true);
  win.addEventListener('resize', tip.hide);
  watcher.observe(doc.documentElement, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ['data-tip'],
  });
  return () => {
    for (const [type, listener] of listeners) doc.removeEventListener(type, listener, true);
    win.removeEventListener('resize', tip.hide);
    watcher.disconnect();
    tip.hide();
  };
}
